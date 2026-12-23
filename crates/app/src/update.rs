use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;
pub use malakt_update::{Error, Source, Staged};

use crate::db;

pub type Check = Arc<dyn Fn(Option<String>) -> Result<Option<Staged>, Error> + Send + Sync>;
pub type Install = Arc<dyn Fn(&Staged) -> Result<(), String> + Send + Sync>;

pub struct Updater {
    pub available: bool,
    pub check: Check,
    pub install: Install,
}

impl Global for Updater {}

pub struct Progress {
    ready: Option<Staged>,
    running: bool,
    remote: bool,
    version: Option<SharedString>,
}

pub const KEY: &str = "update";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Enabled { on: bool },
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
        fields
    }

    fn take(&mut self, fields: serde_json::Map<String, serde_json::Value>, cx: &mut Context<Self>) {
        if let Some(available) = crate::ipc::field::<bool>(&fields, "available") {
            cx.global_mut::<Updater>().available = available;
        }
        if let Some(ready) = crate::ipc::field::<Option<String>>(&fields, "ready") {
            self.version = ready.map(Into::into);
        }
        cx.notify();
    }

    fn run(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        cx.defer(move |cx| {
            let done = match cmd {
                Cmd::Enabled { on } => turned(on, cx),
                Cmd::Install => install_and_restart(cx),
            };
            if let Err(text) = done {
                shared(cx).update(cx, |progress, cx| progress.failed(text.into(), cx));
            }
        });
    }

    fn take_event(&mut self, event: serde_json::Value, cx: &mut Context<Self>) {
        if let Some(text) = event.get("failed").and_then(serde_json::Value::as_str) {
            cx.emit(Failed(text.to_owned().into()));
        }
    }
}

impl Progress {
    fn failed(&mut self, text: SharedString, cx: &mut Context<Self>) {
        if !self.remote {
            crate::ipc::send_event(KEY, serde_json::json!({ "failed": text.as_ref() }), cx);
        }
        cx.emit(Failed(text));
    }
}

fn is_remote(cx: &App) -> bool {
    shared(cx).read(cx).remote
}

fn ask_parent(cmd: Cmd, cx: &mut App) -> Result<(), String> {
    if crate::ipc::call(KEY, &cmd, cx) {
        Ok(())
    } else {
        Err("アップデートの操作をアプリに頼めませんでした".into())
    }
}

pub struct Failed(pub SharedString);

impl EventEmitter<Failed> for Progress {}

struct Shared(Entity<Progress>);

impl Global for Shared {}

pub fn shared(cx: &App) -> Entity<Progress> {
    cx.global::<Shared>().0.clone()
}

const SETTING: &str = "update.auto";
const FAILURE: &str = "update.failure";
const SKIPPED: &str = "update.skipped";
const INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

pub fn init(cx: &mut App) {
    cx.set_global(Updater {
        available: false,
        check: Arc::new(|_| Ok(None)),
        install: Arc::new(|_| Err("ここでは更新できません".into())),
    });
    let remote = crate::ipc::is_child(cx);
    let progress = cx.new(|_| Progress {
        ready: None,
        running: false,
        remote,
        version: None,
    });
    cx.set_global(Shared(progress.clone()));
    if remote {
        crate::ipc::hold(KEY, &progress, cx);
        return;
    }
    crate::ipc::share(KEY, &progress, cx);
    cx.observe_global::<Updater>(|cx| crate::ipc::mark(KEY, cx))
        .detach();
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(INTERVAL).await;
        cx.update(check_now);
    })
    .detach();
}

