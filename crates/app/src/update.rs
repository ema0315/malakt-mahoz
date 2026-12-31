use malakt_caldav::{Reason, Trouble};
use malakt_core::notice::{Failure, Place};
use malakt_words::say;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;
use malakt_update::Running;
pub use malakt_update::{Error, Source, Staged};

use crate::build_label::Build;
use crate::{db, update_window};

#[derive(Debug, Clone, Default)]
pub struct Wanted {
    pub skipped: Option<String>,
    pub early: bool,
}

pub type Check = Arc<dyn Fn(Wanted) -> Result<Option<Staged>, Error> + Send + Sync>;
pub type Install = Arc<dyn Fn(&Staged) -> Result<(), String> + Send + Sync>;

pub struct Updater {
    pub available: bool,
    pub check: Check,
    pub install: Install,
}

impl Global for Updater {}

pub type Judge = Arc<dyn Fn(&mut App) -> Task<Option<crate::idle::Why>>>;

pub struct Quiet(pub Judge);

impl Global for Quiet {}

pub struct Progress {
    watching: Option<Task<()>>,
    ready: Option<Staged>,
    pub running: bool,
    remote: bool,
    restarting: bool,
    closing: bool,
    automatic: bool,
    again: bool,
    version: Option<SharedString>,
    tag: Option<SharedString>,
    pub asked: bool,
    pub failed: bool,
}

pub const KEY: &str = "update";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Enabled { on: bool },
    Early { on: bool },
    Smart { on: bool },
    Check,
    Install,
}

impl crate::ipc::Shared for Progress {
    type Cmd = Cmd;

    fn shown(
        &self,
        _only: Option<&std::collections::HashSet<String>>,
        cx: &App,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut fields = serde_json::Map::new();
        fields.insert("available".into(), cx.global::<Updater>().available.into());
        fields.insert(
            "ready".into(),
            serde_json::json!(self.ready.as_ref().map(|r| r.version.as_str())),
        );
        fields.insert(
            "tag".into(),
            serde_json::json!(self.ready.as_ref().and_then(malakt_update::tag_of)),
        );
        fields.insert("asked".into(), self.asked.into());
        fields.insert("failed".into(), self.failed.into());
        fields
    }

    fn take(&mut self, fields: serde_json::Map<String, serde_json::Value>, cx: &mut Context<Self>) {
        if let Some(available) = crate::ipc::field::<bool>(&fields, "available") {
            cx.global_mut::<Updater>().available = available;
        }
        if let Some(ready) = crate::ipc::field::<Option<String>>(&fields, "ready") {
            self.version = ready.map(Into::into);
        }
        if let Some(tag) = crate::ipc::field::<Option<String>>(&fields, "tag") {
            self.tag = tag.map(Into::into);
        }
        if let Some(asked) = crate::ipc::field::<bool>(&fields, "asked") {
            self.asked = asked;
        }
        if let Some(failed) = crate::ipc::field::<bool>(&fields, "failed") {
            self.failed = failed;
        }
        cx.notify();
    }

    fn run(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        cx.defer(move |cx| {
            crate::faults::recover(KEY, cx);
            let done = match cmd {
                Cmd::Enabled { on } => turned(on, cx),
                Cmd::Early { on } => turned_early(on, cx),
                Cmd::Smart { on } => {
                    turned_smart(on, cx);
                    Ok(())
                }
                Cmd::Check => {
                    ask(cx);
                    Ok(())
                }
                Cmd::Install => install_and_restart(cx),
            };
            if let Err(text) = done {
                shared(cx).update(cx, |progress, cx| progress.failed(text.into(), cx));
            }
        });
    }
}

impl Progress {
    fn failed(&mut self, text: SharedString, cx: &mut Context<Self>) {
        let trouble = [Trouble::new("", Reason::Failed, text.to_string())];
        let failures = Failure::grouped(say!("アップデート"), Place::Update, &trouble);
        crate::faults::raise_with(KEY, vec![text.to_string()], text.to_string(), failures, cx);
    }
}

fn is_remote(cx: &App) -> bool {
    shared(cx).read(cx).remote
}

fn ask_parent(cmd: Cmd, cx: &mut App) -> Result<(), String> {
    if crate::ipc::call(KEY, &cmd, cx) {
        Ok(())
    } else {
        Err(say!("アップデートの操作をアプリに頼めませんでした").into())
    }
}

struct Shared(Entity<Progress>);

impl Global for Shared {}

pub fn shared(cx: &App) -> Entity<Progress> {
    cx.global::<Shared>().0.clone()
}

