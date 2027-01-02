use gpui_kit::*;
use malakt_core::{lock, Store};
use malakt_words::say;

pub struct Db {
    pub store: Store,
    pub unlocked: bool,
    pub verifying: bool,
    greeting: u64,
    pub opened_dir: std::path::PathBuf,
    data_version: i64,
    pub outside: u64,
    pub(crate) talks: malakt_core::talks::Known,
    gate: lock::Gate,
    marked: Option<bool>,
    pub last_input: i64,
    pulse: malakt_core::pulse::Pulse,
    pub repeat_error: Option<String>,
    pub pr_error: Option<(u64, String)>,
    remote: bool,
    input_sent: i64,
    verifying_in: Option<u64>,
}

pub const KEY: &str = "db";

const INPUT_EVERY: i64 = 15;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Lock,
    Unlock,
    Verifying { on: bool },
    Input { at: i64 },
    Changed,
}

impl crate::ipc::Shared for Db {
    type Cmd = Cmd;

    fn shown(
        &self,
        _only: Option<&std::collections::HashSet<String>>,
        _cx: &App,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut fields = serde_json::Map::new();
        fields.insert("unlocked".into(), self.unlocked.into());
        fields.insert("verifying".into(), self.verifying.into());
        fields.insert("greeting".into(), self.greeting.into());
        fields
    }

    fn take(&mut self, fields: serde_json::Map<String, serde_json::Value>, cx: &mut Context<Self>) {
        if let Some(unlocked) = crate::ipc::field::<bool>(&fields, "unlocked") {
            if self.unlocked != unlocked {
                self.unlocked = unlocked;
                if !unlocked {
                    self.forget_held();
                }
                cx.notify();
            }
        }
        if let Some(greeting) = crate::ipc::field::<u64>(&fields, "greeting") {
            if self.greeting != greeting {
                self.greeting = greeting;
                cx.notify();
            }
        }
        if let Some(verifying) = crate::ipc::field::<bool>(&fields, "verifying") {
            if self.verifying != verifying {
                self.verifying = verifying;
                cx.notify();
            }
        }
    }

    fn run(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        let now = unix_now();
        match cmd {
            Cmd::Lock => {
                if self.unlocked && lock::is_enabled(&self.store).unwrap_or(false) {
                    self.unlocked = false;
                    self.greeting = self.greeting.wrapping_add(1);
                    self.sync_open_mark(now);
                    self.forget_held();
                    cx.notify();
                }
            }
            Cmd::Unlock => {
                self.last_input = now;
                if !self.unlocked {
                    self.unlocked = true;
                    self.sync_open_mark(now);
                    cx.notify();
                }
            }
            Cmd::Verifying { on } => {
                let asker = crate::ipc::caller(cx).unwrap_or(OWN_PROCESS);
                if on {
                    self.start_verifying(asker, cx);
                } else {
                    self.end_verifying(asker, cx);
                }
            }
            Cmd::Input { at } => self.last_input = self.last_input.max(at),
            Cmd::Changed => self.follow_change(cx),
        }
    }

    fn take_event(&mut self, event: serde_json::Value, cx: &mut Context<Self>) {
        if event.get("changed").is_some() {
            self.follow_change(cx);
        }
    }
}

#[cfg(test)]
const OPEN_MARK_EVERY: i64 = lock::MARK_EVERY;

const OWN_PROCESS: u64 = 0;

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub struct Shared(pub Entity<Db>);

impl Global for Shared {}

fn opened_root() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "malakt-mahoz-opened{}",
        crate::profiles::suffix_of(&crate::profiles::current_id())
    ))
}

pub fn clear_stale_opened() {
    let _ = std::fs::remove_dir_all(opened_root());
}

