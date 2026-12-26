use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use malakt_words::say;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::model::*;
use crate::{Error, Result, Store};

pub const TIMED_CHOICES: [u32; 10] = [0, 5, 10, 15, 30, 60, 120, 1440, 2880, 10080];
pub const DATE_CHOICES: [u32; 4] = [0, 1, 2, 7];
pub const HOUR_CHOICES: [u32; 8] = [0, 6, 7, 8, 9, 10, 12, 18];

pub const STANDARD_TIMED: &[u32] = &[0];
pub const STANDARD_DATE: &[u32] = &[0];
pub const STANDARD_HOUR: u32 = 9;

pub const MAX_MINUTES: u32 = 28 * 24 * 60;
pub const MAX_DAYS: u32 = 28;

const TIMED_KEY: &str = "due_alerts.timed";
const DATE_KEY: &str = "due_alerts.date";
const HOUR_KEY: &str = "due_alerts.hour";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Standard {
    pub timed: Vec<u32>,
    pub date: Vec<u32>,
    pub hour: u32,
}

impl Default for Standard {
    fn default() -> Self {
        Standard {
            timed: STANDARD_TIMED.to_vec(),
            date: STANDARD_DATE.to_vec(),
            hour: STANDARD_HOUR,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskAlerts {
    pub task_id: Id,
    #[serde(default)]
    pub timed: Option<Vec<u32>>,
    #[serde(default)]
    pub date: Option<Vec<u32>>,
}

impl TaskAlerts {
    pub fn is_standard(&self) -> bool {
        self.timed.is_none() && self.date.is_none()
    }
}

pub fn timed_label(minutes: u32) -> String {
    const DAY: u32 = 24 * 60;
    match minutes {
        0 => say!("期限ちょうど").into(),
        m if m % (7 * DAY) == 0 => say!("{n} 週間前"; "before", n = m / (7 * DAY)),
        m if m % DAY == 0 => say!("{n} 日前"; "before", n = m / DAY),
        m if m % 60 == 0 => say!("{n} 時間前"; "before", n = m / 60),
        m if m > 60 => say!("{h} 時間 {m} 分前"; "before", h = m / 60, m = m % 60),
        m => say!("{n} 分前"; "before", n = m),
    }
}

pub fn date_label(days: u32) -> String {
    match days {
        0 => say!("当日"; "before").into(),
        1 => say!("前日").into(),
        d if d % 7 == 0 => say!("{n} 週間前"; "before", n = d / 7),
        d => say!("{n} 日前"; "before", n = d),
    }
}

pub fn hour_label(hour: u32) -> String {
    format!("{hour}:00")
}

pub fn summary(values: &[u32], label: fn(u32) -> String) -> String {
    if values.is_empty() {
        say!("通知しない").into()
    } else {
        values
            .iter()
            .map(|v| label(*v))
            .collect::<Vec<_>>()
            .join(say!("、"))
    }
}

fn encode(values: &[u32]) -> String {
    values
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

pub(crate) fn decode(text: &str) -> Vec<u32> {
    text.split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect()
}

fn clean(values: &[u32], max: u32, what: &str) -> Result<Vec<u32>> {
    let mut out = values.to_vec();
    out.sort_unstable();
    out.dedup();
    if let Some(bad) = out.iter().find(|v| **v > max) {
        return Err(Error::Invalid(say!(
            "{what}は 0〜{max} にしてください: {bad}",
            what,
            max,
            bad
        )));
    }
    Ok(out)
}

pub fn clean_timed(values: &[u32]) -> Result<Vec<u32>> {
    clean(values, MAX_MINUTES, say!("期限の何分前か"))
}

pub fn clean_date(values: &[u32]) -> Result<Vec<u32>> {
    clean(values, MAX_DAYS, say!("期限の何日前か"))
}

fn local(at: NaiveDateTime) -> Option<i64> {
    Local
        .from_local_datetime(&at)
        .earliest()
        .or_else(|| {
            Local
                .from_local_datetime(&(at + chrono::Duration::hours(1)))
                .earliest()
        })
        .map(|t| t.timestamp())
}

fn parse_date(due: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(date_of(due), "%Y-%m-%d").ok()
}

fn parse_time(due: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(time_of(due)?, "%H:%M").ok()
}

pub fn due_at(due: &str) -> Option<i64> {
    local(parse_date(due)?.and_time(parse_time(due)?))
}

pub fn day_end(due: &str) -> Option<i64> {
    local(parse_date(due)?.succ_opt()?.and_time(NaiveTime::MIN))
}

pub fn fire_times(due: &str, timed: &[u32], date: &[u32], hour: u32) -> Vec<i64> {
    let mut out: Vec<i64> = match due_at(due) {
        Some(at) => timed.iter().map(|m| at - i64::from(*m) * 60).collect(),
        None => {
            let (Some(day), Some(time)) = (parse_date(due), NaiveTime::from_hms_opt(hour, 0, 0))
            else {
                return Vec::new();
            };
            date.iter()
                .filter_map(|d| {
                    let day = day.checked_sub_days(chrono::Days::new(u64::from(*d)))?;
                    local(day.and_time(time))
                })
                .collect()
        }
    };
    out.sort_unstable();
    out.dedup();
    out
}

pub fn headline(title: &str, due: &str, created_at: i64) -> String {
    let created = created_at.div_euclid(1000);
    let Some(today) = Local
        .timestamp_opt(created, 0)
        .single()
        .map(|t| t.date_naive())
    else {
        return say!("「{title}」の期限は {due} です", title, due);
    };
    let Some(day) = parse_date(due) else {
        return say!("「{title}」の期限は {due} です", title, due);
    };
    let days = (day - today).num_days();
    let when = match days {
        0 => say!("今日"; "sentence").to_owned(),
        1 => say!("明日"; "sentence").to_owned(),
        _ => say!(
            "{month}{day}日",
            month = crate::calendar::month_name(day.month()),
            day = day.day()
        ),
    };
    match (due_at(due), time_of(due)) {
        (Some(at), Some(time)) => {
            let left = (at - created + 30).div_euclid(60);
            if left == 0 {
                say!("「{title}」の期限です", title)
            } else if left < 0 {
                say!("「{title}」の期限（{time}）を過ぎました", title, time)
            } else if left < 60 {
                say!("「{title}」の期限まであと {left} 分です", title, left)
            } else if days <= 1 {
                say!("「{title}」の期限は{when}の {time} です", title, when, time)
            } else {
                say!("「{title}」の期限は {when} {time} です", title, when, time)
            }
        }
        _ if days <= 1 => say!("「{title}」の期限は{when}です", title, when),
        _ => say!("「{title}」の期限は {when}です", title, when),
    }
}

fn read_list(store: &Store, key: &str, standard: &[u32]) -> Result<Vec<u32>> {
    Ok(match store.setting(key)? {
        Some(text) => decode(&text),
        None => standard.to_vec(),
    })
}

fn opt_list(text: Option<String>) -> Option<Vec<u32>> {
    text.map(|t| decode(&t))
}

pub(crate) fn save(conn: &Connection, alerts: &TaskAlerts) -> Result<()> {
    if alerts.is_standard() {
        conn.execute(
            "DELETE FROM task_alerts WHERE task_id = ?1",
            params![alerts.task_id],
        )?;
        return Ok(());
    }
    conn.prepare_cached(
        "INSERT INTO task_alerts(task_id, timed, date) VALUES (?1, ?2, ?3) \
         ON CONFLICT(task_id) DO UPDATE SET timed = excluded.timed, date = excluded.date",
    )?
    .execute(params![
        alerts.task_id,
        alerts.timed.as_deref().map(encode),
        alerts.date.as_deref().map(encode),
    ])?;
    Ok(())
}

pub(crate) fn clean_task(alerts: &TaskAlerts) -> Result<TaskAlerts> {
    Ok(TaskAlerts {
        task_id: alerts.task_id.clone(),
        timed: alerts.timed.as_deref().map(clean_timed).transpose()?,
        date: alerts.date.as_deref().map(clean_date).transpose()?,
    })
}

impl Store {
    pub fn due_alert_standard(&self) -> Result<Standard> {
        let hour = match self.setting(HOUR_KEY)? {
            Some(text) => text
                .parse()
                .ok()
                .filter(|h| *h < 24)
                .unwrap_or(STANDARD_HOUR),
            None => STANDARD_HOUR,
        };
        Ok(Standard {
            timed: read_list(self, TIMED_KEY, STANDARD_TIMED)?,
            date: read_list(self, DATE_KEY, STANDARD_DATE)?,
            hour,
        })
    }

    pub fn set_due_alert_timed(&mut self, values: &[u32]) -> Result<()> {
        let values = clean_timed(values)?;
        let text = (values != STANDARD_TIMED).then(|| encode(&values));
        self.set_setting(TIMED_KEY, text.as_deref())
    }

    pub fn set_due_alert_date(&mut self, values: &[u32]) -> Result<()> {
        let values = clean_date(values)?;
        let text = (values != STANDARD_DATE).then(|| encode(&values));
        self.set_setting(DATE_KEY, text.as_deref())
    }

    pub fn set_due_alert_hour(&mut self, hour: u32) -> Result<()> {
        if hour >= 24 {
            return Err(Error::Invalid(say!(
                "知らせる時刻は 0〜23 時にしてください: {hour}",
                hour
            )));
        }
        let text = (hour != STANDARD_HOUR).then(|| hour.to_string());
        self.set_setting(HOUR_KEY, text.as_deref())
    }

    pub fn task_alerts(&self, task_id: &str) -> Result<TaskAlerts> {
        let row = self
            .conn
            .prepare_cached("SELECT timed, date FROM task_alerts WHERE task_id = ?1")?
            .query_row(params![task_id], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                ))
            })
            .optional()?;
        let (timed, date) = row.unwrap_or_default();
        Ok(TaskAlerts {
            task_id: task_id.to_owned(),
            timed: opt_list(timed),
            date: opt_list(date),
        })
    }

    pub fn set_task_alerts(&mut self, alerts: &TaskAlerts) -> Result<()> {
        let alerts = clean_task(alerts)?;
        let exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1)",
            params![alerts.task_id],
            |r| r.get(0),
        )?;
        if !exists {
            return Err(Error::NotFound(say!("タスク {id}", id = alerts.task_id)));
        }
        save(&self.conn, &alerts)
    }

    pub fn task_fire_times(&self, task_id: &str, due: Option<&str>) -> Result<Vec<i64>> {
        let Some(due) = due else {
            return Ok(Vec::new());
        };
        let standard = self.due_alert_standard()?;
        let own = self.task_alerts(task_id)?;
        Ok(fire_times(
            due,
            own.timed.as_deref().unwrap_or(&standard.timed),
            own.date.as_deref().unwrap_or(&standard.date),
            standard.hour,
        ))
    }

    pub(crate) fn all_task_alerts(&self) -> Result<Vec<TaskAlerts>> {
        let mut stmt = self
            .conn
            .prepare("SELECT task_id, timed, date FROM task_alerts ORDER BY task_id")?;
        let rows = stmt.query_map([], |r| {
            Ok(TaskAlerts {
                task_id: r.get(0)?,
                timed: opt_list(r.get(1)?),
                date: opt_list(r.get(2)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> i64 {
        local(NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap()).unwrap()
    }

    #[test]
    fn labels_read_naturally() {
        let names: Vec<String> = TIMED_CHOICES.iter().map(|m| timed_label(*m)).collect();
        assert_eq!(
            names,
            [
                "期限ちょうど",
                "5 分前",
                "10 分前",
                "15 分前",
                "30 分前",
                "1 時間前",
                "2 時間前",
                "1 日前",
                "2 日前",
                "1 週間前"
            ]
        );
        assert_eq!(timed_label(90), "1 時間 30 分前");
        let names: Vec<String> = DATE_CHOICES.iter().map(|d| date_label(*d)).collect();
        assert_eq!(names, ["当日", "前日", "2 日前", "1 週間前"]);
        assert_eq!(summary(&[0, 15], timed_label), "期限ちょうど、15 分前");
        assert_eq!(summary(&[], timed_label), "通知しない");
    }

    #[test]
    fn fire_times_for_timed_and_date_only() {
        assert_eq!(
            fire_times("2026-12-24 18:00", &[0, 5, 1440], &[0], 9),
            [
                at("2026-12-23 18:00"),
                at("2026-12-24 17:55"),
                at("2026-12-24 18:00")
            ]
        );
        assert_eq!(
            fire_times("2026-12-24", &[0], &[0, 1, 7], 8),
            [
                at("2026-12-17 08:00"),
                at("2026-12-23 08:00"),
                at("2026-12-24 08:00")
            ]
        );
        assert!(fire_times("2026-12-24", &[0], &[], 9).is_empty());
        assert!(fire_times("2026-12-24 18:00", &[], &[0], 9).is_empty());
    }

    #[test]
    fn standard_starts_with_the_due_moment_and_can_be_changed() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(s.due_alert_standard().unwrap(), Standard::default());
        s.set_due_alert_timed(&[15, 0, 15]).unwrap();
        s.set_due_alert_date(&[]).unwrap();
        s.set_due_alert_hour(7).unwrap();
        assert_eq!(
            s.due_alert_standard().unwrap(),
            Standard {
                timed: vec![0, 15],
                date: vec![],
                hour: 7
            }
        );
        assert!(s.set_due_alert_timed(&[MAX_MINUTES + 1]).is_err());
        assert!(s.set_due_alert_hour(24).is_err());
        s.set_due_alert_timed(&[0]).unwrap();
        assert_eq!(s.setting(TIMED_KEY).unwrap(), None);
    }

    #[test]
    fn a_task_can_override_and_go_back_to_the_standard() {
        let mut s = Store::open_in_memory().unwrap();
        let draft = TaskDraft {
            title: "感じ".into(),
            due: Some("2026-12-24 18:00".into()),
            ..Default::default()
        };
        let task = s.create_task(None, &draft).unwrap();
        let due = task.due.as_deref();
        assert_eq!(
            s.task_fire_times(&task.id, due).unwrap(),
            [at("2026-12-24 18:00")]
        );
        s.set_task_alerts(&TaskAlerts {
            task_id: task.id.clone(),
            timed: Some(vec![15, 5]),
            date: None,
        })
        .unwrap();
        assert_eq!(
            s.task_fire_times(&task.id, due).unwrap(),
            [at("2026-12-24 17:45"), at("2026-12-24 17:55")]
        );
        assert_eq!(
            s.task_fire_times(&task.id, Some("2026-12-24")).unwrap(),
            [at("2026-12-24 09:00")]
        );
        s.set_task_alerts(&TaskAlerts {
            task_id: task.id.clone(),
            ..Default::default()
        })
        .unwrap();
        assert!(s.task_alerts(&task.id).unwrap().is_standard());
        assert!(s
            .set_task_alerts(&TaskAlerts {
                task_id: "nope".into(),
                timed: Some(vec![]),
                date: None,
            })
            .is_err());
        s.set_task_alerts(&TaskAlerts {
            task_id: task.id.clone(),
            timed: Some(vec![]),
            date: None,
        })
        .unwrap();
        s.delete_task(&task.id).unwrap();
        assert!(s.all_task_alerts().unwrap().is_empty());
    }

    #[test]
    fn export_and_import_keep_the_overrides() {
        let mut s = Store::open_in_memory().unwrap();
        let draft = TaskDraft {
            title: "感じ".into(),
            due: Some("2026-12-24 18:00".into()),
            ..Default::default()
        };
        let task = s.create_task(None, &draft).unwrap();
        let own = TaskAlerts {
            task_id: task.id.clone(),
            timed: Some(vec![5, 15]),
            date: Some(vec![]),
        };
        s.set_task_alerts(&own).unwrap();
        let mut zip = std::io::Cursor::new(Vec::new());
        crate::archive::export(&s, &mut zip).unwrap();
        let mut other = Store::open_in_memory().unwrap();
        zip.set_position(0);
        crate::archive::import(&mut other, zip).unwrap();
        assert_eq!(other.task_alerts(&task.id).unwrap(), own);
    }

    #[test]
    fn changing_a_task_override_can_be_undone() {
        let mut s = Store::open_in_memory().unwrap();
        let task = s.create_task(None, &TaskDraft::titled("感じ")).unwrap();
        s.undo_mark().unwrap();
        s.set_task_alerts(&TaskAlerts {
            task_id: task.id.clone(),
            timed: Some(vec![15]),
            date: None,
        })
        .unwrap();
        s.undo_mark().unwrap();
        assert!(s.undo().unwrap());
        assert!(s.task_alerts(&task.id).unwrap().is_standard());
    }

    #[test]
    fn headlines_say_how_long_is_left() {
        let ms = |text: &str| at(text) * 1000;
        let timed = "2026-12-24 18:00";
        assert_eq!(
            headline("感じ", timed, ms("2026-12-24 18:00") + 3_000),
            "「感じ」の期限です"
        );
        assert_eq!(
            headline("感じ", timed, ms("2026-12-24 17:55")),
            "「感じ」の期限まであと 5 分です"
        );
        assert_eq!(
            headline("感じ", timed, ms("2026-12-24 16:00")),
            "「感じ」の期限は今日の 18:00 です"
        );
        assert_eq!(
            headline("感じ", timed, ms("2026-12-23 18:00")),
            "「感じ」の期限は明日の 18:00 です"
        );
        assert_eq!(
            headline("感じ", timed, ms("2026-12-17 18:00")),
            "「感じ」の期限は 12月24日 18:00 です"
        );
        assert_eq!(
            headline("感じ", timed, ms("2026-12-24 19:00")),
            "「感じ」の期限（18:00）を過ぎました"
        );
        let date = "2026-12-24";
        assert_eq!(
            headline("だ彼", date, ms("2026-12-24 09:00")),
            "「だ彼」の期限は今日です"
        );
        assert_eq!(
            headline("だ彼", date, ms("2026-12-23 09:00")),
            "「だ彼」の期限は明日です"
        );
        assert_eq!(
            headline("だ彼", date, ms("2026-12-17 09:00")),
            "「だ彼」の期限は 12月24日です"
        );
    }
    #[test]
    fn 選べる上限の定数は4週間() {
        assert_eq!(MAX_MINUTES, 40_320);
        assert_eq!(MAX_DAYS, 28);
    }

    #[test]
    fn 時刻の名前は時と分で書く() {
        assert_eq!(hour_label(9), "9:00");
        assert_eq!(hour_label(0), "0:00");
        assert_eq!(timed_label(61), "1 時間 1 分前");
        assert_eq!(timed_label(59), "59 分前");
    }

    #[test]
    fn 通知の値は上限ちょうどまで選べる() {
        assert_eq!(clean_timed(&[MAX_MINUTES]).unwrap(), [MAX_MINUTES]);
        assert!(clean_timed(&[MAX_MINUTES + 1]).is_err());
        assert_eq!(clean_date(&[MAX_DAYS]).unwrap(), [MAX_DAYS]);
        assert!(clean_date(&[MAX_DAYS + 1]).is_err());
    }

    #[test]
    fn 通知はいくつでも付けられて重なりはまとまる() {
        let ten: Vec<u32> = (0..10).collect();
        let many: Vec<u32> = (0..500).collect();
        assert_eq!(clean_timed(&many).unwrap(), many);
        let dup: Vec<u32> = (0..11).map(|n| n % 10).collect();
        assert_eq!(clean_date(&dup).unwrap(), ten);
    }

    #[test]
    fn 日付の通知は並べ替えて重なりをなくす() {
        assert_eq!(clean_date(&[3, 1, 3]).unwrap(), [1, 3]);
        assert_eq!(clean_date(&[]).unwrap(), Vec::<u32>::new());
    }

    #[test]
    fn 残りがちょうど1時間なら時刻で書く() {
        let ms = |text: &str| at(text) * 1000;
        assert_eq!(
            headline("感じ", "2026-12-24 18:00", ms("2026-12-24 17:01")),
            "「感じ」の期限まであと 59 分です"
        );
        assert_eq!(
            headline("感じ", "2026-12-24 18:00", ms("2026-12-24 17:00")),
            "「感じ」の期限は今日の 18:00 です"
        );
    }

    #[test]
    fn 範囲外の時刻の設定は標準に戻る() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_setting(HOUR_KEY, Some("23")).unwrap();
        assert_eq!(s.due_alert_standard().unwrap().hour, 23);
        s.set_setting(HOUR_KEY, Some("24")).unwrap();
        assert_eq!(s.due_alert_standard().unwrap().hour, STANDARD_HOUR);
    }

    #[test]
    fn 期限の知らせは英語でも出る() {
        malakt_words::within(malakt_words::Lang::En, || {
            assert_eq!(timed_label(90), "1 h 30 min before");
            assert_eq!(
                summary(&[0, 1, 2], date_label),
                "On the due date, The day before, 2 days before"
            );
            let at = |time| due_at(&format!("2026-12-24 {time}")).unwrap() * 1000;
            let told = |due, created| headline("q7xk2mvp", due, created);
            assert_eq!(
                told("2026-12-24 18:00", at("17:55")),
                "“q7xk2mvp” is due in 5 min"
            );
            assert_eq!(
                told("2026-12-24 18:00", at("09:00")),
                "“q7xk2mvp” is due today at 18:00"
            );
            assert_eq!(told("2026-12-31", at("09:00")), "“q7xk2mvp” is due Dec 31");
        });
    }
}