const SETTING: &str = "update.auto";
const EARLY: &str = "update.early";
const SMART: &str = "update.smart";
pub const QUIET_EVERY: Duration = Duration::from_secs(5 * 60);
const FAILURE: &str = "update.failure";
const SKIPPED: &str = "update.skipped";
const SEEN: &str = "update.seen";
const INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const EARLY_INTERVAL: Duration = Duration::from_secs(60 * 60);
pub const SHOWN: Duration = Duration::from_millis(800);

pub fn init(cx: &mut App) {
    cx.set_global(Updater {
        available: false,
        check: Arc::new(|_| Ok(None)),
        install: Arc::new(|_| Err(say!("ここでは更新できません").into())),
    });
    cx.set_global(Quiet(Arc::new(crate::idle::why_busy)));
    let remote = crate::ipc::is_child(cx);
    let progress = cx.new(|_| Progress {
        watching: None,
        ready: None,
        running: false,
        remote,
        restarting: false,
        closing: false,
        automatic: false,
        again: false,
        version: None,
        tag: None,
        asked: false,
        failed: false,
    });
    cx.set_global(Shared(progress.clone()));
    if remote {
        crate::ipc::hold(KEY, &progress, cx);
        return;
    }
    crate::ipc::share(KEY, &progress, cx);
    cx.observe_global::<Updater>(|cx| crate::ipc::mark(KEY, cx))
        .detach();
    cx.spawn(async move |cx| {
        let mut waited = Duration::ZERO;
        loop {
            cx.background_executor().timer(EARLY_INTERVAL).await;
            waited += EARLY_INTERVAL;
            cx.update(|cx| {
                if waited >= if early(cx) { EARLY_INTERVAL } else { INTERVAL } {
                    waited = Duration::ZERO;
                    check_now(cx);
                }
            });
        }
    })
    .detach();
}

pub fn connect(source: Source, platform: &'static str, exe: PathBuf, dir: PathBuf, cx: &mut App) {
    let build = Build::current(cx);
    let version = build.version.to_string();
    let commit = build.commit.map(|commit| commit.to_string());
    cx.set_global(Updater {
        available: true,
        check: Arc::new(move |wanted| {
            let running = Running {
                version: version.clone(),
                commit: commit.clone(),
                early: wanted.early,
            };
            malakt_update::check(&source, running, platform, wanted.skipped.as_deref(), &dir)
        }),
        install: Arc::new(move |staged| malakt_update::install(staged, &exe)),
    });
    check_now(cx);
}

pub fn connect_system(cx: &mut App) {
    if cfg!(debug_assertions) {
        return;
    }
    let Some(platform) = malakt_update::platform() else {
        return;
    };
    let Ok(exe) = std::env::current_exe().and_then(|exe| exe.canonicalize()) else {
        return;
    };
    if !malakt_update::replaceable(&exe) {
        return;
    }
    malakt_update::clear_leftovers(&exe);
    let dir = crate::profiles::base_dir().join("update");
    connect(Source::github(), platform, exe, dir, cx);
}

fn setting(key: &str, cx: &App) -> Option<String> {
    db::shared(cx).read(cx).store.setting(key).ok().flatten()
}

fn set_setting(key: &str, value: Option<&str>, cx: &mut App) -> malakt_core::Result<()> {
    db::shared(cx).update(cx, |db, _| db.store.set_setting(key, value))
}

pub fn enabled(cx: &App) -> bool {
    setting(SETTING, cx).as_deref() != Some("off")
}

pub fn early(cx: &App) -> bool {
    setting(EARLY, cx).as_deref() == Some("on")
}

pub fn set_early(on: bool, cx: &mut App) -> Result<(), String> {
    set_setting(EARLY, on.then_some("on"), cx)
        .map_err(|e| say!("設定を保存できませんでした。{e}", e))?;
    if is_remote(cx) {
        return ask_parent(Cmd::Early { on }, cx);
    }
    turned_early(on, cx)
}

fn turned_early(on: bool, cx: &mut App) -> Result<(), String> {
    if on {
        check_now(cx);
        return Ok(());
    }
    let staged = shared(cx).update(cx, |progress, cx| {
        cx.notify();
        progress
            .ready
            .take_if(|staged| malakt_update::commit_of(&staged.version).is_some())
    });
    discard(staged)
}

pub fn smart(cx: &App) -> bool {
    setting(SMART, cx).as_deref() == Some("on")
}

pub fn set_smart(on: bool, cx: &mut App) -> Result<(), String> {
    set_setting(SMART, on.then_some("on"), cx)
        .map_err(|e| say!("設定を保存できませんでした。{e}", e))?;
    if is_remote(cx) {
        return ask_parent(Cmd::Smart { on }, cx);
    }
    turned_smart(on, cx);
    Ok(())
}

