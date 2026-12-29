use malakt_words::say;
use std::io::Read;
use std::path::{Path, PathBuf};

use base64::Engine;
use sha2::{Digest, Sha256};

use crate::fetch::{Origin, MAX_FILE};
use crate::manifest::{self, Manifest};

pub const ENV_DIRS: &str = "MALAKT_MAHOZ_PLUGINS";

pub fn default_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join(".malakt-mahoz").join("plugins"))
}

pub fn folders(use_default: bool, extra: &[PathBuf], env: Option<&std::ffi::OsStr>) -> Vec<Folder> {
    let mut list: Vec<Folder> = Vec::new();
    let mut push = |path: PathBuf, from: Source| {
        if !path.as_os_str().is_empty() && !list.iter().any(|f| f.path == path) {
            list.push(Folder { path, from });
        }
    };
    if use_default {
        if let Some(dir) = default_dir() {
            push(dir, Source::Default);
        }
    }
    for dir in extra {
        push(dir.clone(), Source::Setting);
    }
    if let Some(env) = env {
        for dir in std::env::split_paths(env) {
            push(dir, Source::Env);
        }
    }
    list
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Default,
    Setting,
    Env,
}

impl Source {
    pub fn code(self) -> &'static str {
        match self {
            Source::Default => "default",
            Source::Setting => "setting",
            Source::Env => "env",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub path: PathBuf,
    pub from: Source,
}

#[derive(Debug, Clone)]
pub struct Found {
    pub manifest: Manifest,
    pub assets: Assets,
    pub files: Vec<String>,
    pub origin: Option<Origin>,
    pub dir: PathBuf,
    pub hash: String,
    pub shadowed: Vec<PathBuf>,
    pub bundled: Option<&'static [u8]>,
    pub granted: Vec<PathBuf>,
}

pub const BUNDLED: &str = "bundled";

impl Found {
    pub fn bundled(toml: &str, wasm: &'static [u8]) -> Result<Found, String> {
        Ok(Found {
            manifest: Manifest::parse(toml)?,
            assets: Assets::new(),
            files: Vec::new(),
            origin: None,
            dir: PathBuf::new(),
            hash: BUNDLED.to_owned(),
            shadowed: Vec::new(),
            bundled: Some(wasm),
            granted: Vec::new(),
        })
    }

    pub fn code(&self, approved: &str) -> Result<Vec<u8>, String> {
        if self.manifest.is_pack() {
            return Err(say!("素材のプラグインは実行できません").into());
        }
        let (now, wasm) = match self.bundled {
            Some(wasm) => (self.hash.clone(), wasm.to_vec()),
            None => {
                let read = read_one(&self.dir)?;
                (read.hash, read.code)
            }
        };
        if now != approved {
            return Err(say!("有効にしたあとで、プラグインのファイルが変わりました。設定の「プラグイン」でもう一度有効にしてください").into());
        }
        Ok(wasm)
    }

    pub fn rewritten(&self) -> bool {
        let origin = self.origin.as_ref();
        origin.is_some_and(|origin| origin.hash != self.hash)
    }

    pub fn wasm_path(&self) -> PathBuf {
        self.dir.join(&self.manifest.wasm)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub path: PathBuf,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct Discovery {
    pub plugins: Vec<Found>,
    pub problems: Vec<Problem>,
}

pub fn discover(folders: &[Folder]) -> Discovery {
    let mut found = Discovery::default();
    for folder in folders {
        let entries = match std::fs::read_dir(&folder.path) {
            Ok(entries) => entries,
            Err(error) => {
                let missing = error.kind() == std::io::ErrorKind::NotFound;
                if !(missing && folder.from == Source::Default) {
                    found.problems.push(Problem {
                        path: folder.path.clone(),
                        text: say!("フォルダーを読めませんでした: {error}", error),
                    });
                }
                continue;
            }
        };
        let mut dirs: Vec<PathBuf> = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => {
                    let path = entry.path();
                    if path.join(manifest::FILE).is_file() {
                        dirs.push(path);
                    }
                }
                Err(error) => found.problems.push(Problem {
                    path: folder.path.clone(),
                    text: say!("フォルダーを読めませんでした: {error}", error),
                }),
            }
        }
        dirs.sort();
        for dir in dirs {
            match read_one(&dir) {
                Ok(read) => {
                    if let Some(first) = found
                        .plugins
                        .iter_mut()
                        .find(|p| p.manifest.id == read.manifest.id)
                    {
                        first.shadowed.push(dir);
                    } else {
                        found.plugins.push(Found {
                            manifest: read.manifest,
                            assets: read.assets,
                            files: read.files,
                            origin: origin_of(&dir),
                            dir,
                            hash: read.hash,
                            shadowed: Vec::new(),
                            bundled: None,
                            granted: Vec::new(),
                        });
                    }
                }
                Err(text) => found.problems.push(Problem { path: dir, text }),
            }
        }
    }
    found
}

pub const ORIGIN: &str = "source.json";

fn origin_of(dir: &Path) -> Option<Origin> {
    let text = std::fs::read(dir.join(ORIGIN)).ok()?;
    serde_json::from_slice(&text).ok()
}

pub type Assets = std::collections::BTreeMap<String, std::sync::Arc<[u8]>>;

pub struct Whole {
    pub manifest: Manifest,
    pub hash: String,
    pub assets: Assets,
    pub code: Vec<u8>,
    pub files: Vec<String>,
}

const MAX_ASSETS: u64 = 32 * 1024 * 1024;

fn decoded(name: &str, text: &str) -> Result<Vec<u8>, String> {
    let text: String = text.split_whitespace().collect();
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|e| say!("{name} の base64 を読めませんでした: {e}", name, e))
}

