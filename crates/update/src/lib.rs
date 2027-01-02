mod fetch;
mod os;
mod place;

use std::path::{Path, PathBuf};

pub use fetch::{check, latest, look, look_from, offer, prepare, stage, Looked};
pub use place::{clear_leftovers, install, place};

#[derive(Debug, Clone)]
pub struct Source {
    pub latest: String,
    pub releases: String,
    pub compare: String,
    pub downloads: String,
    pub os: Option<String>,
}

impl Source {
    pub fn github() -> Self {
        Self {
            // https://docs.github.com/en/rest/releases/releases
            latest: "https://api.github.com/repos/ema0315/malakt-mahoz/releases/latest".into(),
            // https://docs.github.com/en/rest/releases/releases
            releases: "https://api.github.com/repos/ema0315/malakt-mahoz/releases?per_page=100"
                .into(),
            // https://docs.github.com/en/rest/commits/commits
            compare: "https://api.github.com/repos/ema0315/malakt-mahoz/compare/".into(),
            // https://docs.github.com/en/rest/releases/assets
            downloads: "https://github.com/ema0315/malakt-mahoz/releases/download/".into(),
            os: os::version(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    Offline(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub archive: String,
    pub archive_url: String,
    pub sums_url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Staged {
    pub version: String,
    pub dir: PathBuf,
    pub payload: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Running {
    pub version: String,
    pub commit: Option<String>,
    pub early: bool,
}

impl Running {
    pub fn built() -> Self {
        let filled = |value: Option<&'static str>| value.filter(|value| !value.is_empty());
        Self {
            version: filled(option_env!("MALAKT_BASE_VERSION"))
                .unwrap_or(env!("CARGO_PKG_VERSION"))
                .into(),
            commit: filled(option_env!("MALAKT_COMMIT")).map(str::to_owned),
            early: false,
        }
    }

    pub(crate) fn position(&self) -> String {
        match &self.commit {
            Some(commit) => commit.clone(),
            None => format!("v{}", self.version),
        }
    }
}

impl From<&str> for Running {
    fn from(version: &str) -> Self {
        Self {
            version: version.into(),
            ..Self::default()
        }
    }
}

pub fn commit_of(version: &str) -> Option<&str> {
    (version.len() == 40 && version.bytes().all(|b| b.is_ascii_hexdigit())).then_some(version)
}

pub fn title(version: &str) -> String {
    match commit_of(version) {
        Some(commit) => commit.chars().take(7).collect(),
        None => format!("v{version}"),
    }
}

pub fn platform() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x86_64")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("macos-aarch64")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("windows-x86_64")
    } else {
        None
    }
}

pub fn replaceable(exe: &Path) -> bool {
    let parts: Vec<_> = exe
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    !parts
        .iter()
        .any(|p| p == "target" || p == "AppTranslocation")
}

fn parse(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.');
    let numbers = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some(numbers)
}

pub fn newer(candidate: &str, current: &str) -> bool {
    match (parse(candidate), parse(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

pub const RELEASES: &str = "https://github.com/ema0315/malakt-mahoz/releases/tag/";

pub fn tag_in(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("/download/")?;
    rest.split_once('/').map(|(tag, _)| tag)
}

pub fn tag_of(staged: &Staged) -> Option<String> {
    marker(&staged.dir)?["tag"].as_str().map(str::to_owned)
}

const READY: &str = "ready.json";

pub(crate) struct Lock(#[allow(dead_code)] std::fs::File);

pub(crate) fn lock(dir: &Path) -> std::io::Result<Option<Lock>> {
    let path = dir.with_extension("lock");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Lock(file))),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

pub(crate) fn still_staged(staged: &Staged) -> bool {
    read_ready(&staged.dir).as_ref() == Some(staged) && staged.payload.exists()
}

pub fn staged(dir: &Path, running: impl Into<Running>) -> Option<Staged> {
    let running = running.into();
    let here = fetched_from(dir).as_deref() == Some(running.position().as_str());
    let found = read_ready(dir).filter(|s| {
        let wanted = match commit_of(&s.version) {
            Some(_) => running.early && here,
            None => newer(&s.version, &running.version) && (running.commit.is_none() || here),
        };
        wanted && s.payload.exists()
    });
    if found.is_none() && dir.exists() {
        let _ = std::fs::remove_dir_all(dir);
    }
    found
}

fn marker(dir: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(dir.join(READY)).ok()?;
    serde_json::from_str(&text).ok()
}

fn fetched_from(dir: &Path) -> Option<String> {
    marker(dir)?["from"].as_str().map(str::to_owned)
}

pub(crate) fn write_from(dir: &Path, from: &str, tag: Option<&str>) -> std::io::Result<()> {
    let Some(mut value) = marker(dir) else {
        return Ok(());
    };
    value["from"] = from.into();
    value["tag"] = tag.into();
    std::fs::write(dir.join(READY), value.to_string())
}

fn read_ready(dir: &Path) -> Option<Staged> {
    let value = marker(dir)?;
    let name = value["payload"].as_str()?;
    if name.contains(['/', '\\']) || name.starts_with('.') {
        return None;
    }
    Some(Staged {
        version: value["version"].as_str()?.to_owned(),
        dir: dir.to_owned(),
        payload: dir.join("payload").join(name),
    })
}

fn write_ready(dir: &Path, version: &str, payload: &str) -> std::io::Result<()> {
    let value = serde_json::json!({ "version": version, "payload": payload });
    std::fs::write(dir.join(READY), value.to_string())
}

pub fn discard(staged: &Staged) -> std::io::Result<()> {
    match std::fs::remove_dir_all(&staged.dir) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("0.2.0", "0.1.9"));
        assert!(newer("v0.10.0", "0.9.0"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(newer("1.0.20261201", "0.1.0"));
        assert!(newer("1.4.20261210", "1.4.20261209"));
        assert!(newer("1.5.20270101", "1.4.20261210"));
        assert!(!newer("1.4.20261209", "1.4.20261210"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("0.1.0", "0.2.0"));
        assert!(!newer("0.2", "0.1.0"));
        assert!(!newer("0.2.0-beta", "0.1.0"));
        assert!(!newer("0.2.0.1", "0.1.0"));
        assert!(!newer("latest", "0.1.0"));
    }

    #[test]
    fn a_commit_is_titled_by_its_short_hash_and_a_release_by_its_number() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(commit_of(commit), Some(commit));
        assert_eq!(commit_of(&commit[..39]), None);
        assert_eq!(commit_of("1.0.20261207"), None);
        assert_eq!(title(commit), "0123456");
        assert_eq!(title("1.0.20261207"), "v1.0.20261207");
    }

    #[test]
    fn source_builds_and_translocated_apps_are_left_alone() {
        assert!(replaceable(Path::new(
            "/Applications/Malakt Mahoz.app/Contents/MacOS/malakt-mahoz"
        )));
        assert!(replaceable(Path::new("/home/a/.local/bin/malakt-mahoz")));
        assert!(!replaceable(Path::new(
            "/home/a/src/malakt-mahoz/target/release/malakt-mahoz"
        )));
        assert!(!replaceable(Path::new(
            "/private/var/folders/x/AppTranslocation/1234/d/Malakt Mahoz.app/Contents/MacOS/malakt-mahoz"
        )));
    }

    #[test]
    fn leftovers_from_an_unfinished_download_are_removed() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("update");
        assert_eq!(staged(&dir, "0.1.0"), None);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("archive"), b"half").unwrap();
        assert_eq!(staged(&dir, "0.1.0"), None);
        assert!(!dir.exists());

        std::fs::create_dir_all(dir.join("payload")).unwrap();
        std::fs::write(dir.join("payload/malakt-mahoz"), b"new").unwrap();
        write_ready(&dir, "0.2.0", "malakt-mahoz").unwrap();
        let found = staged(&dir, "0.1.0").unwrap();
        assert_eq!(found.version, "0.2.0");
        assert_eq!(found.payload, dir.join("payload/malakt-mahoz"));
        assert_eq!(staged(&dir, "0.2.0"), None);
        assert!(!dir.exists());
    }

    #[test]
    fn a_marker_pointing_outside_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("update");
        std::fs::create_dir_all(dir.join("payload")).unwrap();
        std::fs::write(root.path().join("elsewhere"), b"x").unwrap();
        write_ready(&dir, "0.2.0", "../../elsewhere").unwrap();
        assert_eq!(staged(&dir, "0.1.0"), None);
        assert!(root.path().join("elsewhere").exists());
    }

    #[test]
    fn the_lock_is_held_by_one_holder_at_a_time() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("data/update");
        let first = lock(&dir).unwrap();
        assert!(first.is_some());
        assert!(lock(&dir).unwrap().is_none());
        assert!(root.path().join("data/update.lock").exists());
        assert!(!dir.exists());
        drop(first);
        assert!(lock(&dir).unwrap().is_some());
    }

    #[test]
    fn discarding_twice_is_fine() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("update");
        std::fs::create_dir_all(dir.join("payload")).unwrap();
        let staged = Staged {
            version: "0.2.0".into(),
            payload: dir.join("payload/x"),
            dir: dir.clone(),
        };
        discard(&staged).unwrap();
        assert!(!dir.exists());
        discard(&staged).unwrap();
    }
}