fn turned_smart(on: bool, cx: &mut App) {
    if on {
        watch_for_quiet(cx);
    } else {
        shared(cx).update(cx, |progress, _| progress.watching = None);
    }
}

fn wants_quiet_restart(cx: &App) -> bool {
    !is_remote(cx) && smart(cx) && enabled(cx) && pending(cx).is_some()
}

fn watch_for_quiet(cx: &mut App) {
    let progress = shared(cx);
    if progress.read(cx).watching.is_some() || !wants_quiet_restart(cx) {
        return;
    }
    let watching = cx.spawn(async move |cx| loop {
        cx.background_executor().timer(QUIET_EVERY).await;
        if !cx.update(|cx| wants_quiet_restart(cx)) {
            cx.update(|cx| shared(cx).update(cx, |progress, _| progress.watching = None));
            break;
        }
        let busy = cx.update(judge).await;
        if busy.is_none() {
            cx.update(|cx| restart(true, cx));
        }
    });
    progress.update(cx, |progress, _| progress.watching = Some(watching));
}

fn judge(cx: &mut App) -> Task<Option<crate::idle::Why>> {
    let judge = cx.global::<Quiet>().0.clone();
    judge(cx)
}

fn discard(staged: Option<Staged>) -> Result<(), String> {
    match staged {
        Some(staged) => malakt_update::discard(&staged).map_err(|e| {
            say!(
                "取ってきた {version} を消せませんでした（{dir}）: {e}",
                version = malakt_update::title(&staged.version),
                dir = staged.dir.display(),
                e
            )
        }),
        None => Ok(()),
    }
}

pub fn menu_label(cx: &App) -> Option<&'static str> {
    if !cx.global::<Updater>().available {
        return None;
    }
    Some(if enabled(cx) {
        say!("自動アップデートを無効にする")
    } else {
        say!("自動アップデートを有効にする")
    })
}

pub fn ready_version(cx: &App) -> Option<SharedString> {
    let progress = shared(cx).read(cx);
    match &progress.ready {
        Some(ready) => Some(ready.version.clone().into()),
        None => progress.version.clone(),
    }
}

pub fn ready_tag(cx: &App) -> Option<SharedString> {
    let progress = shared(cx).read(cx);
    match &progress.ready {
        Some(ready) => malakt_update::tag_of(ready).map(Into::into),
        None => progress.tag.clone(),
    }
}

pub fn set_enabled(on: bool, cx: &mut App) -> Result<(), String> {
    set_setting(SETTING, (!on).then_some("off"), cx)
        .map_err(|e| say!("設定を保存できませんでした。{e}", e))?;
    if is_remote(cx) {
        return ask_parent(Cmd::Enabled { on }, cx);
    }
    turned(on, cx)
}

fn turned(on: bool, cx: &mut App) -> Result<(), String> {
    if on {
        check_now(cx);
        return Ok(());
    }
    let staged = shared(cx).update(cx, |progress, cx| {
        cx.notify();
        progress.ready.take()
    });
    discard(staged)
}

pub fn check_now(cx: &mut App) {
    if enabled(cx) {
        look(false, cx);
    }
}

pub fn ask(cx: &mut App) {
    crate::faults::recover(KEY, cx);
    if is_remote(cx) {
        if let Err(text) = ask_parent(Cmd::Check, cx) {
            shared(cx).update(cx, |progress, cx| progress.failed(text.into(), cx));
        }
        return;
    }
    look(true, cx);
}

fn look(asked: bool, cx: &mut App) {
    let updater = cx.global::<Updater>();
    if !updater.available || is_remote(cx) {
        return;
    }
    let check = updater.check.clone();
    let wanted = Wanted {
        skipped: setting(SKIPPED, cx).filter(|_| !asked),
        early: early(cx),
    };
    let progress = shared(cx);
    let start = progress.update(cx, |progress, cx| {
        if progress.restarting || progress.closing {
            return false;
        }
        if asked {
            progress.asked = true;
            progress.failed = false;
            progress.again |= progress.running && progress.automatic;
            cx.notify();
        }
        let start = !std::mem::replace(&mut progress.running, true);
        if start {
            progress.automatic = !asked;
        }
        start
    });
    if !start {
        return;
    }
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move { check(wanted) })
            .await;
        cx.update(|cx| {
            let enabled = enabled(cx);
            let early = early(cx);
            let again = progress.update(cx, |progress, cx| {
                progress.running = false;
                if std::mem::take(&mut progress.again) && matches!(result, Ok(None)) {
                    return true;
                }
                let asked = std::mem::take(&mut progress.asked);
                let changed = asked || !matches!(result, Ok(None) | Err(Error::Offline(_)));
                match result {
                    Ok(Some(staged))
                        if (enabled || asked)
                            && (early || malakt_update::commit_of(&staged.version).is_none()) =>
                    {
                        progress.ready = Some(staged)
                    }
                    Ok(Some(staged)) => {
                        progress.ready.take_if(|ready| ready.dir == staged.dir);
                        if let Err(error) = malakt_update::discard(&staged) {
                            progress.failed(
                                say!(
                                    "取ってきた {version} を消せませんでした（{dir}）: {error}",
                                    version = malakt_update::title(&staged.version),
                                    dir = staged.dir.display(),
                                    error
                                )
                                .into(),
                                cx,
                            );
                        }
                    }
                    Ok(None) => {}
                    Err(Error::Offline(text)) if asked => {
                        progress.failed = true;
                        progress.failed(text.into(), cx);
                    }
                    Err(Error::Offline(_)) => {}
                    Err(Error::Failed(text)) => {
                        progress.failed = asked;
                        progress.failed(text.into(), cx);
                    }
                }
                if changed {
                    cx.notify();
                }
                false
            });
            if again {
                look(true, cx);
            }
            watch_for_quiet(cx);
        });
    })
    .detach();
}