impl Db {
    fn new(store: Store, unlocked: bool) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let opened_dir = opened_root().join(format!("{}-{n}", std::process::id()));
        let data_version = store.data_version().unwrap_or(0);
        let gate = lock::Gate::from_now(&store).unwrap_or_default();
        Self {
            store,
            unlocked,
            verifying: false,
            greeting: unix_now() as u64,
            opened_dir,
            data_version,
            outside: 0,
            talks: Default::default(),
            gate,
            marked: None,
            last_input: unix_now(),
            pulse: Default::default(),
            repeat_error: None,
            pr_error: None,
            remote: false,
            input_sent: 0,
            verifying_in: None,
        }
    }

    fn start_verifying(&mut self, asker: u64, cx: &mut Context<Self>) -> bool {
        if self.verifying {
            return false;
        }
        self.verifying = true;
        self.verifying_in = Some(asker);
        cx.notify();
        true
    }

    fn end_verifying(&mut self, asker: u64, cx: &mut Context<Self>) {
        if self.verifying_in == Some(asker) {
            self.verifying = false;
            self.verifying_in = None;
            cx.notify();
        }
    }

    pub fn sweep_repeats(&mut self, now: &str) -> bool {
        if self.at_phone() {
            return false;
        }
        let made = self.store.make_due_tasks(now);
        let changed = self.repeat_error != made.error;
        self.repeat_error = made.error;
        !made.tasks.is_empty() || changed
    }

    pub fn expire_notices(&mut self, now: i64) -> bool {
        !self.remote
            && !self.at_phone()
            && self
                .pulse
                .expire(&mut self.store, now)
                .is_ok_and(|deleted| deleted > 0)
    }

    pub fn idle_lock_due(&self, now: i64) -> bool {
        !self.remote
            && self.unlocked
            && lock::is_enabled(&self.store).unwrap_or(false)
            && lock::auto_after(&self.store)
                .ok()
                .flatten()
                .is_some_and(|minutes| lock::idle_long_enough(self.last_input, now, minutes))
    }

    pub fn sync_open_mark(&mut self, now: i64) {
        if self.remote {
            return;
        }
        let open = self.unlocked && lock::is_enabled(&self.store).unwrap_or(false);
        if !open {
            let done = match self.marked {
                Some(true) => self.gate.lock(&mut self.store),
                Some(false) => return,
                None => self.gate.leave(&mut self.store),
            };
            if done.is_ok() {
                self.marked = Some(false);
            }
        } else if self.gate.keep_open(&mut self.store, now).is_ok() {
            self.marked = Some(true);
        }
    }

    pub fn close_open_mark(&mut self) {
        if self.remote {
            return;
        }
        if self.unlocked && lock::is_enabled(&self.store).unwrap_or(false) {
            if let Err(error) = lock::drop_handoff(&mut self.store) {
                eprintln!(
                    "{}",
                    say!("ロックを解除した状態を保存できませんでした: {error}", error)
                );
            }
            if let Err(error) = self.gate.keep_use(&mut self.store, self.last_input) {
                eprintln!(
                    "{}",
                    say!("ロックを解除した状態を保存できませんでした: {error}", error)
                );
            }
        }
        if self.gate.leave(&mut self.store).is_ok() {
            self.marked = Some(false);
        }
    }

    fn turned_outside(&mut self, now: i64) -> Option<bool> {
        if self.remote || !lock::is_enabled(&self.store).unwrap_or(false) {
            return None;
        }
        let turned = self.gate.turned(&self.store, self.unlocked, now).ok()?;
        match turned {
            Some(false) => self.marked = Some(false),
            Some(true) => {
                lock::take_over(&mut self.store, now).ok()?;
            }
            None => {}
        }
        if self.unlocked && turned != Some(false) {
            if let Ok(last) = self.gate.share_use(&mut self.store, self.last_input) {
                self.last_input = last;
            }
        }
        turned
    }

    pub fn take_notices(&mut self, now: i64) -> (Vec<malakt_core::notice::Notice>, bool) {
        if self.at_phone() {
            return (Vec::new(), false);
        }
        let made = self.pulse.alerts(&mut self.store, now).unwrap_or_default();
        let pending = self.store.take_notices().unwrap_or_default();
        (pending, made > 0)
    }

    pub fn is_remote(&self) -> bool {
        self.remote
    }

    pub fn at_phone(&self) -> bool {
        self.store.holder().is_ok_and(|holder| holder.is_some())
    }

    pub fn only_views(&self) -> bool {
        self.at_phone() && !self.store.lent().unwrap_or_default()
    }

    fn unsent(&self) -> bool {
        let unsent = |s: &Store| Ok::<_, malakt_core::Error>(s.lent()? && s.unsent()?);
        unsent(&self.store).unwrap_or_default()
    }

    fn follow_change(&mut self, cx: &mut Context<Self>) {
        if self.changed_outside() {
            cx.notify();
            cx.defer(after_outside);
        }
    }

    pub fn changed_outside(&mut self) -> bool {
        let version = self.store.data_version().unwrap_or(self.data_version);
        let changed = std::mem::replace(&mut self.data_version, version) != version;
        if changed {
            self.outside += 1;
            if let Err(error) = self.store.follow_holder() {
                eprintln!(
                    "{}",
                    say!("プロファイルの持ち主を読めませんでした: {error}", error)
                );
            }
        }
        changed
    }

    pub fn clear_opened(&self) {
        let _ = std::fs::remove_dir_all(&self.opened_dir);
    }

    pub fn forget_held(&mut self) {
        self.clear_opened();
        if let Err(error) = self.store.forget_in_memory() {
            eprintln!(
                "{}",
                say!(
                    "ロックしたときに、メモリの中のデータを消せませんでした: {error}",
                    error
                )
            );
        }
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        self.clear_opened();
    }
}

