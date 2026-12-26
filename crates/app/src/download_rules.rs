use malakt_words::say;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

pub use malakt_core::download::{subfolder, today, DEFAULT_PATTERN, TOKENS};
use serde::{Deserialize, Serialize};

pub const SETTING: &str = "browser.download_rules";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub folder: Option<PathBuf>,
    pub ask: bool,
    pub subfolder: Option<String>,
}

impl Rules {
    pub fn check(&self) -> Result<(), String> {
        if let Some(folder) = &self.folder {
            if !folder.is_absolute() {
                return Err(say!(
                    "保存先「{path}」はフォルダの場所の全体で書いてください",
                    path = folder.display()
                ));
            }
        }
        if let Some(pattern) = &self.subfolder {
            subfolder(pattern, chrono::NaiveDate::default())?;
        }
        Ok(())
    }

    pub fn dir(&self, base: &Path, today: chrono::NaiveDate) -> Result<PathBuf, String> {
        let root = self.folder.as_deref().unwrap_or(base);
        match &self.subfolder {
            Some(pattern) => Ok(root.join(subfolder(pattern, today)?)),
            None => Ok(root.to_path_buf()),
        }
    }
}

static CURRENT: RwLock<Option<Rules>> = RwLock::new(None);

pub fn set_current(rules: &Rules) {
    let mut current = CURRENT.write().unwrap_or_else(|e| e.into_inner());
    *current = Some(rules.clone());
}

pub fn current() -> Rules {
    CURRENT
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day() -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 3, 7).unwrap()
    }

    #[test]
    fn broken_patterns_are_refused() {
        for pattern in ["", "yyyy/", "../yyyy", "a:b", "'yyyy", "yyyy/ . /dd"] {
            assert!(subfolder(pattern, day()).is_err(), "{pattern}");
        }
        let rules = Rules {
            folder: Some(PathBuf::from("relative")),
            ..Default::default()
        };
        assert!(rules.check().is_err());
    }

    #[test]
    fn the_folder_follows_the_rules() {
        let base = Path::new("/home/a/Downloads");
        assert_eq!(Rules::default().dir(base, day()).unwrap(), base);
        let rules = Rules {
            folder: Some(PathBuf::from("/data/dl")),
            ask: false,
            subfolder: Some(DEFAULT_PATTERN.into()),
        };
        assert_eq!(
            rules.dir(base, day()).unwrap(),
            PathBuf::from("/data/dl/2026-03-07")
        );
    }

    #[test]
    fn old_settings_still_load() {
        let rules: Rules = serde_json::from_str(r#"{"ask":true}"#).unwrap();
        assert!(rules.ask);
        assert_eq!(rules.subfolder, None);
    }
}
