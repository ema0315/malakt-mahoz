use crate::{Result, Store};
use malakt_words::say;

mod greetings;
pub use greetings::GREETINGS;

const KEY: &str = "lock.enabled";
const OLD_KEY: &str = "lock.passphrase_hash";

const OPEN_KEY: &str = "lock.open_at";
pub const OPEN_FOR: i64 = 150;

pub fn greeting(turn: u64) -> &'static str {
    GREETINGS[(turn % GREETINGS.len() as u64) as usize]
}

pub fn mark_open(store: &mut Store, now: i64) -> Result<()> {
    store.set_setting(OPEN_KEY, Some(&now.to_string()))
}

pub fn mark_closed(store: &mut Store) -> Result<()> {
    store.set_setting(OPEN_KEY, None)
}

const HANDED_KEY: &str = "lock.handed_at";
const HANDED_FOR: i64 = 60;

pub fn hand_over(store: &mut Store, now: i64) -> Result<()> {
    if is_enabled(store)? {
        store.set_setting(HANDED_KEY, Some(&now.to_string()))?;
        mark_open(store, now)?;
    }
    Ok(())
}

pub fn drop_handoff(store: &mut Store) -> Result<()> {
    store.set_setting(HANDED_KEY, None)
}

pub fn take_over(store: &mut Store, now: i64) -> Result<bool> {
    let Some(at) = store.setting(HANDED_KEY)? else {
        return Ok(false);
    };
    store.set_setting(HANDED_KEY, None)?;
    Ok(at
        .parse::<i64>()
        .is_ok_and(|at| (now - at).abs() <= HANDED_FOR))
}

const CLOSED_KEY: &str = "lock.closed_at";
const USED_KEY: &str = "lock.session_used_at";
pub const MARK_EVERY: i64 = 60;
const USE_EVERY: i64 = 20;

#[derive(Default)]
pub struct Gate {
    version: Option<i64>,
    open: Option<String>,
    closed: Option<String>,
    used: i64,
    told: i64,
}

impl Gate {
    pub fn from_now(store: &Store) -> Result<Self> {
        Ok(Self {
            open: store.setting(OPEN_KEY)?,
            closed: store.setting(CLOSED_KEY)?,
            ..Self::default()
        })
    }

    pub fn turned(&mut self, store: &Store, open: bool, now: i64) -> Result<Option<bool>> {
        let version = store.data_version()?;
        if self.version == Some(version) {
            return Ok(None);
        }
        let opened = std::mem::replace(&mut self.open, store.setting(OPEN_KEY)?) != self.open;
        let closed = std::mem::replace(&mut self.closed, store.setting(CLOSED_KEY)?) != self.closed;
        let used = store.setting(USED_KEY)?.and_then(|v| v.parse().ok());
        self.used = used.unwrap_or(0);
        self.version = Some(version);
        Ok(match open {
            true => (closed && self.open.is_none()).then_some(false),
            false => (opened && !self.needs_mark(now, OPEN_FOR)).then_some(true),
        })
    }

    fn needs_mark(&self, now: i64, every: i64) -> bool {
        let at = self.open.as_ref().and_then(|v| v.parse::<i64>().ok());
        at.is_none_or(|at| (now - at).abs() >= every)
    }

    pub fn keep_open(&mut self, store: &mut Store, now: i64) -> Result<()> {
        if self.needs_mark(now, MARK_EVERY) {
            mark_open(store, now)?;
            self.open = Some(now.to_string());
        }
        Ok(())
    }

    pub fn leave(&mut self, store: &mut Store) -> Result<()> {
        self.open = None;
        mark_closed(store)
    }

    pub fn lock(&mut self, store: &mut Store) -> Result<()> {
        let before: Option<i64> = store.setting(CLOSED_KEY)?.and_then(|at| at.parse().ok());
        let at = before
            .map_or(0, |at| at + 1)
            .max(crate::now_ms())
            .to_string();
        store.set_setting(CLOSED_KEY, Some(&at))?;
        self.closed = Some(at);
        store.set_setting(HANDED_KEY, None)?;
        forget_use(store)?;
        self.used = 0;
        self.told = 0;
        self.leave(store)
    }

    pub fn share_use(&mut self, store: &mut Store, last: i64) -> Result<i64> {
        if last - self.told >= USE_EVERY && last > self.used {
            store.set_setting(USED_KEY, Some(&last.to_string()))?;
            self.told = last;
            self.used = last;
        }
        Ok(last.max(self.used))
    }

