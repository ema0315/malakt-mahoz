use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("データを読み書きできませんでした: {0}")]
    Db(#[source] rusqlite::Error),
    #[error("ファイルを読み書きできませんでした: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP を読み書きできませんでした: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("データの形が正しくないため、読めませんでした: {0}")]
    Json(#[from] serde_json::Error),
    #[error("見つかりません: {0}")]
    NotFound(String),
    #[error("{}", crate::held::REFUSED)]
    Held,
    #[error("入力が正しくありません: {0}")]
    Invalid(String),
    #[error("ワークスペースを自分自身やそのサブワークスペースの中には移動できません")]
    Cycle,
    #[error("対応していないエクスポート形式です（format_version = {0}）")]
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
