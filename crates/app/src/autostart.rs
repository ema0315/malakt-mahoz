use malakt_words::{mark, say, tell};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use gpui_kit::*;

pub type Read = Arc<dyn Fn() -> Result<bool, String> + Send + Sync>;
pub type Write = Arc<dyn Fn(bool) -> Result<(), String> + Send + Sync>;

#[derive(Clone)]
pub struct Launcher {
    pub available: bool,
    pub read: Read,
    pub write: Write,
}

impl Global for Launcher {}

struct Entry {
    name: String,
    args: Vec<String>,
}

impl Entry {
    fn current() -> Self {
        let id = crate::profiles::current_id();
        Self {
            name: if id.is_empty() || !cfg!(windows) {
                crate::app_name().to_owned()
            } else {
                format!("{} {id}", crate::APP_NAME)
            },
            args: crate::profiles::launch_args(&id),
        }
    }

    fn app(&self) -> malakt_autostart::App<'_> {
        malakt_autostart::App {
            id: crate::app_id(),
            name: &self.name,
            args: &self.args,
        }
    }
}

pub fn forget(id: &str) -> Result<(), String> {
    let entry = Entry {
        name: format!("{} {id}", crate::APP_NAME),
        args: Vec::new(),
    };
    let app_id = crate::profiles::app_id_of(id);
    malakt_autostart::disable(malakt_autostart::App {
        id: &app_id,
        ..entry.app()
    })
    .map_err(|e| say!("スタートアップの登録を外せませんでした: {e}", e))
}

const UNAVAILABLE: &str = mark!("この OS ではスタートアップに登録できません");

fn current_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|e| say!("動いているアプリの場所がわかりません: {e}", e))?;
    if cfg!(windows) {
        return Ok(exe);
    }
    exe.canonicalize().map_err(|e| {
        say!(
            "動いているアプリの場所（{exe}）を読めません: {e}",
            exe = exe.display(),
            e
        )
    })
}

fn registrable(exe: &Path) -> Result<(), String> {
    if exe
        .components()
        .any(|c| c.as_os_str() == "AppTranslocation")
    {
        return Err(
            say!("ダウンロードしたフォルダーから動かしているので、スタートアップに登録できません。「アプリケーション」フォルダーへ移してから、もう一度オンにしてください。")
                .into(),
        );
    }
    Ok(())
}

impl Launcher {
    pub fn none() -> Self {
        Self {
            available: false,
            read: Arc::new(|| Ok(false)),
            write: Arc::new(|_| Err(tell(UNAVAILABLE).into())),
        }
    }

    pub fn system() -> Self {
        if !malakt_autostart::supported() {
            return Self::none();
        }
        Self {
            available: true,
            read: Arc::new(|| {
                malakt_autostart::registered(Entry::current().app())
                    .map(|target| target.is_some())
                    .map_err(|e| say!("スタートアップの登録を読めませんでした: {e}", e))
            }),
            write: Arc::new(|on| {
                if !on {
                    return malakt_autostart::disable(Entry::current().app())
                        .map_err(|e| say!("スタートアップから外せませんでした: {e}", e));
                }
                let exe = current_exe()?;
                registrable(&exe)?;
                malakt_autostart::enable(Entry::current().app(), &exe)
                    .map_err(|e| say!("スタートアップに登録できませんでした: {e}", e))
            }),
        }
    }
}

static PROCESS: OnceLock<Launcher> = OnceLock::new();

pub fn use_system() {
    let _ = PROCESS.set(Launcher::system());
}

pub fn process() -> Launcher {
    PROCESS.get().cloned().unwrap_or_else(Launcher::none)
}

pub fn init(cx: &mut App) {
    cx.set_global(Launcher::none());
}

pub fn use_system_here(cx: &mut App) {
    cx.set_global(Launcher::system());
}

pub fn connect_system(cx: &mut App) -> Result<(), String> {
    cx.set_global(Launcher::system());
    if cfg!(debug_assertions) || !malakt_autostart::supported() {
        return Ok(());
    }
    let entry = Entry::current();
    let Some(target) = malakt_autostart::registered(entry.app())
        .map_err(|e| say!("スタートアップの登録を読めませんでした: {e}", e))?
    else {
        return Ok(());
    };
    if target.exists() {
        return Ok(());
    }
    let exe = current_exe()?;
    registrable(&exe)?;
    malakt_autostart::enable(entry.app(), &exe).map_err(|e| {
        say!(
            "スタートアップの登録を、動かしたアプリの場所（{exe}）に直せませんでした: {e}",
            exe = exe.display(),
            e
        )
    })
}

pub fn available(cx: &App) -> bool {
    cx.global::<Launcher>().available
}

pub fn enabled(cx: &App) -> bool {
    let launcher = cx.global::<Launcher>();
    launcher.available && (launcher.read)().unwrap_or(false)
}

pub fn set_enabled(on: bool, cx: &App) -> Result<(), String> {
    let launcher = cx.global::<Launcher>();
    if !launcher.available {
        return Err(tell(UNAVAILABLE).into());
    }
    (launcher.write)(on)
}

pub fn toggle(cx: &App) -> Result<(), String> {
    let launcher = cx.global::<Launcher>();
    if !launcher.available {
        return Err(tell(UNAVAILABLE).into());
    }
    let on = (launcher.read)()?;
    (launcher.write)(!on)
}

#[cfg(test)]
mod tests {
    use super::{process, registrable};
    use std::path::Path;

    #[test]
    fn a_translocated_app_is_not_registered() {
        let translocated = Path::new(
            "/private/var/folders/x/T/AppTranslocation/1234/d/Malakt Mahoz.app/Contents/MacOS/malakt-mahoz",
        );
        assert!(registrable(translocated).is_err());
        assert!(registrable(Path::new(
            "/Applications/Malakt Mahoz.app/Contents/MacOS/malakt-mahoz"
        ))
        .is_ok());
    }

    #[test]
    fn nothing_is_registered_until_the_process_is_connected() {
        let launcher = process();
        assert!(!launcher.available);
        assert_eq!((launcher.read)(), Ok(false));
        assert!((launcher.write)(true).is_err());
    }
}
