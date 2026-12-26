use malakt_words::{say, tell};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

fn db(error: &rusqlite::Error) -> String {
    say!("データを読み書きできませんでした: {error}", error)
}

fn io(error: &std::io::Error) -> String {
    say!("ファイルを読み書きできませんでした: {error}", error)
}

fn zipped(error: &zip::result::ZipError) -> String {
    say!("ZIP を読み書きできませんでした: {error}", error)
}

fn json(error: &serde_json::Error) -> String {
    say!(
        "データの形が正しくないため、読めませんでした: {error}",
        error
    )
}

fn not_found(what: &str) -> String {
    say!("見つかりません: {what}", what)
}

fn invalid(why: &str) -> String {
    say!("入力が正しくありません: {why}", why)
}

fn unsupported(version: &u32) -> String {
    say!(
        "対応していないエクスポート形式です（format_version = {version}）",
        version
    )
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("{}", db(.0))]
    Db(#[source] rusqlite::Error),
    #[error("{}", io(.0))]
    Io(#[from] std::io::Error),
    #[error("{}", zipped(.0))]
    Zip(#[from] zip::result::ZipError),
    #[error("{}", json(.0))]
    Json(#[from] serde_json::Error),
    #[error("{}", not_found(.0))]
    NotFound(String),
    #[error("{}", tell(crate::held::REFUSED))]
    Held,
    #[error("{}", invalid(.0))]
    Invalid(String),
    #[error("{}", say!("ワークスペースを自分自身やそのサブワークスペースの中には移動できません"))]
    Cycle,
    #[error("{}", unsupported(.0))]
    UnsupportedFormat(u32),
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        match error {
            rusqlite::Error::SqliteFailure(_, Some(text)) if text == crate::held::REFUSED => {
                Self::Held
            }
            error => Self::Db(error),
        }
    }
}

impl Error {
    pub fn busy(&self) -> bool {
        let Self::Db(error) = self else {
            return false;
        };
        matches!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
        )
    }
}
