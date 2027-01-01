use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};
use malakt_words::{mark, say, tell};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::attachment::hash_of;
use crate::model::{new_id, now_ms, Id};
use crate::ticket::{has_secret_shape, random_secret};
use crate::{lock, Error, Result, Store};

pub const SECRET_PREFIX: &str = "mmak_";
pub const NEW_KEY_NAME: &str = mark!("新規アクセスキー");
const TOUCH_EVERY_MS: i64 = 60_000;

pub const KEYLESS_NAME: &str = mark!("キーなし");

pub const WEEKDAYS: [&str; 7] = [
    mark!("月"),
    mark!("火"),
    mark!("水"),
    mark!("木"),
    mark!("金"),
    mark!("土"),
    mark!("日"),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub days: Vec<u8>,
    pub from: u32,
    pub to: u32,
}

impl Window {
    pub fn standard() -> Self {
        Window {
            days: (0..7).collect(),
            from: 9 * 60,
            to: 18 * 60,
        }
    }

    fn check(&self) -> Result<()> {
        let bad = |why: &str| {
            Err(Error::Invalid(say!(
                "アクセスキーの時間帯が正しくありません: {why}",
                why
            )))
        };
        if self.days.is_empty() {
            return bad(say!("曜日がありません"));
        }
        if self.days.iter().any(|d| *d > 6) {
            return bad(say!("曜日は 0（月）から 6（日）です"));
        }
        if self.from >= 24 * 60 || self.to > 24 * 60 {
            return bad(say!("時刻は 0:00 から 24:00 です"));
        }
        if self.from == self.to || (self.to == 24 * 60 && self.from == 0) && self.days.len() == 7 {
            return bad(say!("始まりと終わりが同じです"));
        }
        Ok(())
    }

    pub fn contains(&self, at: NaiveDateTime) -> bool {
        let day = at.weekday().num_days_from_monday() as u8;
        let minute = at.hour() * 60 + at.minute();
        let on = |d: u8| self.days.contains(&d);
        if self.from < self.to {
            on(day) && (self.from..self.to).contains(&minute)
        } else {
            (on(day) && minute >= self.from) || (on((day + 6) % 7) && minute < self.to)
        }
    }

    pub fn days_label(&self) -> String {
        let mut days = self.days.clone();
        days.sort_unstable();
        days.dedup();
        match days.as_slice() {
            [0, 1, 2, 3, 4, 5, 6] => say!("毎日").into(),
            [0, 1, 2, 3, 4] => say!("平日").into(),
            [5, 6] => say!("土日").into(),
            _ => days
                .iter()
                .map(|d| tell(WEEKDAYS[*d as usize]))
                .collect::<Vec<_>>()
                .join(tell("・")),
        }
    }