type Get<'a> = &'a dyn Fn(&str, Option<u64>) -> Result<Vec<u8>, String>;

pub fn read_with(get: Get) -> Result<Whole, String> {
    let text = get(manifest::FILE, None)?;
    let source = std::str::from_utf8(&text)
        .map_err(|_| say!("{name} が UTF-8 ではありません", name = manifest::FILE))?;
    let mut manifest = Manifest::parse(source)
        .map_err(|e| malakt_words::without_hidden(&e))
        .map_err(|e| say!("{name} が正しくありません: {e}", name = manifest::FILE, e))?;
    painted(&manifest)?;
    let mut assets = Assets::new();
    let mut files = vec![manifest::FILE.to_owned()];
    if manifest.is_pack() {
        let mut budget = MAX_ASSETS;
        let mut hasher = Sha256::new();
        hasher.update(b"resources");
        for item in manifest.materials_mut() {
            if item.file.is_empty() || assets.contains_key(&item.file) {
                continue;
            }
            let bytes = match item.data.take() {
                Some(data) => decoded(&item.file, &data)?,
                None => {
                    files.push(item.file.clone());
                    get(&item.file, Some(budget))?
                }
            };
            budget = budget
                .checked_sub(bytes.len() as u64)
                .ok_or(say!("素材が大きすぎます"))?;
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(&bytes);
            assets.insert(item.file.clone(), bytes.into());
        }
        crate::languages::read(&manifest, &assets)?;
        return Ok(Whole {
            manifest,
            hash: hash(&text, &hasher.finalize()),
            assets,
            code: Vec::new(),
            files,
        });
    }
    let code = match manifest.wasm_base64.take() {
        Some(data) => decoded("wasm_base64", &data)?,
        None => {
            files.push(manifest.wasm.clone());
            get(&manifest.wasm, None)?
        }
    };
    Ok(Whole {
        manifest,
        hash: hash(&text, &code),
        assets,
        code,
        files,
    })
}

fn painted(manifest: &Manifest) -> Result<(), String> {
    for style in &manifest.styles {
        malakt_core::clock_style::Paint::default()
            .apply(&style.css)
            .map_err(|error| format!("{}: {error}", style.title))?;
    }
    Ok(())
}

pub(crate) fn read_one(dir: &Path) -> Result<Whole, String> {
    read_with(&|name, budget| {
        let path = dir.join(name);
        let unread = |e: std::io::Error| say!("{name} を読めませんでした: {e}", name, e);
        if let Some(budget) = budget {
            let meta = path.symlink_metadata().map_err(unread)?;
            if !meta.is_file() || meta.len() > budget {
                return Err(say!(
                    "素材を読み込めません（合計 32 MB まで）: {file}",
                    file = name
                ));
            }
        }
        let max = budget.unwrap_or(MAX_FILE);
        let mut data = Vec::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(max + 1).read_to_end(&mut data))
            .map_err(unread)?;
        if data.len() as u64 > max {
            return Err(say!("素材が大きすぎます").into());
        }
        Ok(data)
    })
}