pub fn mark_read(
    db: &Entity<Db>,
    cx: &mut App,
    f: impl FnOnce(&mut Store) -> malakt_core::Result<usize>,
) -> malakt_core::Result<usize> {
    db.update(cx, |db, cx| {
        let read = f(&mut db.store)?;
        if read > 0 {
            cx.notify();
        }
        Ok(read)
    })
}

pub fn record_faults(db: &Entity<Db>, texts: &[gpui_kit::SharedString], cx: &mut App) {
    db.update(cx, |db, cx| {
        let mut made = false;
        for text in texts {
            made |= db.store.add_fault_notice(text).unwrap_or_default();
        }
        if made {
            cx.notify();
        }
    });
}

pub fn init(mut store: Store, cx: &mut App) {
    let _ = store.ensure_self();
    let remote = crate::ipc::is_child(cx);
    let enabled = lock::is_enabled(&store).unwrap_or(false);
    let handed = enabled && !remote && lock::take_over(&mut store, unix_now()).unwrap_or(false);
    let resumed = match enabled && !remote && !handed {
        true => lock::resume(&store, unix_now()).ok().flatten(),
        false => None,
    };
    let unlocked = !enabled || handed || resumed.is_some();
    if !unlocked && !remote {
        if let Err(error) = lock::forget_use(&mut store) {
            eprintln!(
                "{}",
                say!("ロックを解除した状態を消せませんでした: {error}", error)
            );
        }
    }
    let db = cx.new(|_| {
        let mut db = Db::new(store, unlocked);
        db.remote = remote;
        db.last_input = resumed.unwrap_or(db.last_input);
        if !unlocked {
            db.marked = Some(false);
        }
        db.sync_open_mark(unix_now());
        db
    });
    cx.set_global(Shared(db.clone()));
    if remote {
        crate::ipc::hold(KEY, &db, cx);
        cx.observe(&db, |_, cx| {
            crate::ipc::call(KEY, &Cmd::Changed, cx);
        })
        .detach();
    } else {
        crate::ipc::share(KEY, &db, cx);
        crate::ipc::on_child_gone(
            {
                let db = db.downgrade();
                move |child, cx| {
                    db.update(cx, |db, cx| db.end_verifying(child, cx)).ok();
                }
            },
            cx,
        );
        cx.observe(&db, |_, cx| {
            if crate::ipc::child_count(cx) > 0 {
                crate::ipc::send_event(KEY, serde_json::json!({ "changed": true }), cx);
            }
        })
        .detach();
    }
}

pub fn unlock(cx: &mut App) {
    let db = shared(cx);
    let remote = db.read(cx).remote;
    db.update(cx, |db, cx| {
        db.unlocked = true;
        cx.notify();
    });
    if remote {
        if !crate::ipc::call(KEY, &Cmd::Unlock, cx) {
            eprintln!(
                "{}",
                say!("ロックを解除したことを、ほかのウィンドウに送れませんでした")
            );
        }
    } else {
        sync_open_mark(cx);
    }
}

pub fn begin_verifying(cx: &mut App) -> bool {
    let db = shared(cx);
    if !db.update(cx, |db, cx| db.start_verifying(OWN_PROCESS, cx)) {
        return false;
    }
    if db.read(cx).remote && !crate::ipc::call(KEY, &Cmd::Verifying { on: true }, cx) {
        eprintln!(
            "{}",
            say!("パスキーで確認していることを、ほかのウィンドウに送れませんでした")
        );
    }
    true
}