    pub fn label(&self) -> String {
        say!(
            "{days} {from}〜{to}",
            days = self.days_label(),
            from = clock(self.from),
            to = clock(self.to)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoursMode {
    Always,
    Everyday,
    Weekdays,
    PerDay,
}

pub const STANDARD_HOURS: (u32, u32) = (9 * 60, 18 * 60);

impl HoursMode {
    pub const ALL: [HoursMode; 4] = [
        HoursMode::Always,
        HoursMode::Everyday,
        HoursMode::Weekdays,
        HoursMode::PerDay,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HoursMode::Always => say!("常時"),
            HoursMode::Everyday => say!("毎日"),
            HoursMode::Weekdays => say!("平日"),
            HoursMode::PerDay => say!("曜日ごと"),
        }
    }

    pub fn of(windows: &[Window]) -> HoursMode {
        let days = |w: &Window| {
            let mut days = w.days.clone();
            days.sort_unstable();
            days.dedup();
            days
        };
        match windows {
            [] => HoursMode::Always,
            [w] if days(w) == [0, 1, 2, 3, 4, 5, 6] => HoursMode::Everyday,
            [w] if days(w) == [0, 1, 2, 3, 4] => HoursMode::Weekdays,
            _ => HoursMode::PerDay,
        }
    }

    pub fn apply(self, windows: &[Window]) -> Vec<Window> {
        let (from, to) = windows
            .first()
            .map(|w| (w.from, w.to))
            .unwrap_or(STANDARD_HOURS);
        let one = |days: std::ops::Range<u8>| {
            vec![Window {
                days: days.collect(),
                from,
                to,
            }]
        };
        match self {
            HoursMode::Always => Vec::new(),
            HoursMode::Everyday => one(0..7),
            HoursMode::Weekdays => one(0..5),
            HoursMode::PerDay if windows.is_empty() => one(0..5),
            HoursMode::PerDay => windows.to_vec(),
        }
    }
}

pub fn day_hours(windows: &[Window]) -> [Vec<(u32, u32)>; 7] {
    let mut days: [Vec<(u32, u32)>; 7] = Default::default();
    for w in windows {
        for d in &w.days {
            if let Some(day) = days.get_mut(*d as usize) {
                if !day.contains(&(w.from, w.to)) {
                    day.push((w.from, w.to));
                }
            }
        }
    }
    days
}

pub fn windows_of(days: &[Vec<(u32, u32)>; 7]) -> Vec<Window> {
    let mut windows: Vec<Window> = Vec::new();
    for (day, hours) in days.iter().enumerate() {
        for &(from, to) in hours {
            match windows.iter_mut().find(|w| w.from == from && w.to == to) {
                Some(w) => w.days.push(day as u8),
                None => windows.push(Window {
                    days: vec![day as u8],
                    from,
                    to,
                }),
            }
        }
    }
    windows
}

pub fn retimed(
    windows: &[Window],
    day: Option<u8>,
    slot: usize,
    from: bool,
    minutes: u32,
) -> Vec<Window> {
    let set = |range: &mut (u32, u32)| {
        if from {
            range.0 = minutes;
        } else {
            range.1 = minutes;
        }
    };
    let Some(day) = day else {
        return windows
            .iter()
            .map(|w| {
                let mut range = (w.from, w.to);
                set(&mut range);
                Window {
                    days: w.days.clone(),
                    from: range.0,
                    to: range.1,
                }
            })
            .collect();
    };
    let mut days = day_hours(windows);
    match days.get_mut(day as usize).and_then(|d| d.get_mut(slot)) {
        Some(range) => set(range),
        None => return windows.to_vec(),
    }
    windows_of(&days)
}

pub fn day_toggled(windows: &[Window], day: u8) -> Vec<Window> {
    let mut days = day_hours(windows);
    let used = days.iter().filter(|d| !d.is_empty()).count();
    let first = days.iter().find_map(|d| d.first().copied());
    match days.get_mut(day as usize) {
        Some(hours) if hours.is_empty() => hours.push(first.unwrap_or(STANDARD_HOURS)),
        Some(hours) if used > 1 => hours.clear(),
        _ => return windows.to_vec(),
    }
    windows_of(&days)
}

pub fn time_choices(current: u32, from: bool) -> Vec<u32> {
    let mut times: Vec<u32> = if from {
        (0..48).map(|i| i * 30).collect()
    } else {
        (1..=48).map(|i| i * 30).collect()
    };
    if !times.contains(&current) {
        times.push(current);
        times.sort_unstable();
    }
    times
}

pub fn clock(minutes: u32) -> String {
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

pub fn parse_clock(input: &str) -> Option<u32> {
    let text: String = input
        .trim()
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            '：' => ':',
            c => c,
        })
        .collect();
    if matches!(text.as_str(), "24:00" | "24" | "24時") {
        return Some(24 * 60);
    }
    if !text.is_empty() && text.len() <= 4 && text.bytes().all(|b| b.is_ascii_digit()) {
        let n: u32 = text.parse().ok()?;
        let (h, m) = if text.len() <= 2 {
            (n, 0)
        } else {
            (n / 100, n % 100)
        };
        return (h < 24 && m < 60).then_some(h * 60 + m);
    }
    crate::when::parse_time(&text)
        .filter(|(h, m)| *h < 24 && *m < 60)
        .map(|(h, m)| h * 60 + m)
}

enum Moment {
    Day(NaiveDate),
    At(NaiveDateTime),
}

fn moment(text: &str) -> Option<Moment> {
    if let Ok(at) = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M") {
        return Some(Moment::At(at));
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .ok()
        .map(Moment::Day)
}

fn clean_moment(text: Option<&str>, what: &str) -> Result<Option<String>> {
    match text.map(str::trim).filter(|t| !t.is_empty()) {
        None => Ok(None),
        Some(t) if moment(t).is_some() => Ok(Some(t.to_owned())),
        Some(t) => Err(Error::Invalid(say!(
            "アクセスキーの{what}が正しくありません: {t}",
            what,
            t
        ))),
    }
}

pub fn moment_label(text: &str) -> String {
    match moment(text) {
        Some(Moment::At(at)) => at.format("%Y/%m/%d %H:%M").to_string(),
        Some(Moment::Day(day)) => day.format("%Y/%m/%d").to_string(),
        None => text.to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessKey {
    pub id: Id,
    pub name: String,
    pub hint: String,
    pub read_only: bool,
    pub while_locked: bool,
    pub created_at: i64,
    pub used_at: Option<i64>,
    pub starts: Option<String>,
    pub expires: Option<String>,
    pub windows: Vec<Window>,
}

impl AccessKey {
    pub fn masked(&self) -> String {
        format!("{SECRET_PREFIX}••••{}", self.hint)
    }

    pub fn limited(&self) -> bool {
        self.starts.is_some() || self.expires.is_some() || !self.windows.is_empty()
    }

    pub fn when_label(&self) -> String {
        let mut parts = Vec::new();
        if let Some(starts) = &self.starts {
            parts.push(say!("{time} から", time = moment_label(starts)));
        }
        if let Some(expires) = &self.expires {
            parts.push(say!("{time} まで", time = moment_label(expires)));
        }
        parts.extend(self.windows.iter().map(Window::label));
        if parts.is_empty() {
            return say!("常時").into();
        }
        parts.join(tell("・"))
    }

    pub fn ability_label(&self) -> &'static str {
        if self.read_only {
            say!("読み取りのみ")
        } else {
            say!("読み書き")
        }
    }

    pub fn lock_label(&self) -> &'static str {
        if self.while_locked {
            say!("ロック中アクセス許可")
        } else {
            say!("ロック中アクセス不可")
        }
    }

    pub fn used_label(&self) -> String {
        match self.used_at {
            Some(at) => say!("最終使用 {time}", time = crate::view::format_datetime(at)),
            None => say!("未使用").into(),
        }
    }

    pub fn usable_at(&self, at: NaiveDateTime) -> std::result::Result<(), Denied> {
        if let Some(expires) = self.expires.as_deref() {
            let over = match moment(expires) {
                Some(Moment::Day(day)) => at.date() > day,
                Some(Moment::At(end)) => at >= end,
                None => true,
            };
            if over {
                return Err(Denied::Expired {
                    name: self.name.clone(),
                    until: moment_label(expires),
                });
            }
        }
        if let Some(starts) = self.starts.as_deref() {
            let early = match moment(starts) {
                Some(Moment::Day(day)) => at.date() < day,
                Some(Moment::At(start)) => at < start,
                None => true,
            };
            if early {
                return Err(Denied::NotYet {
                    name: self.name.clone(),
                    from: moment_label(starts),
                });
            }
        }
        if !self.windows.is_empty() && !self.windows.iter().any(|w| w.contains(at)) {
            return Err(Denied::OutsideHours {
                name: self.name.clone(),
                hours: self
                    .windows
                    .iter()
                    .map(Window::label)
                    .collect::<Vec<_>>()
                    .join(tell("、")),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedKey {
    pub key: AccessKey,
    pub secret: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyPatch {
    pub name: Option<String>,
    pub read_only: Option<bool>,
    pub while_locked: Option<bool>,
    pub starts: Option<Option<String>>,
    pub expires: Option<Option<String>>,
    pub windows: Option<Vec<Window>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub key: Option<AccessKey>,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Denied {
    Locked,
    NeedsKey,
    BadKey,
    Expired { name: String, until: String },
    NotYet { name: String, from: String },
    OutsideHours { name: String, hours: String },
    KeylessHours { hours: String },
}

impl Denied {
    pub fn short(&self) -> &'static str {
        match self {
            Denied::Locked => say!("ロック中"),
            Denied::NeedsKey | Denied::BadKey => say!("キー必須"),
            Denied::Expired { .. } => say!("期限切れ"),
            Denied::NotYet { .. } => say!("開始前"),
            Denied::OutsideHours { .. } | Denied::KeylessHours { .. } => say!("時間外"),
        }
    }
}

impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Denied::Locked => f.write_str(
                say!("malakt-mahoz はロックされています。アプリを開いて、ロックを解除してください。"),
            ),
            Denied::NeedsKey => f.write_str(
                say!("malakt-mahoz にはアクセスキーが必要です。アプリの設定の「アクセスキー」でキーを発行して、環境変数 MALAKT_MAHOZ_KEY（HTTP では Authorization: Bearer）で渡してください。"),
            ),
            Denied::BadKey => f.write_str(
                say!("アクセスキーが違うか、失効しています。アプリの設定の「アクセスキー」でキーを発行し直してください。"),
            ),
            Denied::Expired { name, until } => {
                f.write_str(&say!("アクセスキー「{name}」の期限が切れています（{until} まで）。", name, until))
            }
            Denied::NotYet { name, from } => {
                f.write_str(&say!("アクセスキー「{name}」は {from} から使えます。", name, from))
            }
            Denied::OutsideHours { name, hours } => {
                f.write_str(&say!("アクセスキー「{name}」を使える時間帯は {hours} です。", name, hours))
            }
            Denied::KeylessHours { hours } => f.write_str(&say!("malakt-mahoz をアクセスキーなしで使えるのは {hours} です。ほかのときはアクセスキーが必要です。", hours)),
        }
    }
}

fn clean_name(name: &str) -> Result<String> {
    let name = crate::text::normalize(name).trim().to_owned();
    if name.is_empty() {
        return Err(Error::Invalid(say!("アクセスキーの名前が空です").into()));
    }
    Ok(name)
}

const COLUMNS: &str =
    "id, name, hint, read_only, while_locked, created_at, used_at, starts, expires, windows";

fn key_row(r: &rusqlite::Row) -> rusqlite::Result<AccessKey> {
    let windows: String = r.get(9)?;
    Ok(AccessKey {
        id: r.get(0)?,
        name: r.get(1)?,
        hint: r.get(2)?,
        read_only: r.get(3)?,
        while_locked: r.get(4)?,
        created_at: r.get(5)?,
        used_at: r.get(6)?,
        starts: r.get(7)?,
        expires: r.get(8)?,
        windows: serde_json::from_str(&windows).unwrap_or_else(|_| {
            vec![Window {
                days: Vec::new(),
                from: 0,
                to: 0,
            }]
        }),
    })
}

impl Store {
    pub fn issue_access_key(
        &mut self,
        name: &str,
        read_only: bool,
        while_locked: bool,
    ) -> Result<IssuedKey> {
        let name = clean_name(name)?;
        let secret = random_secret(SECRET_PREFIX);
        let hint: String = secret[secret.len() - 4..].to_owned();
        let key = AccessKey {
            id: new_id(),
            name,
            hint,
            read_only,
            while_locked,
            created_at: now_ms(),
            used_at: None,
            starts: None,
            expires: None,
            windows: Vec::new(),
        };
        self.conn.execute(
            "INSERT INTO access_keys(id, name, secret_hash, hint, read_only, while_locked, \
             created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                key.id,
                key.name,
                hash_of(secret.as_bytes()),
                key.hint,
                key.read_only,
                key.while_locked,
                key.created_at
            ],
        )?;
        Ok(IssuedKey { key, secret })
    }

    pub fn access_keys(&self) -> Result<Vec<AccessKey>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM access_keys WHERE keyless = 0 ORDER BY created_at, id"
        ))?;
        let keys = stmt
            .query_map([], key_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let listed: Vec<_> = keys;
        self.know(listed.iter().map(|one| (&one.id, &one.name)));
        Ok(listed)
    }

    pub fn keyless_rules(&self) -> Result<Vec<AccessKey>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM access_keys WHERE keyless = 1 ORDER BY created_at, id"
        ))?;
        let rules = stmt
            .query_map([], key_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rules)
    }

    pub fn add_keyless_rule(&mut self, read_only: bool) -> Result<AccessKey> {
        let rule = AccessKey {
            id: new_id(),
            name: tell(KEYLESS_NAME).into(),
            hint: String::new(),
            read_only,
            while_locked: false,
            created_at: now_ms(),
            used_at: None,
            starts: None,
            expires: None,
            windows: Vec::new(),
        };
        self.conn.execute(
            "INSERT INTO access_keys(id, name, secret_hash, hint, read_only, while_locked, \
             created_at, keyless) VALUES (?1, ?2, 'keyless:' || ?1, '', ?3, 0, ?4, 1)",
            params![rule.id, rule.name, rule.read_only, rule.created_at],
        )?;
        Ok(rule)
    }

    pub fn remove_keyless_rule(&mut self, id: &str) -> Result<()> {
        let removed = self.conn.execute(
            "DELETE FROM access_keys WHERE id = ?1 AND keyless = 1",
            params![id],
        )?;
        if removed == 0 {
            return Err(Error::NotFound(say!("キーなしの接続の決まり").into()));
        }
        Ok(())
    }

    pub fn access_key(&self, id: &str) -> Result<AccessKey> {
        self.conn
            .prepare_cached(&format!("SELECT {COLUMNS} FROM access_keys WHERE id = ?1"))?
            .query_row(params![id], key_row)
            .optional()?
            .ok_or_else(|| self.missing(id, say!("アクセスキー"; "in")))
    }

    pub fn update_access_key(&mut self, id: &str, patch: &KeyPatch) -> Result<AccessKey> {
        let mut key = self.access_key(id)?;
        if let Some(name) = &patch.name {
            key.name = clean_name(name)?;
        }
        if let Some(read_only) = patch.read_only {
            key.read_only = read_only;
        }
        if let Some(while_locked) = patch.while_locked {
            key.while_locked = while_locked;
        }
        if let Some(starts) = &patch.starts {
            key.starts = clean_moment(starts.as_deref(), say!("開始"))?;
        }
        if let Some(expires) = &patch.expires {
            key.expires = clean_moment(expires.as_deref(), say!("期限"))?;
        }
        if let Some(windows) = &patch.windows {
            for window in windows {
                window.check()?;
            }
            key.windows = windows
                .iter()
                .map(|w| {
                    let mut w = w.clone();
                    w.days.sort_unstable();
                    w.days.dedup();
                    w
                })
                .collect();
        }
        self.conn.execute(
            "UPDATE access_keys SET name = ?2, read_only = ?3, while_locked = ?4, starts = ?5, \
             expires = ?6, windows = ?7 WHERE id = ?1",
            params![
                key.id,
                key.name,
                key.read_only,
                key.while_locked,
                key.starts,
                key.expires,
                serde_json::to_string(&key.windows)?
            ],
        )?;
        Ok(key)
    }

    pub fn rotate_access_key(&mut self, id: &str) -> Result<IssuedKey> {
        let mut key = self.access_key(id)?;
        let secret = random_secret(SECRET_PREFIX);
        key.hint = secret[secret.len() - 4..].to_owned();
        key.created_at = now_ms();
        key.used_at = None;
        let changed = self.conn.execute(
            "UPDATE access_keys SET secret_hash = ?2, hint = ?3, created_at = ?4, used_at = NULL \
             WHERE id = ?1 AND keyless = 0",
            params![key.id, hash_of(secret.as_bytes()), key.hint, key.created_at],
        )?;
        if changed == 0 {
            return Err(self.missing(id, say!("アクセスキー"; "in")));
        }
        Ok(IssuedKey { key, secret })
    }

    pub fn revoke_access_key(&mut self, id: &str) -> Result<()> {
        let removed = self.conn.execute(
            "DELETE FROM access_keys WHERE id = ?1 AND keyless = 0",
            params![id],
        )?;
        if removed == 0 {
            return Err(self.missing(id, say!("アクセスキー"; "in")));
        }
        Ok(())
    }

    fn access_key_by_secret(&self, secret: &str) -> Result<Option<AccessKey>> {
        if !has_secret_shape(secret, SECRET_PREFIX) {
            return Ok(None);
        }
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM access_keys WHERE secret_hash = ?1 AND keyless = 0"
            ))?
            .query_row(params![hash_of(secret.as_bytes())], key_row)
            .optional()?)
    }

    pub fn read_only<T>(&mut self, f: impl FnOnce(&mut Store) -> T) -> Result<T> {
        self.conn.pragma_update(None, "query_only", true)?;
        let out = f(self);
        self.conn.pragma_update(None, "query_only", false)?;
        Ok(out)
    }
}

