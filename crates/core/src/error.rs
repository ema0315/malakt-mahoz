use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("データを読み書きできませんでした: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("ファイルを読み書きできませんでした: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP を読み書きできませんでした: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("データの形が正しくないため、読めませんでした: {0}")]
    Json(#[from] serde_json::Error),
    #[error("見つかりません: {0}")]
    NotFound(String),
    #[error("入力が正しくありません: {0}")]
    Invalid(String),
    #[error("ワークスペースを自分自身やそのサブワークスペースの中には移動できません")]
    Cycle,
    #[error("対応していないエクスポート形式です（format_version = {0}）")]
    UnsupportedFormat(u32),
}