fn fetch_newest(cx: &mut App) -> Task<Result<Option<Staged>, Error>> {
    let check = cx.global::<Updater>().check.clone();
    let wanted = Wanted {
        skipped: setting(SKIPPED, cx),
        early: early(cx),
    };
    cx.background_executor().spawn(async move { check(wanted) })
}

fn install(cx: &mut App) -> Option<Result<(), String>> {
    if is_remote(cx) {
        return None;
    }
    let staged = shared(cx).update(cx, |progress, cx| {
        cx.notify();
        progress.ready.take()
    })?;
    let install = cx.global::<Updater>().install.clone();
    let released = crate::mcp::release_for_install();
    let result = install(&staged);
    if result.is_err() {
        if released {
            if let Err(error) = crate::mcp::resume() {
                eprintln!(
                    "{}",
                    say!("アプリが動いている印を付け直せませんでした: {error}", error)
                );
            }
        }
        let _ = malakt_update::discard(&staged);
        if let Err(error) = set_setting(SKIPPED, Some(&staged.version), cx) {
            eprintln!(
                "{}",
                say!("見送るバージョンを保存できませんでした: {error}", error)
            );
        }
    }
    Some(result)
}

pub fn install_on_quit(cx: &mut App) {
    if !enabled(cx) {
        return;
    }
    if let Some(Err(text)) = install(cx) {
        if let Err(error) = set_setting(FAILURE, Some(&text), cx) {
            eprintln!(
                "{}",
                say!("{text}（保存できませんでした: {error}）", text, error)
            );
        }
    }
}

fn pending(cx: &App) -> Option<String> {
    let ready = shared(cx).read(cx).ready.as_ref();
    ready.map(|staged| staged.version.clone())
}

fn after_shown(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SHOWN).await;
        cx.update(then);
    })
    .detach();
}

pub fn quit_after_install(cx: &mut App) {
    let progress = shared(cx);
    if progress.read(cx).closing {
        return;
    }
    let Some(version) = pending(cx).filter(|_| !is_remote(cx) && enabled(cx)) else {
        cx.quit();
        return;
    };
    progress.update(cx, |progress, _| progress.closing = true);
    for window in cx.windows() {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
    update_window::open(&version, cx);
    after_shown(cx, |cx| {
        install_on_quit(cx);
        cx.quit();
    });
}

pub fn install_and_restart(cx: &mut App) -> Result<(), String> {
    if is_remote(cx) {
        return ask_parent(Cmd::Install, cx);
    }
    crate::faults::recover(KEY, cx);
    restart(false, cx);
    Ok(())
}

fn restart(quietly: bool, cx: &mut App) {
    let progress = shared(cx);
    if progress.read(cx).restarting {
        return;
    }
    let Some(version) = pending(cx) else {
        return;
    };
    progress.update(cx, |progress, _| progress.restarting = true);
    let mut window = update_window::open(&version, cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SHOWN).await;
        while cx.update(|cx| progress.read(cx).running) {
            cx.background_executor().timer(SHOWN).await;
        }
        let mut dropped = false;
        if let Ok(Some(newest)) = cx.update(fetch_newest).await {
            cx.update(|cx| {
                if !early(cx) && malakt_update::commit_of(&newest.version).is_some() {
                    dropped = true;
                    progress.update(cx, |progress, cx| {
                        progress.ready.take_if(|ready| ready.dir == newest.dir);
                        cx.notify();
                    });
                    if let Err(text) = discard(Some(newest)) {
                        progress.update(cx, |progress, cx| progress.failed(text.into(), cx));
                    }
                    return;
                }
                let next = newest.version.clone();
                progress.update(cx, |progress, cx| {
                    progress.ready = Some(newest);
                    cx.notify();
                });
                if next != version {
                    update_window::close(window, cx);
                    window = update_window::open(&next, cx);
                }
            });
        }
        let mut kept = Vec::new();
        let mut busy = false;
        if quietly {
            busy = cx.update(judge).await.is_some();
            if !busy {
                kept = cx.update(crate::term::keep::gather).await;
                busy = cx.update(judge).await.is_some();
            }
        }
        cx.update(|cx| {
            progress.update(cx, |progress, _| progress.restarting = false);
            if crate::session::is_quitting(cx) {
                return;
            }
            if busy || (quietly && !wants_quiet_restart(cx)) {
                update_window::close(window, cx);
                return;
            }
            if let Err(error) = crate::term::keep::save(&kept, cx) {
                update_window::close(window, cx);
                let text = say!("開いていたターミナルを保存できませんでした: {error}", error);
                progress.update(cx, |progress, cx| progress.failed(text.into(), cx));
                return;
            }
            match install(cx) {
                Some(Ok(())) => {
                    crate::session::quitting(cx);
                    cx.restart();
                }
                failed => {
                    crate::term::keep::forget(cx);
                    update_window::close(window, cx);
                    if let Some(Err(text)) = failed {
                        progress.update(cx, |progress, cx| progress.failed(text.into(), cx));
                    }
                    if dropped {
                        check_now(cx);
                    }
                }
            }
        });
    })
    .detach();
}