pub fn check(
    store: &mut Store,
    secret: Option<&str>,
    now: i64,
) -> Result<std::result::Result<Grant, Denied>> {
    let unlocked = lock::allows_outside(store, now)?;
    check_while(store, secret, now, unlocked)
}

pub fn check_while(
    store: &mut Store,
    secret: Option<&str>,
    now: i64,
    unlocked: bool,
) -> Result<std::result::Result<Grant, Denied>> {
    let secret = secret.map(str::trim).filter(|s| !s.is_empty());
    let Some(secret) = secret else {
        return keyless_check(store, now, unlocked);
    };
    let Some(mut key) = store.access_key_by_secret(secret)? else {
        return Ok(Err(Denied::BadKey));
    };
    if let Err(denied) = key.usable_at(local(now)) {
        return Ok(Err(denied));
    }
    if !key.while_locked && !unlocked {
        return Ok(Err(Denied::Locked));
    }
    let at = now * 1000;
    if key.used_at.is_none_or(|used| used + TOUCH_EVERY_MS <= at) {
        store.conn.execute(
            "UPDATE access_keys SET used_at = ?2 WHERE id = ?1",
            params![key.id, at],
        )?;
        key.used_at = Some(at);
    }
    Ok(Ok(Grant {
        read_only: key.read_only,
        key: Some(key),
    }))
}

