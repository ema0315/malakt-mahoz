use std::path::{Path, PathBuf};

use malakt_core::home;
use malakt_update::{Error, Looked, Running, Source};
use malakt_words::say;

use crate::wire;

pub struct Install {
    pub source: Source,
    pub platform: &'static str,
    pub current: Running,
    pub app: PathBuf,
    pub dir: PathBuf,
    pub databases: Vec<PathBuf>,
}

fn told(error: Error) -> String {
    match error {
        Error::Offline(text) | Error::Failed(text) => text,
    }
}

fn while_apps_closed(databases: &[PathBuf]) -> Result<Vec<home::AppClosed>, String> {
    databases
        .iter()
        .map(|db| {
            home::while_app_closed(db)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| {
                    say!("アプリを開いている間は更新できません。アプリを閉じてから、もう一度実行してください").into()
                })
        })
        .collect()
}

impl Install {
    pub fn update(
        &self,
        mut agreed: impl FnMut(&str) -> Result<bool, String>,
    ) -> Result<Option<String>, String> {
        let release = match malakt_update::look_from(&self.source, &self.current, self.platform)
            .map_err(told)?
        {
            Looked::Newer(release) => release,
            Looked::Newest => {
                return Ok(Some(say!(
                    "v{version} は最新です",
                    version = self.current.version
                )))
            }
            Looked::NoRelease => {
                return Ok(Some(say!("公開されているバージョンがありません").into()))
            }
            Looked::NeedsNewerOs(version) => {
                return Err(say!(
                    "v{version} はこの OS のバージョンでは動きません。OS を更新してください",
                    version
                ))
            }
            Looked::NoFile(version) => {
                return Err(say!(
                    "v{version} にこの OS 用のファイルがありません",
                    version
                ))
            }
        };
        let version = &release.version;
        if !self.app.exists() {
            return Err(say!(
                "{path} がないため更新できません。アプリをインストールし直してください",
                path = self.app.display()
            ));
        }
        drop(while_apps_closed(&self.databases)?);
        let mut asked = false;
        let mut may_end = || {
            if asked || self.databases.iter().all(|db| wire::quiet(db)) {
                return Ok(true);
            }
            asked = true;
            agreed(&say!(
                "更新すると、バックグラウンドのシェルと bot の返事が終了します。v{version} に更新しますか？",
                version
            ))
        };
        if !may_end()? {
            return Ok(None);
        }
        println!("{}", say!("v{version} をダウンロードしています", version));
        let busy = || {
            String::from(say!(
                "別の更新が進んでいます。終わってから、もう一度実行してください"
            ))
        };
        let staged = malakt_update::prepare(&release, self.current.clone(), &self.dir)
            .map_err(told)?
            .ok_or_else(busy)?;
        if !may_end()? {
            return Ok(None);
        }
        let closed = while_apps_closed(&self.databases)?;
        if !malakt_update::place(&staged, &self.app)? {
            return Err(busy());
        }
        drop(closed);
        for db in &self.databases {
            wire::end(db)?;
        }
        Ok(Some(say!("v{version} に更新しました", version)))
    }
}

pub fn run(db: &Path) -> Result<(), String> {
    let exe = std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .map_err(|e| e.to_string())?;
    if cfg!(debug_assertions) || !malakt_update::replaceable(&exe) {
        return Err(say!("ソースからビルドした malakt は更新できません").into());
    }
    let base = home::base_dir();
    let mut databases = home::databases_in(&base);
    if db.exists() && !databases.iter().any(|known| known == db) {
        databases.push(db.to_owned());
    }
    let install = Install {
        source: Source::github(),
        platform: malakt_update::platform().ok_or(say!("この OS では更新できません"))?,
        current: Running::built(),
        app: exe.with_file_name(format!("malakt-mahoz{}", std::env::consts::EXE_SUFFIX)),
        dir: base.join("update"),
        databases,
    };
    if let Some(done) = install.update(wire::agreed)? {
        println!("{done}");
    }
    Ok(())
}