pub fn seen(cx: &mut App) -> malakt_core::Result<()> {
    let current = Build::current(cx).saved();
    set_setting(SEEN, Some(&current), cx)
}

pub fn arrived(existed: bool, cx: &mut App) -> Option<Option<Build>> {
    let current = Build::current(cx);
    let from = setting(SEEN, cx).map(|saved| Build::from_saved(&saved));
    let updated = existed
        && from.as_ref().is_none_or(|from| {
            *from != current && !malakt_update::newer(&from.version, &current.version)
        });
    if updated {
        return Some(from);
    }
    if let Err(error) = seen(cx) {
        eprintln!("{}", say!("設定を保存できませんでした。{e}", e = error));
    }
    None
}

pub fn take_failure(cx: &mut App) -> Option<SharedString> {
    let text = setting(FAILURE, cx)?;
    if let Err(error) = set_setting(FAILURE, None, cx) {
        eprintln!(
            "{}",
            say!("更新の失敗の控えを消せませんでした: {error}", error)
        );
    }
    Some(text.into())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use gpui_kit::TestAppContext;
    use malakt_core::Store;

    use super::{arrived, install_and_restart, menu_label, ready_version, Staged, Updater};
    use crate::build_label::Build;
    use crate::idle::Why;

    fn start(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(Store::open_in_memory().unwrap(), cx));
    }

    #[gpui_kit::test]
    fn before_connecting_there_is_nothing_to_update(cx: &mut TestAppContext) {
        start(cx);
        cx.update(|cx| {
            let updater = cx.global::<Updater>();
            assert!(!updater.available);
            assert!(matches!((updater.check)(Default::default()), Ok(None)));
            let root = std::path::PathBuf::from("y4cn7tqe");
            let staged = Staged {
                version: "0.2.0".into(),
                payload: root.join("payload"),
                dir: root,
            };
            assert_eq!(
                (updater.install)(&staged),
                Err("ここでは更新できません".to_owned())
            );
            assert_eq!(menu_label(cx), None);
        });
    }

    #[gpui_kit::test]
    fn an_update_is_announced_only_to_data_an_older_build_has_used(cx: &mut TestAppContext) {
        start(cx);
        let build = |version: &'static str, commit: Option<&'static str>| Build {
            version: version.into(),
            commit: commit.map(Into::into),
            early: None,
        };
        cx.update(|cx| {
            cx.set_global(build("1.0.20261207", None));
            assert_eq!(arrived(false, cx), None);
            assert_eq!(arrived(true, cx), None);

            cx.set_global(build("1.0.20261208", None));
            let from = Some(Some(build("1.0.20261207", None)));
            assert_eq!(arrived(true, cx), from);
            assert_eq!(arrived(true, cx), from);
            super::seen(cx).unwrap();
            assert_eq!(arrived(true, cx), None);

            cx.set_global(build("1.0.20261208", Some("q7k2m9dx")));
            assert_eq!(arrived(true, cx), Some(Some(build("1.0.20261208", None))));
            super::seen(cx).unwrap();

            cx.set_global(build("1.0.20261207", None));
            assert_eq!(arrived(true, cx), None);
        });
    }

    #[gpui_kit::test]
    fn the_seen_version_survives_reopening_the_app(
        first: &mut TestAppContext,
        second: &mut TestAppContext,
        third: &mut TestAppContext,
    ) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("m3qv8kzt.sqlite3");
        let open = |cx: &mut TestAppContext, version: &'static str| {
            cx.update(|cx| {
                crate::init(Store::open(&path).unwrap(), cx);
                cx.set_global(Build {
                    version: version.into(),
                    commit: None,
                    early: None,
                });
            });
        };
        open(first, "1.0.20261207");
        first.update(|cx| assert_eq!(arrived(true, cx), Some(None)));
        first.update(|cx| super::seen(cx).unwrap());

        open(second, "1.0.20261208");
        second.update(|cx| {
            let from = Build {
                version: "1.0.20261207".into(),
                commit: None,
                early: None,
            };
            assert_eq!(arrived(true, cx), Some(Some(from)));
            super::seen(cx).unwrap();
        });

        open(third, "1.0.20261208");
        third.update(|cx| assert_eq!(arrived(true, cx), None));
    }

    #[gpui_kit::test]
    fn data_from_before_the_version_was_recorded_is_announced_without_one(cx: &mut TestAppContext) {
        start(cx);
        cx.update(|cx| assert_eq!(arrived(true, cx), Some(None)));
    }

    #[gpui_kit::test]
    fn turning_it_off_drops_the_version_already_fetched(cx: &mut TestAppContext) {
        start(cx);
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("w5kc9nqe");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("payload"), b"x7pq").unwrap();
        let staged = Staged {
            version: "0.2.0".into(),
            payload: dir.join("payload"),
            dir: dir.clone(),
        };
        cx.update(|cx| {
            cx.set_global(Updater {
                available: true,
                check: Arc::new(move |_| Ok(Some(staged.clone()))),
                install: Arc::new(|_| Ok(())),
            });
            super::check_now(cx);
        });
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(ready_version(cx).as_deref(), Some("0.2.0")));
        cx.update(|cx| super::set_enabled(false, cx)).unwrap();
        cx.update(|cx| {
            assert_eq!(ready_version(cx), None);
            assert_eq!(menu_label(cx), Some("自動アップデートを有効にする"));
        });
        assert!(!dir.exists());
    }

    #[gpui_kit::test]
    fn turning_early_updates_off_drops_only_an_early_build(cx: &mut TestAppContext) {
        start(cx);
        let commit = "0123456789abcdef0123456789abcdef01234567";
        for (version, kept) in [(commit, None), ("0.2.0", Some("0.2.0"))] {
            let root = tempfile::tempdir().unwrap();
            let staged = Staged {
                version: version.into(),
                payload: root.path().join("payload"),
                dir: root.path().to_owned(),
            };
            cx.update(|cx| {
                cx.set_global(Updater {
                    available: true,
                    check: Arc::new(move |_| Ok(Some(staged.clone()))),
                    install: Arc::new(|_| Ok(())),
                });
                super::set_enabled(true, cx).unwrap();
                super::set_early(true, cx).unwrap();
            });
            cx.run_until_parked();
            cx.update(|cx| assert_eq!(ready_version(cx).as_deref(), Some(version)));
            cx.update(|cx| super::set_early(false, cx)).unwrap();
            cx.update(|cx| assert_eq!(ready_version(cx).as_deref(), kept));
            cx.update(|cx| super::set_enabled(false, cx)).unwrap();
        }
    }

    #[gpui_kit::test]
    fn releases_are_looked_at_every_six_hours_and_early_builds_every_hour(cx: &mut TestAppContext) {
        start(cx);
        let checked = Arc::new(Mutex::new(0));
        let log = checked.clone();
        cx.update(|cx| {
            cx.set_global(Updater {
                available: true,
                check: Arc::new(move |_| {
                    *log.lock().unwrap() += 1;
                    Ok(None)
                }),
                install: Arc::new(|_| Ok(())),
            });
        });
        let pass = |cx: &mut TestAppContext, hours: u32| {
            for _ in 0..hours {
                cx.executor().advance_clock(super::EARLY_INTERVAL);
                cx.run_until_parked();
            }
            std::mem::take(&mut *checked.lock().unwrap())
        };
        cx.run_until_parked();
        assert_eq!(pass(cx, 5), 0);
        assert_eq!(pass(cx, 1), 1);
        cx.update(|cx| super::set_early(true, cx)).unwrap();
        cx.run_until_parked();
        assert_eq!(pass(cx, 0), 1);
        assert_eq!(pass(cx, 1), 1);
        cx.update(|cx| super::set_early(false, cx)).unwrap();
        assert_eq!(pass(cx, 5), 0);
        assert_eq!(pass(cx, 1), 1);
    }

    #[gpui_kit::test]
    fn a_version_found_by_hand_is_installed_only_by_the_button_while_automatic_updates_are_off(
        cx: &mut TestAppContext,
    ) {
        start(cx);
        let root = tempfile::tempdir().unwrap();
        let staged = Staged {
            version: "0.2.0".into(),
            payload: root.path().join("payload"),
            dir: root.path().to_owned(),
        };
        let installed = Arc::new(Mutex::new(0));
        let log = installed.clone();
        cx.update(|cx| {
            cx.set_global(Updater {
                available: true,
                check: Arc::new(move |_| Ok(Some(staged.clone()))),
                install: Arc::new(move |_| {
                    *log.lock().unwrap() += 1;
                    Ok(())
                }),
            });
            super::set_enabled(false, cx).unwrap();
            super::ask(cx);
            assert!(super::shared(cx).read(cx).asked);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(ready_version(cx).as_deref(), Some("0.2.0"));
            assert!(!super::shared(cx).read(cx).asked);
            super::install_on_quit(cx);
        });
        assert_eq!(*installed.lock().unwrap(), 0);
        let _restart = cx.expect_restart();
        cx.update(install_and_restart).unwrap();
        cx.executor().advance_clock(super::SHOWN);
        cx.run_until_parked();
        assert_eq!(*installed.lock().unwrap(), 1);
    }

    #[gpui_kit::test]
    fn only_a_check_asked_for_by_hand_reports_that_the_releases_were_out_of_reach(
        cx: &mut TestAppContext,
    ) {
        start(cx);
        cx.update(|cx| {
            cx.set_global(Updater {
                available: true,
                check: Arc::new(|_| Err(super::Error::Offline("t7qmz2kd".into()))),
                install: Arc::new(|_| Ok(())),
            });
            super::check_now(cx);
        });
        cx.run_until_parked();
        cx.update(|cx| assert!(!super::shared(cx).read(cx).failed));
        cx.update(super::ask);
        cx.run_until_parked();
        cx.update(|cx| assert!(super::shared(cx).read(cx).failed));
    }

    #[gpui_kit::test]
    fn install_and_restart_installs_the_ready_version_and_restarts(cx: &mut TestAppContext) {
        start(cx);
        let root = tempfile::tempdir().unwrap();
        let staged = Staged {
            version: "0.2.0".into(),
            payload: root.path().join("payload"),
            dir: root.path().to_owned(),
        };
        let installed = Arc::new(Mutex::new(Vec::new()));
        let log = installed.clone();
        cx.update(|cx| {
            cx.set_global(Updater {
                available: true,
                check: Arc::new(move |_| Ok(Some(staged.clone()))),
                install: Arc::new(move |staged| {
                    log.lock().unwrap().push(staged.version.clone());
                    Ok(())
                }),
            });
            super::check_now(cx);
        });
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(ready_version(cx).as_deref(), Some("0.2.0")));
        let mut restart = cx.expect_restart();
        cx.update(install_and_restart).unwrap();
        cx.update(install_and_restart).unwrap();
        assert!(installed.lock().unwrap().is_empty());
        cx.executor().advance_clock(super::SHOWN);
        cx.run_until_parked();
        assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
        assert!(restart.try_recv().unwrap().is_some());
        cx.update(|cx| {
            assert_eq!(ready_version(cx), None);
            assert!(crate::session::is_quitting(cx));
        });
    }

    #[gpui_kit::test]
    fn an_early_build_fetched_after_early_updates_are_turned_off_is_not_installed(
        cx: &mut TestAppContext,
    ) {
        start(cx);
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("h6tq2mzd");
        let staged = |version: &str| Staged {
            version: version.into(),
            payload: dir.join("payload"),
            dir: dir.clone(),
        };
        let answers = Mutex::new(vec![
            staged("0.2.0"),
            staged("0123456789abcdef0123456789abcdef01234567"),
            staged("0.2.0"),
        ]);
        let installed = Arc::new(Mutex::new(0));
        let log = installed.clone();
        cx.update(|cx| {
            super::set_early(true, cx).unwrap();
            cx.set_global(Updater {
                available: true,
                check: Arc::new(move |_| Ok(answers.lock().unwrap().pop())),
                install: Arc::new(move |_| {
                    *log.lock().unwrap() += 1;
                    Ok(())
                }),
            });
            super::check_now(cx);
        });
        cx.run_until_parked();
        cx.update(install_and_restart).unwrap();
        cx.update(|cx| super::set_early(false, cx)).unwrap();
        cx.executor().advance_clock(super::SHOWN);
        cx.run_until_parked();
        assert_eq!(*installed.lock().unwrap(), 0);
        cx.update(|cx| assert_eq!(ready_version(cx).as_deref(), Some("0.2.0")));
    }

    fn ready(cx: &mut TestAppContext, installed: Arc<Mutex<u32>>, dir: &std::path::Path) {
        let staged = Staged {
            version: "0.2.0".into(),
            payload: dir.join("payload"),
            dir: dir.to_owned(),
        };
        cx.update(|cx| {
            cx.set_global(Updater {
                available: true,
                check: Arc::new(move |_| Ok(Some(staged.clone()))),
                install: Arc::new(move |_| {
                    *installed.lock().unwrap() += 1;
                    Ok(())
                }),
            });
            super::check_now(cx);
        });
        cx.run_until_parked();
    }

    fn judged(cx: &mut TestAppContext, answers: Vec<Option<Why>>) {
        let answers = Mutex::new(answers.into_iter());
        cx.update(|cx| {
            cx.set_global(super::Quiet(Arc::new(move |_| {
                let why = answers.lock().unwrap().next();
                gpui_kit::Task::ready(why.unwrap_or(Some(Why::Unsure)))
            })));
        });
    }

    fn later(cx: &mut TestAppContext, time: std::time::Duration) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn smart_update_is_off_until_it_is_chosen(cx: &mut TestAppContext) {
        start(cx);
        let root = tempfile::tempdir().unwrap();
        let installed = Arc::new(Mutex::new(0));
        judged(cx, vec![None, None]);
        ready(cx, installed.clone(), root.path());
        later(cx, super::QUIET_EVERY);
        later(cx, super::SHOWN);
        assert_eq!(*installed.lock().unwrap(), 0);
        cx.update(|cx| assert!(!super::smart(cx)));
    }

    #[gpui_kit::test]
    fn smart_update_waits_for_two_quiet_looks_before_it_restarts(cx: &mut TestAppContext) {
        start(cx);
        let root = tempfile::tempdir().unwrap();
        let installed = Arc::new(Mutex::new(0));
        judged(
            cx,
            vec![Some(Why::Terminal), None, Some(Why::Bot), None, None, None],
        );
        ready(cx, installed.clone(), root.path());
        cx.update(|cx| super::set_smart(true, cx)).unwrap();
        for _ in 0..2 {
            later(cx, super::QUIET_EVERY);
            later(cx, super::SHOWN);
            assert_eq!(*installed.lock().unwrap(), 0);
        }
        let mut restart = cx.expect_restart();
        later(cx, super::QUIET_EVERY);
        later(cx, super::SHOWN);
        assert_eq!(*installed.lock().unwrap(), 1);
        assert!(restart.try_recv().unwrap().is_some());
    }

    #[gpui_kit::test]
    fn work_begun_while_the_terminals_are_gathered_stops_the_restart(cx: &mut TestAppContext) {
        start(cx);
        let root = tempfile::tempdir().unwrap();
        let installed = Arc::new(Mutex::new(0));
        judged(cx, vec![None, None, Some(Why::Draft)]);
        ready(cx, installed.clone(), root.path());
        cx.update(|cx| super::set_smart(true, cx)).unwrap();
        later(cx, super::QUIET_EVERY);
        later(cx, super::SHOWN);
        assert_eq!(*installed.lock().unwrap(), 0);
    }

    #[gpui_kit::test]
    fn a_check_by_hand_during_an_automatic_one_looks_again(cx: &mut TestAppContext) {
        start(cx);
        let checked = Arc::new(Mutex::new(0));
        let log = checked.clone();
        cx.update(|cx| {
            cx.set_global(Updater {
                available: true,
                check: Arc::new(move |_| {
                    *log.lock().unwrap() += 1;
                    Ok(None)
                }),
                install: Arc::new(|_| Ok(())),
            });
            super::check_now(cx);
            super::ask(cx);
        });
        cx.run_until_parked();
        assert_eq!(*checked.lock().unwrap(), 2);
        cx.update(|cx| assert!(!super::shared(cx).read(cx).asked));
    }

    #[gpui_kit::test]
    fn turning_smart_update_off_stops_the_waiting(cx: &mut TestAppContext) {
        start(cx);
        let root = tempfile::tempdir().unwrap();
        let installed = Arc::new(Mutex::new(0));
        judged(cx, vec![None, None]);
        ready(cx, installed.clone(), root.path());
        cx.update(|cx| super::set_smart(true, cx)).unwrap();
        cx.update(|cx| super::set_smart(false, cx)).unwrap();
        later(cx, super::QUIET_EVERY);
        later(cx, super::SHOWN);
        assert_eq!(*installed.lock().unwrap(), 0);
    }
}