fn keyless_check(
    store: &mut Store,
    now: i64,
    unlocked: bool,
) -> Result<std::result::Result<Grant, Denied>> {
    let rules = store.keyless_rules()?;
    if rules.is_empty() {
        return Ok(Err(Denied::NeedsKey));
    }
    let at = local(now);
    let open: Vec<&AccessKey> = rules.iter().filter(|r| r.usable_at(at).is_ok()).collect();
    if open.is_empty() {
        return Ok(Err(Denied::KeylessHours {
            hours: rules
                .iter()
                .map(AccessKey::when_label)
                .collect::<Vec<_>>()
                .join(tell("、")),
        }));
    }
    let allowed: Vec<&&AccessKey> = open.iter().filter(|r| unlocked || r.while_locked).collect();
    if allowed.is_empty() {
        return Ok(Err(Denied::Locked));
    }
    Ok(Ok(Grant {
        key: None,
        read_only: allowed.iter().all(|r| r.read_only),
    }))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Expiry {
    Hour,
    Today,
    Week,
    Month,
    Quarter,
}

impl Expiry {
    pub const ALL: [Expiry; 5] = [
        Expiry::Hour,
        Expiry::Today,
        Expiry::Week,
        Expiry::Month,
        Expiry::Quarter,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Expiry::Hour => say!("1 時間"),
            Expiry::Today => say!("今日中"),
            Expiry::Week => say!("7 日"),
            Expiry::Month => say!("30 日"),
            Expiry::Quarter => say!("90 日"),
        }
    }

    pub fn until(self, now: NaiveDateTime) -> String {
        let at = |t: NaiveDateTime| t.format("%Y-%m-%d %H:%M").to_string();
        let days = |n: i64| at(now + chrono::Duration::days(n));
        match self {
            Expiry::Hour => at(now + chrono::Duration::hours(1)),
            Expiry::Today => now.date().format("%Y-%m-%d").to_string(),
            Expiry::Week => days(7),
            Expiry::Month => days(30),
            Expiry::Quarter => days(90),
        }
    }
}

pub fn now_local() -> NaiveDateTime {
    chrono::Local::now().naive_local()
}

fn local(now: i64) -> NaiveDateTime {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(now, 0)
        .earliest()
        .map(|t| t.naive_local())
        .unwrap_or_default()
}

pub const HTTP_DEFAULT_PORT: u16 = 39217;
pub const HTTP_PORT_KEY: &str = "mcp.http.port";

pub fn http_url(port: u16, path: &str) -> String {
    format!("http://127.0.0.1:{port}{path}")
}

pub fn claude_http_command(name: &str, url: &str, key: &str) -> String {
    format!(
        "claude mcp add --scope user --transport http {name} {url} --header \"Authorization: Bearer {key}\""
    )
}

