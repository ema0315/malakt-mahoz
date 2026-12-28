use std::path::{Path, PathBuf};

use base64::prelude::{Engine, BASE64_STANDARD};
use malakt_core::skills::read_skill_files;
use malakt_core::{new_id, Error, Result, Store};
use malakt_words::say;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Picked {
    name: String,
    folder: String,
    data: String,
}

struct Laid(PathBuf);

impl Drop for Laid {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn plain<'a>(name: &'a str, instead: &'a str) -> &'a str {
    Path::new(name)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(instead)
}

fn lay(root: &Path, at: usize, file: &Picked) -> Result<PathBuf> {
    let name = plain(&file.name, "SKILL.md");
    let unread = |error: String| {
        Error::Invalid(say!(
            "{path} を読めませんでした: {error}",
            path = name,
            error = error
        ))
    };
    let data = BASE64_STANDARD
        .decode(&file.data)
        .map_err(|error| unread(error.to_string()))?;
    let folder = root.join(at.to_string()).join(plain(&file.folder, "SKILL"));
    std::fs::create_dir_all(&folder).map_err(|error| unread(error.to_string()))?;
    let path = folder.join(name);
    std::fs::write(&path, data).map_err(|error| unread(error.to_string()))?;
    Ok(path)
}

pub(crate) fn import(s: &mut Store, workspace: Option<&str>, files: &[Picked]) -> Result<()> {
    let laid = Laid(std::env::temp_dir().join(format!("malakt-picked-{}", new_id())));
    let paths = files
        .iter()
        .enumerate()
        .map(|(at, file)| lay(&laid.0, at, file))
        .collect::<Result<Vec<_>>>()?;
    read_skill_files(&paths)
        .and_then(|read| s.add_read_ai_skills(workspace, read))
        .map_err(|error| match error {
            Error::Invalid(mut text) => {
                for path in &paths {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    text = text.replace(&path.display().to_string(), &name);
                }
                Error::Invalid(text)
            }
            other => other,
        })
}