    pub fn keep_use(&mut self, store: &mut Store, last: i64) -> Result<()> {
        let last = last.max(self.used);
        store.set_setting(USED_KEY, Some(&last.to_string()))?;
        self.used = last;
        Ok(())
    }
}

pub fn resume(store: &Store, now: i64) -> Result<Option<i64>> {
    let used = store.setting(USED_KEY)?.and_then(|v| v.parse::<i64>().ok());
    let after = auto_after(store)?;
    Ok(used.filter(|at| still_open(*at, now, after)))
}

pub fn still_open(used: i64, now: i64, after: Option<u32>) -> bool {
    after.is_none_or(|minutes| used <= now && !idle_long_enough(used, now, minutes))
}

pub fn forget_use(store: &mut Store) -> Result<()> {
    store.set_setting(USED_KEY, None)
}

std::thread_local! {
    static TRUSTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn trust_this_thread(on: bool) {
    TRUSTED.set(on);
}

pub fn allows_outside(store: &Store, now: i64) -> Result<bool> {
    if TRUSTED.get() {
        return Ok(true);
    }
    if !is_enabled(store)? {
        return Ok(true);
    }
    let open_at = store.setting(OPEN_KEY)?.and_then(|v| v.parse::<i64>().ok());
    Ok(open_at.is_some_and(|at| (now - at).abs() <= OPEN_FOR))
}

pub fn write_while_unlocked<T>(
    store: &mut Store,
    write: impl FnOnce(&mut Store) -> Result<T>,
) -> Result<T> {
    write_together(store, |store| {
        if !allows_outside(store, crate::now_ms() / 1000)? {
            return Err(crate::Error::Invalid(say!("ロック中です").into()));
        }
        write(store)
    })
}

pub fn write_together<T>(
    store: &mut Store,
    write: impl FnOnce(&mut Store) -> Result<T>,
) -> Result<T> {
    store.conn.execute_batch("BEGIN IMMEDIATE")?;
    let result = (|| {
        let value = write(store)?;
        store.conn.execute_batch("COMMIT")?;
        Ok(value)
    })();
    if result.is_err() && !store.conn.is_autocommit() {
        store.conn.execute_batch("ROLLBACK")?;
    }
    result
}

const AUTO_KEY: &str = "lock.auto_minutes";

const PHONE_AUTO: u32 = 30;

pub const AUTO_CHOICES: [u32; 7] = [1, 5, 10, 15, 30, 60, 120];

pub fn auto_after(store: &Store) -> Result<Option<u32>> {
    Ok(store
        .setting(AUTO_KEY)?
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|m| AUTO_CHOICES.contains(m)))
}

pub fn phone_auto_after(store: &Store) -> Result<Option<u32>> {
    match store.setting(AUTO_KEY)? {
        None => Ok(Some(PHONE_AUTO)),
        Some(_) => auto_after(store),
    }
}

pub fn set_phone_auto_after(store: &mut Store, minutes: Option<u32>) -> Result<()> {
    match minutes {
        None => store.set_setting(AUTO_KEY, Some("0")),
        Some(_) => set_auto_after(store, minutes),
    }
}

pub fn set_auto_after(store: &mut Store, minutes: Option<u32>) -> Result<()> {
    match minutes {
        None => store.set_setting(AUTO_KEY, None),
        Some(m) if AUTO_CHOICES.contains(&m) => store.set_setting(AUTO_KEY, Some(&m.to_string())),
        Some(m) => Err(crate::Error::Invalid(say!(
            "自動でロックするまでの時間は {choices} 分のどれかです: {m}",
            choices = AUTO_CHOICES.map(|c| c.to_string()).join(" / "),
            m
        ))),
    }
}

pub fn idle_long_enough(last_input: i64, now: i64, minutes: u32) -> bool {
    now - last_input >= i64::from(minutes) * 60
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LockedNotices {
    #[default]
    Title,
    Hidden,
}

impl LockedNotices {
    pub const ALL: [LockedNotices; 2] = [LockedNotices::Title, LockedNotices::Hidden];

    pub fn code(self) -> &'static str {
        match self {
            LockedNotices::Title => "title",
            LockedNotices::Hidden => "hidden",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|n| n.code() == code)
    }

    pub fn label(self) -> &'static str {
        match self {
            LockedNotices::Title => say!("タイトルを出す"),
            LockedNotices::Hidden => say!("タイトルを出さない"),
        }
    }
}

const NOTICES_KEY: &str = "lock.notices";