pub fn connect(source: Source, platform: &'static str, exe: PathBuf, dir: PathBuf, cx: &mut App) {
    let current = env!("CARGO_PKG_VERSION");
    cx.set_global(Updater {
        available: true,
        check: Arc::new(move |skipped| {
            malakt_update::check(&source, current, platform, skipped.as_deref(), &dir)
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

pub fn menu_label(cx: &App) -> Option<&'static str> {
    if !cx.global::<Updater>().available {
        return None;
    }
    Some(if enabled(cx) {
        "自動アップデートを無効にする"
    } else {
        "自動アップデートを有効にする"
    })
}

pub fn ready_version(cx: &App) -> Option<SharedString> {
    let progress = shared(cx).read(cx);
    match &progress.ready {
        Some(ready) => Some(ready.version.clone().into()),
        None => progress.version.clone(),
    }
}

pub fn set_enabled(on: bool, cx: &mut App) -> Result<(), String> {
    set_setting(SETTING, (!on).then_some("off"), cx)
        .map_err(|e| format!("設定を保存できませんでした。{e}"))?;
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
    match staged {
        Some(staged) => malakt_update::discard(&staged).map_err(|e| {
            format!(
                "取ってきた v{} を消せませんでした（{}）: {e}",
                staged.version,
                staged.dir.display()
            )
        }),
        None => Ok(()),
    }
}

pub fn check_now(cx: &mut App) {
    let updater = cx.global::<Updater>();
    if !updater.available || is_remote(cx) || !enabled(cx) {
        return;
    }
    let check = updater.check.clone();
    let skipped = setting(SKIPPED, cx);
    let progress = shared(cx);
    let start = progress.update(cx, |progress, _| {
        let start = !progress.running && progress.ready.is_none();
        progress.running |= start;
        start
    });
    if !start {
        return;
    }
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move { check(skipped) })
            .await;
        cx.update(|cx| {
            let keep = enabled(cx);
            progress.update(cx, |progress, cx| {
                progress.running = false;
                match result {
                    Ok(Some(staged)) if keep => progress.ready = Some(staged),
                    Ok(Some(staged)) => {
                        if let Err(error) = malakt_update::discard(&staged) {
                            progress.failed(
                                format!(
                                    "取ってきた v{} を消せませんでした（{}）: {error}",
                                    staged.version,
                                    staged.dir.display()
                                )
                                .into(),
                                cx,
                            );
                        }
                    }
                    Ok(None) | Err(Error::Offline(_)) => {}
                    Err(Error::Failed(text)) => progress.failed(text.into(), cx),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

fn install(cx: &mut App) -> Option<Result<(), String>> {
    if is_remote(cx) || !enabled(cx) {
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
                eprintln!("アプリが動いている印を付け直せませんでした: {error}");
            }
        }
        let _ = malakt_update::discard(&staged);
        if let Err(error) = set_setting(SKIPPED, Some(&staged.version), cx) {
            eprintln!("見送る版を保存できませんでした: {error}");
        }
    }
    Some(result)
}

pub fn install_on_quit(cx: &mut App) {
    if let Some(Err(text)) = install(cx) {
        if let Err(error) = set_setting(FAILURE, Some(&text), cx) {
            eprintln!("{text}（保存できませんでした: {error}）");
        }
    }
}

pub fn install_and_restart(cx: &mut App) -> Result<(), String> {
    if is_remote(cx) {
        return ask_parent(Cmd::Install, cx);
    }
    match install(cx) {
        Some(Err(text)) => Err(text),
        Some(Ok(())) => {
            cx.defer(|cx| {
                crate::session::quitting(cx);
                cx.restart();
            });
            Ok(())
        }
        None => Ok(()),
    }
}

pub fn take_failure(cx: &mut App) -> Option<SharedString> {
    let text = setting(FAILURE, cx)?;
    if let Err(error) = set_setting(FAILURE, None, cx) {
        eprintln!("更新の失敗の控えを消せませんでした: {error}");
    }
    Some(text.into())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    use gpui_kit::TestAppContext;
    use malakt_core::Store;

    use super::{
        connect, install_and_restart, menu_label, ready_version, shared, Source, Staged, Updater,
    };

    fn start(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(Store::open_in_memory().unwrap(), cx));
    }

    fn not_found_server() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buffer) {
                        Ok(n) if n > 0 => request.extend_from_slice(&buffer[..n]),
                        _ => break,
                    }
                }
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}",
                );
            }
        });
        base
    }

    #[gpui_kit::test]
    fn before_connecting_there_is_nothing_to_update(cx: &mut TestAppContext) {
        start(cx);
        cx.update(|cx| {
            let updater = cx.global::<Updater>();
            assert!(!updater.available);
            assert!(matches!((updater.check)(None), Ok(None)));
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
    fn connecting_checks_the_releases_for_a_newer_version(cx: &mut TestAppContext) {
        start(cx);
        let base = not_found_server();
        let root = tempfile::tempdir().unwrap();
        let source = Source {
            latest: format!("{base}/latest"),
            downloads: format!("{base}/download/"),
        };
        cx.update(|cx| {
            connect(
                source,
                "linux-x86_64",
                root.path().join("malakt-mahoz"),
                root.path().join("update"),
                cx,
            )
        });
        cx.update(|cx| assert!(cx.global::<Updater>().available));
        cx.executor().allow_parking();
        for _ in 0..200 {
            cx.run_until_parked();
            if !cx.update(|cx| shared(cx).read(cx).running) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        cx.update(|cx| {
            assert!(!shared(cx).read(cx).running);
            assert_eq!(ready_version(cx), None);
            assert_eq!(menu_label(cx), Some("自動アップデートを無効にする"));
        });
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
        assert_eq!(*installed.lock().unwrap(), ["0.2.0"]);
        assert!(restart.try_recv().unwrap().is_some());
        cx.update(|cx| {
            assert_eq!(ready_version(cx), None);
            assert!(crate::session::is_quitting(cx));
        });
    }
}