pub fn end_verifying(cx: &mut App) {
    let db = shared(cx);
    let remote = db.read(cx).remote;
    if remote && crate::ipc::call(KEY, &Cmd::Verifying { on: false }, cx) {
        return;
    }
    db.update(cx, |db, cx| db.end_verifying(OWN_PROCESS, cx));
}

pub fn shared(cx: &App) -> Entity<Db> {
    cx.global::<Shared>().0.clone()
}

pub fn note_input(cx: &mut App) {
    let now = unix_now();
    let db = shared(cx);
    if db.read(cx).last_input != now {
        db.update(cx, |db, _| db.last_input = now);
    }
    let (remote, sent) = {
        let db = db.read(cx);
        (db.remote, db.input_sent)
    };
    if remote && now - sent >= INPUT_EVERY {
        db.update(cx, |db, _| db.input_sent = now);
        crate::ipc::call(KEY, &Cmd::Input { at: now }, cx);
    }
}

pub fn input_watcher() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, _| {
            window.on_mouse_event(|_: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note_input(cx);
                }
            });
            window.on_mouse_event(|_: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note_input(cx);
                }
            });
            window.on_mouse_event(|_: &ScrollEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note_input(cx);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

pub fn watch_keys(cx: &mut App) {
    cx.intercept_keystrokes(|_, _, cx| note_input(cx)).detach();
}

fn after_outside(cx: &mut App) {
    crate::pr_times::nudge(cx);
    crate::on_top::answer_asks(cx);
}

fn follow_outside(now: i64, cx: &mut App) {
    match shared(cx).update(cx, |db, _| db.turned_outside(now)) {
        Some(true) => unlock(cx),
        Some(false) => lock_now(cx),
        None => {}
    }
}

pub fn lock_if_idle(now: i64, cx: &mut App) {
    if shared(cx).read(cx).idle_lock_due(now) {
        lock_now(cx);
    }
}

pub fn at_phone(cx: &App) -> bool {
    shared(cx).read(cx).at_phone()
}

pub fn locked(cx: &App) -> bool {
    cx.try_global::<Shared>()
        .is_some_and(|shared| !shared.0.read(cx).unlocked)
}

pub fn lock_enabled(cx: &App) -> bool {
    lock::is_enabled(&shared(cx).read(cx).store).unwrap_or(false)
}

pub fn greeting(cx: &App) -> &'static str {
    malakt_words::tell(lock::greeting(shared(cx).read(cx).greeting))
}

pub fn lock_now(cx: &mut App) {
    let remote = shared(cx).update(cx, |db, cx| {
        if lock::is_enabled(&db.store).unwrap_or(false) {
            db.greeting = db.greeting.wrapping_add(u64::from(db.unlocked));
            db.unlocked = false;
            db.sync_open_mark(unix_now());
            db.forget_held();
            cx.notify();
        }
        db.remote
    });
    if remote && !crate::ipc::call(KEY, &Cmd::Lock, cx) {
        eprintln!(
            "{}",
            say!("ロックしたことを、ほかのウィンドウに送れませんでした")
        );
    }
}

pub fn sync_open_mark(cx: &mut App) {
    shared(cx).update(cx, |db, _| {
        let now = unix_now();
        db.last_input = now;
        db.sync_open_mark(now);
    });
}

pub fn close_open_mark(cx: &mut App) {
    if let Some(shared) = cx.try_global::<Shared>() {
        shared.0.clone().update(cx, |db, _| db.close_open_mark());
    }
}

const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