pub fn locked_notices(store: &Store) -> Result<LockedNotices> {
    Ok(store
        .setting(NOTICES_KEY)?
        .and_then(|v| LockedNotices::parse(&v))
        .unwrap_or_default())
}

pub fn set_locked_notices(store: &mut Store, notices: LockedNotices) -> Result<()> {
    match notices {
        LockedNotices::Title => store.set_setting(NOTICES_KEY, None),
        other => store.set_setting(NOTICES_KEY, Some(other.code())),
    }
}

const BOT_KEY: &str = "lock.screen_bot";

pub fn shows_bot(store: &Store) -> Result<bool> {
    Ok(store.setting(BOT_KEY)?.as_deref() != Some("0"))
}

pub fn set_shows_bot(store: &mut Store, shows: bool) -> Result<()> {
    store.set_setting(BOT_KEY, (!shows).then_some("0"))
}

pub fn is_enabled(store: &Store) -> Result<bool> {
    Ok(store.setting(KEY)?.is_some() || store.setting(OLD_KEY)?.is_some())
}

pub fn enable(store: &mut Store) -> Result<()> {
    store.set_setting(KEY, Some("1"))?;
    store.set_setting(OLD_KEY, None)
}

pub fn disable(store: &mut Store) -> Result<()> {
    store.set_setting(KEY, None)?;
    store.set_setting(OLD_KEY, None)
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_turn_greets_with_the_next_message_and_wraps_around() {
        use super::{greeting, GREETINGS};
        assert_eq!(greeting(0), GREETINGS[0]);
        assert_eq!(greeting(199), GREETINGS[199]);
        assert_eq!(greeting(200), GREETINGS[0]);
    }

    use super::*;

    #[test]
    fn the_bot_is_on_the_lock_screen_until_it_is_turned_off() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(shows_bot(&s).unwrap());
        set_shows_bot(&mut s, false).unwrap();
        assert!(!shows_bot(&s).unwrap());
        set_shows_bot(&mut s, true).unwrap();
        assert!(shows_bot(&s).unwrap());
    }

    #[test]
    fn two_screens_on_one_computer_open_and_lock_together() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Store::open(dir.path().join("q7.sqlite3")).unwrap();
        let (mut a, mut b) = (open(), open());
        enable(&mut a).unwrap();
        let mut one = Gate::from_now(&a).unwrap();
        let mut two = Gate::from_now(&b).unwrap();
        assert_eq!(two.turned(&b, false, 1_000).unwrap(), None);

        one.keep_open(&mut a, 1_000).unwrap();
        assert_eq!(two.turned(&b, false, 1_001).unwrap(), Some(true));
        assert_eq!(two.turned(&b, true, 1_002).unwrap(), None);

        one.leave(&mut a).unwrap();
        assert_eq!(two.turned(&b, true, 1_003).unwrap(), None);
        two.keep_open(&mut b, 1_003).unwrap();
        assert!(allows_outside(&a, 1_004).unwrap());

        two.lock(&mut b).unwrap();
        assert_eq!(one.turned(&a, true, 1_005).unwrap(), Some(false));
        assert!(!allows_outside(&a, 1_005).unwrap());
    }

    #[test]
    fn using_either_screen_counts_for_both() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Store::open(dir.path().join("q7.sqlite3")).unwrap();
        let (mut a, mut b) = (open(), open());
        let (mut one, mut two) = (Gate::default(), Gate::default());
        one.share_use(&mut a, 1_000).unwrap();
        two.turned(&b, true, 1_000).unwrap();
        assert_eq!(two.share_use(&mut b, 900).unwrap(), 1_000);
    }

    #[test]
    fn every_lock_is_noticed_even_in_the_same_millisecond() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("h6wz3p");
        let (mut a, mut b) = (Store::open(&path).unwrap(), Store::open(&path).unwrap());
        enable(&mut a).unwrap();
        let mut one = Gate::from_now(&a).unwrap();
        let mut two = Gate::from_now(&b).unwrap();
        for _ in 0..200 {
            one.lock(&mut a).unwrap();
            assert_eq!(two.turned(&b, true, 0).unwrap(), Some(false));
            two.lock(&mut b).unwrap();
            assert_eq!(one.turned(&a, true, 0).unwrap(), Some(false));
        }
    }

    #[test]
    fn another_writer_cannot_change_a_task_between_read_and_save() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("9dfx2g");
        let mut editor = Store::open(&path).unwrap();
        let mut other = Store::open(&path).unwrap();
        other.conn.busy_timeout(std::time::Duration::ZERO).unwrap();
        let id = editor
            .create_task(None, &crate::TaskDraft::titled("hj8q4c"))
            .unwrap()
            .id;
        let saved = write_while_unlocked(&mut editor, |s| {
            let mut draft = crate::TaskDraft::from(&s.task(&id)?);
            let err = other
                .update_task(&id, &crate::TaskDraft::titled("p5kw78"))
                .unwrap_err();
            assert!(matches!(err, crate::Error::Db(e)
                if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)));
            draft.title = "j2k4ng".into();
            s.update_task(&id, &draft)
        })
        .unwrap();
        assert_eq!(other.task(&id).unwrap(), saved);
        other
            .update_task(&id, &crate::TaskDraft::titled("p5kw78"))
            .unwrap();
        assert_eq!(editor.task(&id).unwrap().title, "p5kw78");
    }

    #[test]
    fn lock_lifecycle() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(!is_enabled(&s).unwrap());
        enable(&mut s).unwrap();
        assert!(is_enabled(&s).unwrap());
        enable(&mut s).unwrap();
        assert!(is_enabled(&s).unwrap());
        disable(&mut s).unwrap();
        assert!(!is_enabled(&s).unwrap());
    }

    #[test]
    fn outside_commands_read_only_while_the_app_is_unlocked() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(allows_outside(&s, 1_000).unwrap());
        enable(&mut s).unwrap();
        assert!(!allows_outside(&s, 1_000).unwrap());
        mark_open(&mut s, 1_000).unwrap();
        assert!(allows_outside(&s, 1_000).unwrap());
        assert!(allows_outside(&s, 1_000 + OPEN_FOR).unwrap());
        assert!(!allows_outside(&s, 1_001 + OPEN_FOR).unwrap());
        assert!(!allows_outside(&s, 999 - OPEN_FOR).unwrap());
        mark_open(&mut s, 2_000).unwrap();
        mark_closed(&mut s).unwrap();
        assert!(!allows_outside(&s, 2_000).unwrap());
        s.set_setting(OPEN_KEY, Some("soon")).unwrap();
        assert!(!allows_outside(&s, 2_000).unwrap());
        disable(&mut s).unwrap();
        assert!(allows_outside(&s, 2_000).unwrap());
    }

    #[test]
    fn a_phone_locks_after_30_minutes_until_another_time_is_chosen() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(phone_auto_after(&s).unwrap(), Some(30));
        assert_eq!(auto_after(&s).unwrap(), None);
        set_phone_auto_after(&mut s, Some(5)).unwrap();
        assert_eq!(phone_auto_after(&s).unwrap(), Some(5));
        set_phone_auto_after(&mut s, None).unwrap();
        assert_eq!(phone_auto_after(&s).unwrap(), None);
        assert_eq!(auto_after(&s).unwrap(), None);
    }

    #[test]
    fn an_unlock_handed_to_another_profile_is_taken_once() {
        let mut s = Store::open_in_memory().unwrap();
        hand_over(&mut s, 1_000).unwrap();
        assert!(!take_over(&mut s, 1_000).unwrap());
        enable(&mut s).unwrap();
        hand_over(&mut s, 1_000).unwrap();
        assert!(allows_outside(&s, 1_000).unwrap());
        assert!(take_over(&mut s, 1_010).unwrap());
        assert!(!take_over(&mut s, 1_010).unwrap());
        hand_over(&mut s, 1_000).unwrap();
        assert!(!take_over(&mut s, 1_001 + HANDED_FOR).unwrap());
    }

    #[test]
    fn auto_lock_minutes() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(auto_after(&s).unwrap(), None);
        set_auto_after(&mut s, Some(15)).unwrap();
        assert_eq!(auto_after(&s).unwrap(), Some(15));
        assert!(set_auto_after(&mut s, Some(7)).is_err());
        assert!(set_auto_after(&mut s, Some(0)).is_err());
        assert_eq!(auto_after(&s).unwrap(), Some(15));
        set_auto_after(&mut s, None).unwrap();
        assert_eq!(auto_after(&s).unwrap(), None);
        s.set_setting(AUTO_KEY, Some("7")).unwrap();
        assert_eq!(auto_after(&s).unwrap(), None);
        s.set_setting(AUTO_KEY, Some("soon")).unwrap();
        assert_eq!(auto_after(&s).unwrap(), None);
    }

    #[test]
    fn an_open_session_resumes_only_within_the_time_to_lock() {
        let mut s = Store::open_in_memory().unwrap();
        enable(&mut s).unwrap();
        set_auto_after(&mut s, Some(5)).unwrap();
        assert_eq!(resume(&s, 1_000).unwrap(), None);
        Gate::default().keep_use(&mut s, 1_000).unwrap();
        assert_eq!(resume(&s, 1_299).unwrap(), Some(1_000));
        assert_eq!(resume(&s, 1_300).unwrap(), None);
        assert_eq!(resume(&s, 1_000).unwrap(), Some(1_000));
        assert_eq!(resume(&s, 999).unwrap(), None);
    }

    #[test]
    fn an_open_session_without_auto_lock_resumes_at_any_time() {
        let mut s = Store::open_in_memory().unwrap();
        enable(&mut s).unwrap();
        Gate::default().keep_use(&mut s, 1_000).unwrap();
        assert_eq!(resume(&s, 1_000_000).unwrap(), Some(1_000));
    }

    #[test]
    fn a_session_stays_open_until_the_time_to_lock_has_passed() {
        assert!(still_open(1_000, 1_299, Some(5)));
        assert!(!still_open(1_000, 1_300, Some(5)));
        assert!(still_open(1_000, 1_000, Some(5)));
        assert!(!still_open(1_000, 999, Some(5)));
        assert!(still_open(1_000, 999, None));
    }

    #[test]
    fn locking_ends_the_session() {
        let mut s = Store::open_in_memory().unwrap();
        enable(&mut s).unwrap();
        let mut gate = Gate::default();
        gate.share_use(&mut s, 1_000).unwrap();
        gate.lock(&mut s).unwrap();
        assert_eq!(resume(&s, 1_000).unwrap(), None);
        gate.share_use(&mut s, 1_001).unwrap();
        assert_eq!(resume(&s, 1_001).unwrap(), Some(1_001));
    }

    #[test]
    fn idle_time() {
        assert!(!idle_long_enough(1_000, 1_000, 1));
        assert!(!idle_long_enough(1_000, 1_059, 1));
        assert!(idle_long_enough(1_000, 1_060, 1));
        assert!(!idle_long_enough(1_000, 1_000 + 30 * 60 - 1, 30));
        assert!(idle_long_enough(1_000, 1_000 + 30 * 60, 30));
        assert!(!idle_long_enough(1_000, 0, 1));
    }

    #[test]
    fn what_locked_notices_show() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(locked_notices(&s).unwrap(), LockedNotices::Title);
        set_locked_notices(&mut s, LockedNotices::Hidden).unwrap();
        assert_eq!(locked_notices(&s).unwrap(), LockedNotices::Hidden);
        set_locked_notices(&mut s, LockedNotices::Title).unwrap();
        assert_eq!(locked_notices(&s).unwrap(), LockedNotices::Title);
        assert!(s.setting(NOTICES_KEY).unwrap().is_none());
        s.set_setting(NOTICES_KEY, Some("all")).unwrap();
        assert_eq!(locked_notices(&s).unwrap(), LockedNotices::Title);
        for n in LockedNotices::ALL {
            assert_eq!(LockedNotices::parse(n.code()), Some(n));
        }
    }

    #[test]
    fn a_lock_from_the_old_version_stays_locked() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_setting(OLD_KEY, Some("$argon2id$old")).unwrap();
        assert!(is_enabled(&s).unwrap());
        enable(&mut s).unwrap();
        assert!(s.setting(OLD_KEY).unwrap().is_none());
        assert!(is_enabled(&s).unwrap());

        s.set_setting(OLD_KEY, Some("$argon2id$old")).unwrap();
        disable(&mut s).unwrap();
        assert!(!is_enabled(&s).unwrap());
    }

    #[test]
    fn ロック中の通知の名前() {
        assert_eq!(LockedNotices::Title.label(), "タイトルを出す");
        assert_eq!(LockedNotices::Hidden.label(), "タイトルを出さない");
    }

    #[test]
    fn a_screen_started_while_open_is_not_told_of_the_opening_again() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Store::open(dir.path().join("q7.sqlite3")).unwrap();
        let (mut a, b) = (open(), open());
        enable(&mut a).unwrap();
        let mut one = Gate::from_now(&a).unwrap();
        one.keep_open(&mut a, 1_000).unwrap();
        let mut two = Gate::from_now(&b).unwrap();
        a.set_setting("q7xk2mvp", Some("1")).unwrap();
        assert_eq!(two.turned(&b, false, 1_001).unwrap(), None);
    }
}
