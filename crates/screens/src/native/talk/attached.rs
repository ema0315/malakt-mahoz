use anyhow::{Context, Result};
use malakt_ai::files::{self, FilePart, Shelf};
use malakt_core::Store;
use malakt_words::say;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub fn dir(s: &Store) -> Result<PathBuf> {
    let path = s.path().context(say!("プロファイルを開いてください"))?;
    Ok(path.with_file_name("ai-files"))
}

pub fn shown(part: &FilePart) -> Value {
    let mut told = part.to_json();
    told["image"] = json!(part.is_image());
    told
}

pub fn put(s: &Store, path: &Path) -> Result<Value> {
    let part = Shelf::new(dir(s)?).put_path(path);
    let part = part.map_err(anyhow::Error::msg)?;
    anyhow::ensure!(
        !part.hash.is_empty(),
        say!(
            "「{name}」は {mb} MB を超えるので添付できません",
            name = part.name,
            mb = files::MAX_COPY_BYTES / 1024 / 1024
        )
    );
    let mut told = shown(&part);
    told["icon"] = json!(malakt_core::view::file_icon(&part.name));
    Ok(told)
}

pub fn find(s: &Store, file: &Value) -> PathBuf {
    let kept = PathBuf::from(file["path"].as_str().unwrap_or_default());
    if kept.is_file() {
        return kept;
    }
    let hash = file["hash"].as_str().unwrap_or_default();
    let name = kept.file_name().unwrap_or_default();
    match dir(s) {
        Ok(dir) if !hash.is_empty() => dir.join(&hash[..hash.len().min(16)]).join(name),
        _ => kept,
    }
}

pub fn on_shelf(s: &Store, path: &str) -> Result<PathBuf> {
    let file = Path::new(path).canonicalize()?;
    anyhow::ensure!(
        file.starts_with(dir(s)?.canonicalize()?),
        say!("ファイルを開けません")
    );
    Ok(file)
}
