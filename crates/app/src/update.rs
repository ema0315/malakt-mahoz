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
    let progress = cx.new(|_| Progress {
        ready: None,
        running: false,
    });
    cx.set_global(Shared(progress));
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
    let ready = shared(cx).read(cx).ready.as_ref()?;
    Some(ready.version.clone().into())
}

pub fn set_enabled(on: bool, cx: &mut App) -> Result<(), String> {
    set_setting(SETTING, (!on).then_some("off"), cx)
        .map_err(|e| format!("設定を保存できませんでした。{e}"))?;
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
    if !updater.available || !enabled(cx) {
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
                            cx.emit(Failed(
                                format!(
                                    "取ってきた v{} を消せませんでした（{}）: {error}",
                                    staged.version,
                                    staged.dir.display()
                                )
                                .into(),
                            ));
                        }
                    }
                    Ok(None) | Err(Error::Offline(_)) => {}
                    Err(Error::Failed(text)) => cx.emit(Failed(text.into())),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

fn install(cx: &mut App) -> Option<Result<(), String>> {
    if !enabled(cx) {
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
    match install(cx) {
        Some(Err(text)) => Err(text),
        Some(Ok(())) => {
            crate::session::quitting(cx);
            cx.restart();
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