pub fn hash(manifest: &[u8], wasm: &[u8]) -> String {
    let mut h = Sha256::new();
    for part in [manifest, wasm] {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(root: &Path, folder: &str, id: &str) -> PathBuf {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(manifest::FILE),
            format!("id = \"{id}\"\nname = \"{folder}\"\nversion = \"1\"\napi = 1\n"),
        )
        .unwrap();
        std::fs::write(dir.join(manifest::DEFAULT_WASM), b"\0asm").unwrap();
        dir
    }

    fn setting(path: &Path) -> Folder {
        Folder {
            path: path.to_owned(),
            from: Source::Setting,
        }
    }

    #[test]
    fn folders_are_merged_in_order_and_the_first_id_wins() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        plugin(a.path(), "one", "one");
        let first = plugin(a.path(), "two", "two");
        let second = plugin(b.path(), "two-copy", "two");
        plugin(b.path(), "three", "three");
        std::fs::create_dir(b.path().join("not-a-plugin")).unwrap();
        let found = discover(&[setting(a.path()), setting(b.path())]);
        let ids: Vec<_> = found
            .plugins
            .iter()
            .map(|p| p.manifest.id.as_str())
            .collect();
        assert_eq!(ids, ["one", "two", "three"]);
        let two = &found.plugins[1];
        assert_eq!(two.dir, first);
        assert_eq!(two.shadowed, [second]);
        assert!(found.problems.is_empty(), "{:?}", found.problems);
    }

    #[test]
    fn broken_plugins_and_missing_folders_are_reported() {
        let a = tempfile::tempdir().unwrap();
        let bad = plugin(a.path(), "bad", "bad");
        std::fs::write(bad.join(manifest::FILE), "id = 1").unwrap();
        let no_wasm = plugin(a.path(), "no-wasm", "no-wasm");
        std::fs::remove_file(no_wasm.join(manifest::DEFAULT_WASM)).unwrap();
        let missing = a.path().join("missing");
        let found = discover(&[setting(a.path()), setting(&missing)]);
        assert!(found.plugins.is_empty());
        let paths: Vec<_> = found.problems.iter().map(|p| p.path.clone()).collect();
        assert_eq!(paths, [bad, no_wasm, missing.clone()]);
        let quiet = discover(&[Folder {
            path: missing,
            from: Source::Default,
        }]);
        assert!(quiet.problems.is_empty());
    }

    #[test]
    fn a_pack_needs_no_code_and_its_approval_covers_each_asset() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("k3vn8rtc");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(
            dir.join("plugin.toml"),
            r##"id="k3vn8rtc"
name="q7xk2mvp"
api=1
version="1"
[[styles]]
id="q7xk2mvp"
title="y9fz3wqd"
css="color:#123456"
file="y9fz3wqd.png"
[[sounds]]
id="w2hd5qpe"
title="h3nd8wzr"
file="h3nd8wzr.wav"
"##,
        )
        .unwrap();
        std::fs::write(dir.join("y9fz3wqd.png"), b"q7xk2mvp").unwrap();
        std::fs::write(dir.join("h3nd8wzr.wav"), b"k3vn8rtc").unwrap();
        let read = || discover(&[setting(root.path())]).plugins.remove(0);
        let a = read();
        assert_eq!(a.assets.len(), 2);
        assert!(a.manifest.is_pack());
        std::fs::write(dir.join("h3nd8wzr.wav"), b"q7xk2mvp").unwrap();
        let b = read();
        assert_ne!(a.hash, b.hash);
        assert_eq!(a.assets["h3nd8wzr.wav"].as_ref(), b"k3vn8rtc");
        std::fs::write(dir.join("y9fz3wqd.png"), b"w2hd5qpe").unwrap();
        assert_ne!(b.hash, read().hash);
    }

    #[test]
    fn the_hash_follows_both_files() {
        let a = tempfile::tempdir().unwrap();
        let dir = plugin(a.path(), "one", "one");
        let before = discover(&[setting(a.path())]).plugins[0].hash.clone();
        std::fs::write(dir.join(manifest::DEFAULT_WASM), b"\0asm2").unwrap();
        let after = discover(&[setting(a.path())]).plugins[0].hash.clone();
        assert_ne!(before, after);
        assert_ne!(hash(b"ab", b"c"), hash(b"a", b"bc"));
    }

    #[test]
    fn folder_order_and_duplicates() {
        let extra = [
            PathBuf::from("/x"),
            PathBuf::from("/y"),
            PathBuf::from("/x"),
        ];
        let env = std::env::join_paths([PathBuf::from("/y"), PathBuf::from("/z")]).unwrap();
        let list = folders(false, &extra, Some(&env));
        let paths: Vec<_> = list.iter().map(|f| f.path.clone()).collect();
        assert_eq!(
            paths,
            [
                PathBuf::from("/x"),
                PathBuf::from("/y"),
                PathBuf::from("/z")
            ]
        );
        assert_eq!(list[2].from, Source::Env);
        let with_default = folders(true, &[], None);
        assert_eq!(with_default.first().map(|f| f.from), Some(Source::Default));
    }
}
