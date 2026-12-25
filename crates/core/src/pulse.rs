use crate::bots::AiBot;
use crate::notice::{AlertBasis, Sweep};
use crate::{Changes, Error, Id, Result, Store};

pub const EXPIRE_EVERY: i64 = 60 * 60;

#[derive(Debug, Default)]
pub struct Pulse {
    pub next_alert: Option<i64>,
    pub next_expiry: Option<i64>,
    swept: Option<(u64, AlertBasis, String)>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Made {
    pub tasks: Vec<Id>,
    pub error: Option<String>,
}

pub fn check_in_key(bot: &str) -> String {
    format!("ai.bot.check_in.{bot}")
}

fn changed_on(bot: &AiBot, day: &str) -> bool {
    chrono::DateTime::from_timestamp_millis(bot.updated_at)
        .map(|at| at.with_timezone(&chrono::Local).format("%Y-%m-%d"))
        .is_some_and(|changed| changed.to_string() == day)
}

impl Pulse {
    pub fn alerts(&mut self, store: &mut Store, now: i64) -> Result<usize> {
        let sweep = self.sweep(store, now);
        self.next_alert = sweep.as_ref().ok().and_then(|sweep| sweep.next);
        if sweep.is_err() {
            self.swept = None;
        }
        Ok(sweep?.made)
    }

    fn sweep(&mut self, store: &mut Store, now: i64) -> Result<Sweep> {
        let basis = store.due_alert_basis()?;
        let day = crate::view::today();
        let since = self.swept.as_ref().map_or(0, |swept| swept.0);
        let (version, changes) = store.task_changes(since)?;
        let same = self
            .swept
            .as_ref()
            .is_some_and(|swept| swept.1 == basis && swept.2 == day);
        let due = self.alert_due(now);
        let sweep = match changes {
            Changes::Tasks(tasks) if same && !due => {
                let mut sweep = if tasks.is_empty() {
                    Sweep::default()
                } else {
                    store.sweep_due_alerts_of(now, &tasks)?
                };
                sweep.next = match (sweep.next, self.next_alert) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
                sweep
            }
            _ => store.sweep_due_alerts(now)?,
        };
        self.swept = Some((version, basis, day));
        Ok(sweep)
    }

    pub fn alert_due(&self, now: i64) -> bool {
        self.next_alert.is_some_and(|at| now >= at)
    }

    pub fn expire(&mut self, store: &mut Store, now: i64) -> Result<usize> {
        if self.next_expiry.is_some_and(|at| now < at) {
            return Ok(0);
        }
        let expiry = store.expire_notices(now);
        let next = expiry.as_ref().map_or(now, |expiry| expiry.next);
        self.next_expiry = Some(next.max(now + EXPIRE_EVERY));
        Ok(expiry?.deleted)
    }

    pub fn beat(&mut self, store: &mut Store, now: &str, seconds: i64) -> Result<bool> {
        let made = store.make_due_tasks(now);
        let alerts = self.alerts(store, seconds)?;
        let expired = self.expire(store, seconds)?;
        match made.error {
            Some(error) => Err(Error::Invalid(error)),
            None => Ok(made.tasks.len() + alerts + expired > 0),
        }
    }
}

impl Store {
    pub fn make_due_tasks(&mut self, now: &str) -> Made {
        let mut made = Made::default();
        let mut errors = Vec::new();
        for (result, what) in [
            (self.sweep_repeats(now), "繰り返しの次の回"),
            (self.sweep_schedules(now), "定時タスクのタスク"),
        ] {
            match result {
                Ok(tasks) => made.tasks.extend(tasks),
                Err(error) => errors.push(format!("{what}を作れませんでした: {error}")),
            }
        }
        made.error = (!errors.is_empty()).then(|| errors.join("\n"));
        made
    }

    pub fn check_in_due(&mut self, bot: &AiBot, day: &str, time: &str) -> Result<bool> {
        let Some(at) = bot.check_in.as_deref().filter(|at| *at <= time) else {
            return Ok(false);
        };
        let key = check_in_key(&bot.id);
        let last = self.setting(&key)?;
        if last.as_deref().is_some_and(|last| last >= day) {
            return Ok(false);
        }
        if last.is_none() && at < time && changed_on(bot, day) {
            self.set_setting(&key, Some(day))?;
            return Ok(false);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::BotPatch;
    use crate::repeat::Rule;
    use crate::TaskDraft;

    fn at(when: &str) -> i64 {
        crate::alert::fire_times(when, &[0], &[], 9)[0]
    }

    fn timed(s: &mut Store, time: &str) -> AiBot {
        let bot = s.create_ai_bot("q7xk2mvp", "").unwrap();
        let patch = BotPatch {
            check_in: Some(Some(time.into())),
            ..Default::default()
        };
        s.update_ai_bot(&bot.id, &patch).unwrap();
        s.ai_bot(&bot.id).unwrap()
    }

    #[test]
    fn one_beat_makes_the_next_repeat_and_the_alert_of_what_is_due() {
        let mut s = Store::open_in_memory().unwrap();
        let task = s.create_task(None, &TaskDraft::titled("w4n9zt")).unwrap();
        let start = "2026-11-27 12:00";
        s.set_repeat(&task.id, Some(&Rule::weekly("2026-11-30")), start)
            .unwrap();
        let mut due = TaskDraft::titled("h8mk45");
        due.due = Some("2026-12-07 08:00".into());
        s.create_task(None, &due).unwrap();
        let mut pulse = Pulse::default();
        let now = "2026-12-07 08:00";
        assert!(pulse.beat(&mut s, now, at(now)).unwrap());
        assert!(s
            .notices(10)
            .unwrap()
            .iter()
            .any(|n| n.task_title == "h8mk45"));
        let tasks = s.tasks(crate::Scope::All, &crate::TaskFilter::default());
        assert!(tasks.unwrap().len() > 2);
        assert!(!pulse.beat(&mut s, now, at(now)).unwrap());
        assert!(!Pulse::default().beat(&mut s, now, at(now)).unwrap());
    }

    #[test]
    fn a_check_in_is_due_from_its_time_until_that_day_is_kept() {
        let mut s = Store::open_in_memory().unwrap();
        let bot = timed(&mut s, "09:00");
        assert!(!s.check_in_due(&bot, "2026-07-11", "08:59").unwrap());
        assert!(s.check_in_due(&bot, "2026-07-11", "09:00").unwrap());
        assert!(s.check_in_due(&bot, "2026-07-11", "10:00").unwrap());
        s.set_setting(&check_in_key(&bot.id), Some("2026-07-11"))
            .unwrap();
        assert!(!s.check_in_due(&bot, "2026-07-11", "10:00").unwrap());
        assert!(s.check_in_due(&bot, "2026-07-12", "09:00").unwrap());
    }

    #[test]
    fn a_check_in_set_to_a_time_already_past_begins_the_next_day() {
        let mut s = Store::open_in_memory().unwrap();
        let bot = timed(&mut s, "00:00");
        let today = crate::view::today();
        assert!(!s.check_in_due(&bot, &today, "23:59").unwrap());
        assert_eq!(
            s.setting(&check_in_key(&bot.id)).unwrap(),
            Some(today.clone())
        );
        let tomorrow = crate::view::add_days(&today, 1);
        assert!(s.check_in_due(&bot, &tomorrow, "00:00").unwrap());
    }
}