pub fn watch(cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut day = malakt_core::view::today();
        let mut unswept = true;
        loop {
            cx.background_executor().timer(WATCH_EVERY).await;
            let today = malakt_core::view::today();
            let new_day = std::mem::replace(&mut day, today.clone()) != today;
            if std::mem::take(&mut unswept) || new_day {
                cx.background_executor()
                    .spawn(async {
                        if let Some(root) = malakt_ai::safekeep::root() {
                            malakt_ai::safekeep::expire(&root, malakt_core::now_ms());
                        }
                    })
                    .detach();
            }
            cx.update(|cx| {
                follow_outside(unix_now(), cx);
                lock_if_idle(unix_now(), cx);
                let outside = shared(cx).update(cx, |db, cx| {
                    db.sync_open_mark(unix_now());
                    let alert_due = db.pulse.alert_due(unix_now());
                    let repeated = !db.remote && db.sweep_repeats(&malakt_core::view::now());
                    let expired = db.expire_notices(unix_now());
                    let outside = db.changed_outside();
                    let unsent = !db.remote && db.unsent();
                    if outside || new_day || alert_due || repeated || expired || unsent {
                        cx.notify();
                    }
                    outside
                });
                if outside {
                    after_outside(cx);
                }
                crate::pr_times::tick(cx);
                crate::profile_menu::tick(cx);
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{Db, OPEN_MARK_EVERY};
    use malakt_core::{lock, Store};

    #[gpui_kit::test]
    fn a_change_from_another_process_is_picked_up_within_two_seconds(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        cx.update(|cx| crate::init(Store::open(&path).unwrap(), cx));
        cx.update(super::watch);
        cx.run_until_parked();
        let notified = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = notified.clone();
        let _watch =
            cx.update(|cx| cx.observe(&super::shared(cx), move |_, _| count.set(count.get() + 1)));
        let mut outside = Store::open(&path).unwrap();
        crate::on_top::ask(&mut outside, crate::on_top::Kind::Pomodoro, true).unwrap();
        cx.update(|cx| assert!(!crate::on_top::saved(crate::on_top::Kind::Pomodoro, cx)));
        cx.executor().advance_clock(super::WATCH_EVERY);
        cx.run_until_parked();
        assert!(notified.get() > 0);
        cx.update(|cx| assert!(crate::on_top::saved(crate::on_top::Kind::Pomodoro, cx)));
    }

    #[gpui_kit::test]
    fn the_app_opens_and_locks_with_the_terminal(cx: &mut gpui_kit::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut terminal = Store::open(&path).unwrap();
        lock::enable(&mut terminal).unwrap();
        cx.update(|cx| crate::init(Store::open(&path).unwrap(), cx));
        cx.update(super::watch);
        cx.run_until_parked();
        let mut gate = lock::Gate::from_now(&terminal).unwrap();
        let wait = |cx: &mut gpui_kit::TestAppContext| {
            cx.executor().advance_clock(super::WATCH_EVERY);
            cx.run_until_parked();
            cx.update(|cx| super::locked(cx))
        };
        assert!(wait(cx));
        gate.keep_open(&mut terminal, super::unix_now()).unwrap();
        assert!(!wait(cx));
        gate.lock(&mut terminal).unwrap();
        assert!(wait(cx));
        cx.update(super::unlock);
        let turned = gate.turned(&terminal, false, super::unix_now()).unwrap();
        assert_eq!(turned, Some(true));
        cx.update(super::lock_now);
        let turned = gate.turned(&terminal, true, super::unix_now()).unwrap();
        assert_eq!(turned, Some(false));
    }

    #[gpui_kit::test]
    fn a_restart_stays_unlocked_until_the_time_to_lock_or_a_lock(
        a: &mut gpui_kit::TestAppContext,
        b: &mut gpui_kit::TestAppContext,
        c: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut store = Store::open(&path).unwrap();
        lock::enable(&mut store).unwrap();
        lock::set_auto_after(&mut store, Some(5)).unwrap();
        let start = |cx: &mut gpui_kit::TestAppContext| {
            cx.update(|cx| {
                crate::init(Store::open(&path).unwrap(), cx);
                super::locked(cx)
            })
        };
        assert!(start(a));
        a.update(super::unlock);
        let used = super::unix_now() - 60;
        a.update(|cx| super::shared(cx).update(cx, |db, _| db.last_input = used));
        a.update(super::close_open_mark);
        assert!(!start(b));
        b.update(|cx| assert_eq!(super::shared(cx).read(cx).last_input, used));
        b.update(super::lock_now);
        b.update(super::close_open_mark);
        assert!(start(c));
    }

    #[gpui_kit::test]
    fn a_restart_after_an_idle_lock_stays_locked(
        a: &mut gpui_kit::TestAppContext,
        b: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut store = Store::open(&path).unwrap();
        lock::enable(&mut store).unwrap();
        lock::set_auto_after(&mut store, Some(5)).unwrap();
        let start = |cx: &mut gpui_kit::TestAppContext| {
            cx.update(|cx| {
                crate::init(Store::open(&path).unwrap(), cx);
                super::locked(cx)
            })
        };
        assert!(start(a));
        a.update(super::unlock);
        let now = super::unix_now();
        a.update(|cx| super::lock_if_idle(now + 5 * 60, cx));
        assert!(a.update(|cx| super::locked(cx)));
        a.update(super::close_open_mark);
        assert!(start(b));
    }

    #[gpui_kit::test]
    fn the_watch_redraws_when_a_due_alert_comes_and_not_otherwise(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| crate::init(Store::open_in_memory().unwrap(), cx));
        cx.update(super::watch);
        cx.run_until_parked();
        let notified = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = notified.clone();
        let _watch =
            cx.update(|cx| cx.observe(&super::shared(cx), move |_, _| count.set(count.get() + 1)));
        cx.executor().advance_clock(super::WATCH_EVERY);
        cx.run_until_parked();
        assert_eq!(notified.get(), 0);
        cx.update(|cx| {
            super::shared(cx).update(cx, |db, _| db.pulse.next_alert = Some(super::unix_now()))
        });
        cx.executor().advance_clock(super::WATCH_EVERY);
        cx.run_until_parked();
        assert!(notified.get() > 0);
    }

    #[gpui_kit::test]
    fn a_change_waiting_for_the_phone_is_told_every_two_seconds_until_it_is_sent(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use malakt_core::held::{away_to, Holder, LENT};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t8mz4q.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let holder = Holder {
            key: "h3nd8w".into(),
            name: "b3xv7t".into(),
        };
        let away = away_to(&holder).to_string();
        store
            .set_setting(malakt_core::handover::AWAY, Some(&away))
            .unwrap();
        store.follow_holder().unwrap();
        cx.update(|cx| crate::init(store, cx));
        cx.update(|cx| {
            super::shared(cx).update(cx, |db, _| {
                db.store.set_setting(LENT, Some("1")).unwrap();
            })
        });
        cx.update(super::watch);
        cx.run_until_parked();
        let notified = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = notified.clone();
        let _watch =
            cx.update(|cx| cx.observe(&super::shared(cx), move |_, _| count.set(count.get() + 1)));
        let passes = |cx: &mut gpui_kit::TestAppContext| {
            notified.set(0);
            cx.executor().advance_clock(super::WATCH_EVERY);
            cx.run_until_parked();
            notified.get() > 0
        };
        assert!(!passes(cx));
        let outside = cx.update(|cx| {
            super::shared(cx).update(cx, |db, _| {
                db.store.set_setting("ai.provider", Some("k92cvb")).unwrap();
                db.outside
            })
        });
        assert!(passes(cx));
        assert!(passes(cx));
        cx.update(|cx| assert_eq!(super::shared(cx).read(cx).outside, outside));

        let sent = malakt_core::edits::next(&path, None).unwrap().unwrap();
        let left = malakt_core::edits::next(&path, Some(&sent.id)).unwrap();
        assert!(left.is_none());
        passes(cx);
        assert!(!passes(cx));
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
    fn due_alerts_follow_the_tasks_changed_after_the_first_sweep() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut store = Store::open(&path).unwrap();
        store.set_due_alert_timed(&[0, 1440]).unwrap();
        let mut db = Db::new(store, true);
        let due = |store: &mut Store, due: &str| {
            let draft = malakt_core::TaskDraft {
                title: "吾輩は猫である".into(),
                due: Some(due.into()),
                ..Default::default()
            };
            store.create_task(None, &draft).unwrap().id
        };
        let noon = at("2026-12-24 12:00");
        let told = |db: &mut Db, now: i64| -> Vec<String> {
            db.take_notices(now)
                .0
                .into_iter()
                .filter_map(|notice| notice.task_id)
                .collect()
        };
        assert!(told(&mut db, noon).is_empty());
        assert_eq!(db.pulse.next_alert, None);
        let evening = due(&mut db.store, "2026-12-24 18:00");
        assert_eq!(told(&mut db, noon), std::slice::from_ref(&evening));
        assert_eq!(db.pulse.next_alert, Some(at("2026-12-24 18:00")));
        let mut outside = Store::open(&path).unwrap();
        let afternoon = due(&mut outside, "2026-12-24 15:00");
        assert_eq!(told(&mut db, noon), std::slice::from_ref(&afternoon));
        assert_eq!(db.pulse.next_alert, Some(at("2026-12-24 15:00")));
        assert!(told(&mut db, noon).is_empty());
        assert_eq!(told(&mut db, at("2026-12-24 15:00")), [afternoon]);
        assert_eq!(db.pulse.next_alert, Some(at("2026-12-24 18:00")));
        db.store.set_due_alert_timed(&[0, 360, 1440]).unwrap();
        assert_eq!(told(&mut db, at("2026-12-24 15:00")), [evening]);
    }

    #[test]
    fn notices_go_away_a_week_later_looking_at_most_once_an_hour() {
        let week = malakt_core::notice::NoticeKeep::Week.secs();
        let mut store = Store::open_in_memory().unwrap();
        let now = super::unix_now();
        store
            .add_bot_check_in_notice("q7xk2mvp", "", "c4wn8rtd", "m2kx9pqa")
            .unwrap();
        let mut db = Db::new(store, true);
        assert!(!db.expire_notices(now + week - 10));
        assert_eq!(
            db.pulse.next_expiry,
            Some(now + week - 10 + malakt_core::pulse::EXPIRE_EVERY)
        );
        assert!(!db.expire_notices(now + week + 1));
        assert_eq!(db.store.notices(10).unwrap().len(), 1);
        let later = now + week + malakt_core::pulse::EXPIRE_EVERY;
        assert!(db.expire_notices(later));
        assert!(db.store.notices(10).unwrap().is_empty());
        assert_eq!(db.pulse.next_expiry, Some(later + week));

        db.remote = true;
        db.pulse.next_expiry = None;
        db.store
            .add_bot_check_in_notice("q7xk2mvp", "", "c4wn8rtd", "v5hd3ylz")
            .unwrap();
        assert!(!db.expire_notices(later + 2 * week));
        assert_eq!(db.store.notices(10).unwrap().len(), 1);
    }

    #[test]
    fn the_open_mark_follows_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let outside = Store::open(&path).unwrap();
        let allows = |now| lock::allows_outside(&outside, now).unwrap();

        let mut store = Store::open(&path).unwrap();
        lock::enable(&mut store).unwrap();
        lock::mark_open(&mut store, 1_000).unwrap();
        let mut db = Db::new(store, false);
        db.sync_open_mark(1_000);
        assert!(!allows(1_000));

        db.unlocked = true;
        db.sync_open_mark(1_000);
        assert!(allows(1_000));
        db.sync_open_mark(1_000 + OPEN_MARK_EVERY - 1);
        assert!(!allows(1_001 + lock::OPEN_FOR));
        db.sync_open_mark(1_000 + OPEN_MARK_EVERY);
        assert!(allows(1_001 + lock::OPEN_FOR));

        db.unlocked = false;
        db.sync_open_mark(1_100);
        assert!(!allows(1_100));

        db.unlocked = true;
        db.sync_open_mark(1_200);
        assert!(allows(1_200));
        db.close_open_mark();
        assert!(!allows(1_200));

        lock::disable(&mut db.store).unwrap();
        db.sync_open_mark(1_300);
        assert_eq!(db.marked, Some(false));
        assert!(allows(9_999));
    }

    #[test]
    fn idle_lock_waits_for_the_chosen_minutes() {
        let mut db = Db::new(Store::open_in_memory().unwrap(), true);
        db.last_input = 1_000;
        lock::set_auto_after(&mut db.store, Some(5)).unwrap();
        assert!(!db.idle_lock_due(1_000 + 3_600));
        lock::enable(&mut db.store).unwrap();
        assert!(!db.idle_lock_due(1_000 + 5 * 60 - 1));
        assert!(db.idle_lock_due(1_000 + 5 * 60));
        db.last_input = 1_200;
        assert!(!db.idle_lock_due(1_000 + 5 * 60));
        lock::set_auto_after(&mut db.store, None).unwrap();
        assert!(!db.idle_lock_due(1_000 + 86_400));
        lock::set_auto_after(&mut db.store, Some(1)).unwrap();
        db.unlocked = false;
        assert!(!db.idle_lock_due(1_000 + 86_400));
    }
}