pub fn saved_claude_http_command(store: &Store, key: &str) -> Result<String> {
    let saved = store.setting(HTTP_PORT_KEY)?;
    let port = saved.and_then(|port| port.parse().ok()).filter(|p| *p != 0);
    let url = http_url(port.unwrap_or(HTTP_DEFAULT_PORT), "/mcp");
    Ok(claude_http_command("malakt-mahoz", &url, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_time_changes_every_day_or_one_day() {
        let weekdays = HoursMode::Weekdays.apply(&[]);
        let all = retimed(&weekdays, None, 0, true, 8 * 60);
        assert_eq!(all[0].label(), "平日 8:00〜18:00");
        let one = retimed(&all, Some(2), 0, false, 20 * 60);
        let labels: Vec<String> = one.iter().map(Window::label).collect();
        assert_eq!(labels, ["月・火・木・金 8:00〜18:00", "水 8:00〜20:00"]);
    }

    #[test]
    fn a_day_is_added_with_the_first_hours_and_the_last_day_stays() {
        let weekdays = HoursMode::Weekdays.apply(&[]);
        let six = day_toggled(&weekdays, 5);
        assert_eq!(six[0].label(), "月・火・水・木・金・土 9:00〜18:00");
        assert_eq!(day_toggled(&six, 5), weekdays);
        let monday = [0, 1, 2, 3, 4]
            .into_iter()
            .fold(weekdays, |w, day| day_toggled(&w, day));
        assert_eq!(monday.len(), 1);
        assert_eq!(day_toggled(&monday, monday[0].days[0]), monday);
    }

    #[test]
    fn time_menu_choices() {
        let from = time_choices(9 * 60, true);
        assert_eq!(from.len(), 48);
        assert_eq!(from.first(), Some(&0));
        assert_eq!(from.last(), Some(&(23 * 60 + 30)));
        let to = time_choices(18 * 60, false);
        assert_eq!(to.first(), Some(&30));
        assert_eq!(to.last(), Some(&(24 * 60)));
        let odd = time_choices(9 * 60 + 5, true);
        assert_eq!(odd.len(), 49);
        assert!(odd.windows(2).all(|w| w[0] < w[1]));
        assert!(odd.contains(&(9 * 60 + 5)));
    }

    #[test]
    fn issue_list_update_and_revoke() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(s.access_keys().unwrap().is_empty());
        let issued = s.issue_access_key(" Claude Code ", false, false).unwrap();
        assert!(issued.secret.starts_with(SECRET_PREFIX));
        assert!(has_secret_shape(&issued.secret, SECRET_PREFIX));
        assert_eq!(issued.key.name, "Claude Code");
        assert_eq!(issued.key.hint, &issued.secret[issued.secret.len() - 4..]);
        assert_eq!(issued.key.masked(), format!("mmak_••••{}", issued.key.hint));
        let stored: String = s
            .conn
            .query_row("SELECT secret_hash FROM access_keys", [], |r| r.get(0))
            .unwrap();
        assert_ne!(stored, issued.secret);
        assert!(!stored.contains(&issued.secret[SECRET_PREFIX.len()..]));

        let other = s.issue_access_key("Cursor", true, true).unwrap();
        assert_ne!(other.secret, issued.secret);
        let keys = s.access_keys().unwrap();
        assert_eq!(keys, vec![issued.key.clone(), other.key.clone()]);

        let changed = s
            .update_access_key(
                &issued.key.id,
                &KeyPatch {
                    name: Some("Codex".into()),
                    read_only: Some(true),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            (
                changed.name.as_str(),
                changed.read_only,
                changed.while_locked
            ),
            ("Codex", true, false)
        );
        assert_eq!(s.access_key(&issued.key.id).unwrap(), changed);
        let changed = s
            .update_access_key(
                &issued.key.id,
                &KeyPatch {
                    while_locked: Some(true),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            (
                changed.name.as_str(),
                changed.read_only,
                changed.while_locked
            ),
            ("Codex", true, true)
        );
        for name in ["  ", "\n"] {
            let patch = KeyPatch {
                name: Some(name.to_owned()),
                read_only: Some(false),
                ..Default::default()
            };
            assert!(s.update_access_key(&issued.key.id, &patch).is_err());
            assert!(s.issue_access_key(name, false, false).is_err());
        }
        assert_eq!(s.access_key(&issued.key.id).unwrap(), changed);

        s.revoke_access_key(&issued.key.id).unwrap();
        assert_eq!(s.access_keys().unwrap(), vec![other.key.clone()]);
        assert!(s.revoke_access_key(&issued.key.id).is_err());
        assert!(s
            .update_access_key(&issued.key.id, &KeyPatch::default())
            .is_err());
    }

    #[test]
    fn rotate_keeps_settings_and_stops_the_old_secret() {
        let mut s = Store::open_in_memory().unwrap();
        let issued = s.issue_access_key("grokbot", true, true).unwrap();
        let other = s.issue_access_key("Cursor", false, false).unwrap();
        let patch = KeyPatch {
            starts: Some(Some("2020-01-01".into())),
            expires: Some(Some("2999-12-31".into())),
            windows: Some(vec![Window::standard()]),
            ..Default::default()
        };
        let before = s.update_access_key(&issued.key.id, &patch).unwrap();
        assert!(s.access_key_by_secret(&issued.secret).unwrap().is_some());

        let rotated = s.rotate_access_key(&issued.key.id).unwrap();
        assert_ne!(rotated.secret, issued.secret);
        assert!(has_secret_shape(&rotated.secret, SECRET_PREFIX));
        assert_eq!(
            rotated.key.hint,
            &rotated.secret[rotated.secret.len() - 4..]
        );
        assert_eq!(
            AccessKey {
                hint: before.hint.clone(),
                created_at: before.created_at,
                ..rotated.key.clone()
            },
            before
        );
        assert_eq!(s.access_key(&issued.key.id).unwrap(), rotated.key);
        assert_eq!(s.access_keys().unwrap().len(), 2);
        assert!(s.access_key_by_secret(&issued.secret).unwrap().is_none());
        assert_eq!(
            s.access_key_by_secret(&rotated.secret).unwrap(),
            Some(rotated.key.clone())
        );
        assert_eq!(
            s.access_key_by_secret(&other.secret).unwrap(),
            Some(other.key)
        );
        let rule = s.add_keyless_rule(false).unwrap();
        assert!(s.rotate_access_key(&rule.id).is_err());
        s.revoke_access_key(&issued.key.id).unwrap();
        assert!(s.rotate_access_key(&issued.key.id).is_err());
    }

    #[test]
    fn any_number_of_keys_and_windows() {
        let mut s = Store::open_in_memory().unwrap();
        for i in 0..120 {
            s.issue_access_key(&format!("キー {i}"), false, false)
                .unwrap();
        }
        let keys = s.access_keys().unwrap();
        assert_eq!(keys.len(), 120);
        let patch = KeyPatch {
            windows: Some(vec![Window::standard(); 30]),
            ..Default::default()
        };
        s.update_access_key(&keys[0].id, &patch).unwrap();
        assert_eq!(s.access_keys().unwrap()[0].windows.len(), 30);
    }

    fn no_keyless(s: &mut Store) {
        for rule in s.keyless_rules().unwrap() {
            s.remove_keyless_rule(&rule.id).unwrap();
        }
    }

    fn unix(text: &str) -> i64 {
        use chrono::TimeZone;
        chrono::Local
            .from_local_datetime(&at(text))
            .earliest()
            .unwrap()
            .timestamp()
    }

    #[test]
    fn keyless_connections_work_as_before_unless_changed() {
        let mut s = Store::open_in_memory().unwrap();
        let rules = s.keyless_rules().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].name, KEYLESS_NAME);
        assert!(!rules[0].read_only && !rules[0].while_locked && !rules[0].limited());
        assert!(s.access_keys().unwrap().is_empty());
        let full = Grant {
            key: None,
            read_only: false,
        };
        assert_eq!(check(&mut s, None, 1_000).unwrap(), Ok(full.clone()));
        assert_eq!(check(&mut s, Some("  "), 1_000).unwrap(), Ok(full.clone()));
        lock::enable(&mut s).unwrap();
        assert_eq!(check(&mut s, None, 1_000).unwrap(), Err(Denied::Locked));
        lock::mark_open(&mut s, 1_000).unwrap();
        assert_eq!(check(&mut s, None, 1_000).unwrap(), Ok(full));

        s.update_access_key(
            &rules[0].id,
            &KeyPatch {
                read_only: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            check(&mut s, None, 1_000).unwrap(),
            Ok(Grant {
                key: None,
                read_only: true
            })
        );
        no_keyless(&mut s);
        assert_eq!(check(&mut s, None, 1_000).unwrap(), Err(Denied::NeedsKey));
    }

    #[test]
    fn keyless_rules_by_lock_and_hours() {
        let mut s = Store::open_in_memory().unwrap();
        no_keyless(&mut s);
        let work = s.add_keyless_rule(false).unwrap();
        s.update_access_key(
            &work.id,
            &KeyPatch {
                windows: Some(vec![Window {
                    days: vec![0, 1, 2, 3, 4],
                    from: 9 * 60,
                    to: 18 * 60,
                }]),
                ..Default::default()
            },
        )
        .unwrap();
        let (monday, night, sunday) = (
            unix("2026-11-30 10:00"),
            unix("2026-11-30 20:00"),
            unix("2026-11-29 10:00"),
        );
        let grant = |read_only| {
            Ok(Grant {
                key: None,
                read_only,
            })
        };
        assert_eq!(check(&mut s, None, monday).unwrap(), grant(false));
        let outside = Denied::KeylessHours {
            hours: "平日 9:00〜18:00".into(),
        };
        assert_eq!(check(&mut s, None, night).unwrap(), Err(outside.clone()));
        assert_eq!(
            outside.to_string(),
            "malakt-mahoz をアクセスキーなしで使えるのは 平日 9:00〜18:00 です。ほかのときはアクセスキーが必要です。"
        );
        assert!(check(&mut s, None, sunday).unwrap().is_err());

        let read = s.add_keyless_rule(true).unwrap();
        s.update_access_key(
            &read.id,
            &KeyPatch {
                while_locked: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(check(&mut s, None, monday).unwrap(), grant(false));
        assert_eq!(check(&mut s, None, night).unwrap(), grant(true));
        lock::enable(&mut s).unwrap();
        assert_eq!(check(&mut s, None, monday).unwrap(), grant(true));
        s.update_access_key(
            &read.id,
            &KeyPatch {
                while_locked: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(check(&mut s, None, monday).unwrap(), Err(Denied::Locked));
        lock::mark_open(&mut s, monday).unwrap();
        assert_eq!(check(&mut s, None, monday).unwrap(), grant(false));

        s.remove_keyless_rule(&read.id).unwrap();
        s.update_access_key(
            &work.id,
            &KeyPatch {
                expires: Some(Some("2000-01-01".into())),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(matches!(
            check(&mut s, None, monday).unwrap(),
            Err(Denied::KeylessHours { hours }) if hours == "2000/01/01 まで・平日 9:00〜18:00"
        ));
    }

    #[test]
    fn rules_and_keys_stay_apart() {
        let mut s = Store::open_in_memory().unwrap();
        let rule = s.keyless_rules().unwrap().remove(0);
        let key = s.issue_access_key("鍵", false, false).unwrap().key;
        assert_eq!(s.access_keys().unwrap(), vec![key.clone()]);
        assert_eq!(s.keyless_rules().unwrap(), vec![rule.clone()]);
        assert!(s.revoke_access_key(&rule.id).is_err());
        assert!(s.remove_keyless_rule(&key.id).is_err());
        assert_eq!(
            check(&mut s, Some(&format!("keyless:{}", rule.id)), 1_000).unwrap(),
            Err(Denied::BadKey)
        );
        for _ in 1..30 {
            s.add_keyless_rule(false).unwrap();
        }
        assert_eq!(s.keyless_rules().unwrap().len(), 30);
        s.issue_access_key("もう 1 つ", false, false).unwrap();
        assert_eq!(s.access_keys().unwrap().len(), 2);
    }

    #[test]
    fn keys_decide_lock_and_writes() {
        let mut s = Store::open_in_memory().unwrap();
        no_keyless(&mut s);
        let plain = s.issue_access_key("始めて", false, false).unwrap();
        let locked = s.issue_access_key("ロック中も", true, true).unwrap();

        let grant = check(&mut s, Some(&plain.secret), 1_000).unwrap().unwrap();
        assert!(!grant.read_only);
        assert_eq!(grant.key.as_ref().unwrap().id, plain.key.id);
        let padded = format!(" {}\n", plain.secret);
        assert!(check(&mut s, Some(&padded), 1_000).unwrap().is_ok());

        lock::enable(&mut s).unwrap();
        assert_eq!(
            check(&mut s, Some(&plain.secret), 1_000).unwrap(),
            Err(Denied::Locked)
        );
        let grant = check(&mut s, Some(&locked.secret), 1_000).unwrap().unwrap();
        assert!(grant.read_only);
        lock::mark_open(&mut s, 1_000).unwrap();
        assert!(check(&mut s, Some(&plain.secret), 1_000).unwrap().is_ok());

        let mut wrong = plain.secret.clone();
        let last = wrong.pop().unwrap();
        wrong.push(if last == 'A' { 'B' } else { 'A' });
        let ticket = plain.secret.replacen(SECRET_PREFIX, "mmct_", 1);
        for bad in [wrong.as_str(), "mmak_short", ticket.as_str(), "x"] {
            assert_eq!(
                check(&mut s, Some(bad), 1_000).unwrap(),
                Err(Denied::BadKey),
                "{bad}"
            );
        }
        s.revoke_access_key(&plain.key.id).unwrap();
        assert_eq!(
            check(&mut s, Some(&plain.secret), 1_000).unwrap(),
            Err(Denied::BadKey)
        );
        s.add_keyless_rule(false).unwrap();
        assert!(
            check(&mut s, Some(&locked.secret), 1_000)
                .unwrap()
                .unwrap()
                .read_only
        );
    }

    #[test]
    fn last_use_is_written_once_a_minute() {
        let mut s = Store::open_in_memory().unwrap();
        let issued = s.issue_access_key("Claude Code", false, false).unwrap();
        let used = |s: &Store| s.access_key(&issued.key.id).unwrap().used_at;
        assert_eq!(used(&s), None);
        check(&mut s, Some(&issued.secret), 1_000).unwrap().unwrap();
        assert_eq!(used(&s), Some(1_000_000));
        check(&mut s, Some(&issued.secret), 1_059).unwrap().unwrap();
        assert_eq!(used(&s), Some(1_000_000));
        let grant = check(&mut s, Some(&issued.secret), 1_060).unwrap().unwrap();
        assert_eq!(used(&s), Some(1_060_000));
        assert_eq!(grant.key.unwrap().used_at, Some(1_060_000));
    }

    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn windows_by_weekday_and_time() {
        let weekdays = Window {
            days: vec![0, 1, 2, 3, 4],
            from: 9 * 60,
            to: 18 * 60,
        };
        assert!(weekdays.contains(at("2026-11-30 09:00")));
        assert!(weekdays.contains(at("2026-11-30 17:59")));
        assert!(!weekdays.contains(at("2026-11-30 18:00")));
        assert!(!weekdays.contains(at("2026-11-30 08:59")));
        assert!(!weekdays.contains(at("2026-12-05 10:00")));
        assert_eq!(weekdays.label(), "平日 9:00〜18:00");

        let night = Window {
            days: vec![4],
            from: 22 * 60,
            to: 6 * 60,
        };
        assert!(night.contains(at("2026-12-04 22:00")));
        assert!(night.contains(at("2026-12-05 05:59")));
        assert!(!night.contains(at("2026-12-05 06:00")));
        assert!(!night.contains(at("2026-12-05 22:30")));
        assert!(!night.contains(at("2026-12-04 05:00")));
        assert_eq!(night.label(), "金 22:00〜6:00");

        let all = Window {
            days: (0..7).collect(),
            from: 0,
            to: 24 * 60,
        };
        assert!(all.contains(at("2026-12-06 23:59")));
        assert_eq!(all.label(), "毎日 0:00〜24:00");
        assert_eq!(Window::standard().label(), "毎日 9:00〜18:00");
        assert_eq!(
            Window {
                days: vec![6, 5],
                from: 600,
                to: 630
            }
            .days_label(),
            "土日"
        );
        assert_eq!(
            Window {
                days: vec![0, 2, 4],
                from: 0,
                to: 1
            }
            .days_label(),
            "月・水・金"
        );
        assert_eq!(parse_clock("9"), Some(540));
        assert_eq!(parse_clock("21時半"), Some(21 * 60 + 30));
        assert_eq!(parse_clock("24:00"), Some(1440));
        assert_eq!(parse_clock("０９３０"), Some(570));
        assert_eq!(parse_clock("25"), None);
        assert_eq!(parse_clock("あとで"), None);
    }

    #[test]
    fn period_and_hours_of_a_key() {
        let mut s = Store::open_in_memory().unwrap();
        let issued = s.issue_access_key("人間", false, false).unwrap();
        let id = issued.key.id.clone();
        let key = |s: &Store| s.access_key(&id).unwrap();
        assert!(!key(&s).limited());
        assert!(key(&s).usable_at(at("1999-01-01 00:00")).is_ok());

        let patch = KeyPatch {
            starts: Some(Some("2026-12-01".into())),
            expires: Some(Some("2026-12-31 18:00".into())),
            windows: Some(vec![Window {
                days: vec![4, 0, 0],
                from: 9 * 60,
                to: 18 * 60,
            }]),
            ..Default::default()
        };
        s.update_access_key(&id, &patch).unwrap();
        let k = key(&s);
        assert!(k.limited());
        assert_eq!(k.windows[0].days, vec![0, 4]);
        assert_eq!(
            k.usable_at(at("2026-11-30 10:00")),
            Err(Denied::NotYet {
                name: "人間".into(),
                from: "2026/12/01".into()
            })
        );
        assert!(k.usable_at(at("2026-12-07 10:00")).is_ok());
        assert!(matches!(
            k.usable_at(at("2026-12-08 10:00")),
            Err(Denied::OutsideHours { name, hours }) if name == "人間" && hours == "月・金 9:00〜18:00"
        ));
        assert!(k.usable_at(at("2026-12-07 08:00")).is_err());
        assert_eq!(
            k.usable_at(at("2026-12-31 18:00")),
            Err(Denied::Expired {
                name: "人間".into(),
                until: "2026/12/31 18:00".into()
            })
        );
        let patch = KeyPatch {
            starts: Some(None),
            expires: Some(Some("2026-12-31".into())),
            windows: Some(Vec::new()),
            ..Default::default()
        };
        s.update_access_key(&id, &patch).unwrap();
        let k = key(&s);
        assert_eq!(k.starts, None);
        assert!(k.usable_at(at("2026-12-31 23:59")).is_ok());
        assert!(k.usable_at(at("2027-01-01 00:00")).is_err());

        for patch in [
            KeyPatch {
                expires: Some(Some("フワ".into())),
                ..Default::default()
            },
            KeyPatch {
                starts: Some(Some("2026-13-01".into())),
                ..Default::default()
            },
            KeyPatch {
                windows: Some(vec![Window {
                    days: vec![],
                    from: 0,
                    to: 60,
                }]),
                ..Default::default()
            },
            KeyPatch {
                windows: Some(vec![Window {
                    days: vec![7],
                    from: 0,
                    to: 60,
                }]),
                ..Default::default()
            },
            KeyPatch {
                windows: Some(vec![Window {
                    days: vec![1],
                    from: 600,
                    to: 600,
                }]),
                ..Default::default()
            },
        ] {
            assert!(s.update_access_key(&id, &patch).is_err(), "{patch:?}");
        }
        assert_eq!(key(&s), k);
        let patch = KeyPatch {
            expires: Some(Some(" ".into())),
            ..Default::default()
        };
        assert_eq!(s.update_access_key(&id, &patch).unwrap().expires, None);

        let patch = KeyPatch {
            expires: Some(Some("2000-01-01".into())),
            ..Default::default()
        };
        s.update_access_key(&id, &patch).unwrap();
        assert!(matches!(
            check(&mut s, Some(&issued.secret), 1_000_000_000).unwrap(),
            Err(Denied::Expired { .. })
        ));
        s.conn
            .execute("UPDATE access_keys SET expires = NULL, windows = 'x'", [])
            .unwrap();
        assert!(matches!(
            check(&mut s, Some(&issued.secret), 1_000_000_000).unwrap(),
            Err(Denied::OutsideHours { .. })
        ));
    }

    #[test]
    fn read_only_blocks_every_write() {
        let mut s = Store::open_in_memory().unwrap();
        let blocked = s
            .read_only(|s| s.create_workspace(None, "族であったそ"))
            .unwrap();
        assert!(blocked.is_err());
        let read = s.read_only(|s| s.workspaces()).unwrap().unwrap();
        assert!(read.is_empty());
        s.create_workspace(None, "族であったそ").unwrap();
    }
    #[test]
    fn expiry_from_now() {
        let now = NaiveDateTime::parse_from_str("2026-11-28 21:40", "%Y-%m-%d %H:%M").unwrap();
        assert_eq!(Expiry::Hour.until(now), "2026-11-28 22:40");
        assert_eq!(Expiry::Today.until(now), "2026-11-28");
        assert_eq!(Expiry::Week.until(now), "2026-12-05 21:40");
        assert_eq!(Expiry::Month.until(now), "2026-12-28 21:40");
        assert_eq!(Expiry::Quarter.until(now), "2027-02-26 21:40");
    }

    #[test]
    fn hours_start_before_midnight_and_may_end_at_it() {
        let w = |from, to| Window {
            days: vec![0],
            from,
            to,
        };
        assert!(w(24 * 60 - 1, 600).check().is_ok());
        assert!(w(24 * 60, 600).check().is_err());
        assert!(w(600, 24 * 60).check().is_ok());
        assert!(w(600, 24 * 60 + 1).check().is_err());
    }

    #[test]
    fn hours_modes_and_per_day_hours() {
        let w = |days: &[u8], from: u32, to: u32| Window {
            days: days.to_vec(),
            from,
            to,
        };
        assert_eq!(HoursMode::of(&[]), HoursMode::Always);
        assert_eq!(
            HoursMode::of(&[w(&[6, 0, 1, 2, 3, 4, 5], 0, 60)]),
            HoursMode::Everyday
        );
        assert_eq!(
            HoursMode::of(&[w(&[0, 1, 2, 3, 4], 0, 60)]),
            HoursMode::Weekdays
        );
        assert_eq!(HoursMode::of(&[w(&[5, 6], 0, 60)]), HoursMode::PerDay);
        assert_eq!(
            HoursMode::of(&[w(&[0], 0, 60), w(&[1], 0, 60)]),
            HoursMode::PerDay
        );

        assert_eq!(
            HoursMode::Everyday.apply(&[]),
            vec![w(&[0, 1, 2, 3, 4, 5, 6], 540, 1080)]
        );
        assert_eq!(
            HoursMode::PerDay.apply(&[]),
            vec![w(&[0, 1, 2, 3, 4], 540, 1080)]
        );
        let night = [w(&[0, 1, 2, 3, 4, 5, 6], 22 * 60, 6 * 60)];
        assert_eq!(
            HoursMode::Weekdays.apply(&night),
            vec![w(&[0, 1, 2, 3, 4], 22 * 60, 6 * 60)]
        );
        assert_eq!(HoursMode::PerDay.apply(&night), night.to_vec());
        assert!(HoursMode::Always.apply(&night).is_empty());
        for mode in HoursMode::ALL {
            assert!(!mode.label().is_empty());
        }

        let windows = vec![w(&[0, 2], 540, 1080), w(&[2, 5], 1200, 1260)];
        let days = day_hours(&windows);
        assert_eq!(days[0], vec![(540, 1080)]);
        assert!(days[1].is_empty());
        assert_eq!(days[2], vec![(540, 1080), (1200, 1260)]);
        assert_eq!(days[5], vec![(1200, 1260)]);
        assert_eq!(windows_of(&days), windows);
        let mut days = days;
        days[1] = vec![(600, 1080)];
        assert_eq!(
            windows_of(&days),
            vec![
                w(&[0, 2], 540, 1080),
                w(&[1], 600, 1080),
                w(&[2, 5], 1200, 1260)
            ]
        );
    }

    #[test]
    fn short_reasons() {
        let name = String::new();
        assert_eq!(
            Denied::Expired {
                name: name.clone(),
                until: String::new()
            }
            .short(),
            "期限切れ"
        );
        assert_eq!(
            Denied::NotYet {
                name: name.clone(),
                from: String::new()
            }
            .short(),
            "開始前"
        );
        assert_eq!(
            Denied::OutsideHours {
                name,
                hours: String::new()
            }
            .short(),
            "時間外"
        );
        assert_eq!(
            Denied::KeylessHours {
                hours: String::new()
            }
            .short(),
            "時間外"
        );
        assert_eq!(Denied::Locked.short(), "ロック中");
        assert_eq!(Denied::NeedsKey.short(), "キー必須");
    }

    #[test]
    fn expiry_choices_have_labels() {
        assert_eq!(
            Expiry::ALL.map(Expiry::label),
            ["1 時間", "今日中", "7 日", "30 日", "90 日"]
        );
    }
}
