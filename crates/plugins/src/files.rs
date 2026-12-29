use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use malakt_ai::files::{base64, decode_text};
use malakt_words::say;
use serde::Deserialize;
use serde_json::{json, Value};

pub const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;

pub type Files = Box<dyn FnMut(&str) -> String + Send>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    #[default]
    Text,
    Base64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default, rename = "as")]
    pub form: Form,
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub length: Option<u64>,
}

pub fn plain(path: PathBuf) -> PathBuf {
    let short = path.to_str().and_then(|text| text.strip_prefix(r"\\?\"));
    match short {
        Some(short) if short.as_bytes().get(1) == Some(&b':') => PathBuf::from(short),
        _ => path,
    }
}

pub fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize().map(plain)
}

fn inside(granted: &[PathBuf], path: &Path) -> bool {
    granted.iter().any(|root| path.starts_with(root))
}

fn real(granted: &[PathBuf], asked: &str) -> Result<PathBuf, String> {
    let refused = || say!("読むことを許可されていないパスです: {path}", path = asked);
    let path = Path::new(asked);
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(refused());
    }
    match canonical(path) {
        Ok(real) if inside(granted, &real) => Ok(real),
        Err(error) if inside(granted, path) => Err(unreadable(path, error)),
        _ => Err(refused()),
    }
}

fn unreadable(path: &Path, error: std::io::Error) -> String {
    say!(
        "ファイルを読めません（{path}）: {e}",
        path = path.display(),
        e = error
    )
}

fn roots(granted: &[PathBuf]) -> Value {
    let roots: Vec<Value> = granted
        .iter()
        .map(|path| json!({"path": path, "directory": path.is_dir()}))
        .collect();
    json!({ "granted": roots })
}

fn listed(granted: &[PathBuf], dir: &Path) -> Result<Value, String> {
    let failed = |e| unreadable(dir, e);
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let Ok(real) = canonical(&entry.path()) else {
            continue;
        };
        if !inside(granted, &real) {
            continue;
        }
        let meta = std::fs::metadata(&real).map_err(failed)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        entries.push((name, meta.is_dir(), meta.len()));
    }
    entries.sort();
    let entries: Vec<Value> = entries
        .into_iter()
        .map(|(name, directory, size)| json!({"name": name, "directory": directory, "size": size}))
        .collect();
    Ok(json!({ "entries": entries }))
}

fn content(path: &Path, ask: &Ask, size: u64) -> Result<Value, String> {
    let rest = size.saturating_sub(ask.offset);
    let length = ask.length.unwrap_or(rest).min(rest);
    if length > MAX_READ_BYTES {
        return Err(say!(
            "8 MB を超えるので、offset と length で分けて読んでください: {path}",
            path = path.display()
        ));
    }
    let failed = |e| unreadable(path, e);
    let mut file = std::fs::File::open(path).map_err(failed)?;
    file.seek(SeekFrom::Start(ask.offset)).map_err(failed)?;
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes).map_err(failed)?;
    Ok(match ask.form {
        Form::Base64 => json!({"size": size, "base64": base64(&bytes)}),
        Form::Text => {
            let text = decode_text(&bytes).ok_or_else(|| {
                say!(
                    "テキストではないので、as を base64 にしてください: {path}",
                    path = path.display()
                )
            })?;
            json!({"size": size, "text": text})
        }
    })
}

fn read(granted: &[PathBuf], input: &str) -> Result<Value, String> {
    let ask: Ask = serde_json::from_str(input)
        .map_err(|e| say!("read_file の入力を読めません: {error}", error = e))?;
    let Some(asked) = &ask.path else {
        return Ok(roots(granted));
    };
    let path = real(granted, asked)?;
    let meta = std::fs::metadata(&path).map_err(|e| unreadable(&path, e))?;
    if meta.is_dir() {
        listed(granted, &path)
    } else if meta.is_file() {
        content(&path, &ask, meta.len())
    } else {
        Err(say!(
            "ファイルではありません: {path}",
            path = path.display()
        ))
    }
}

pub fn answer(granted: &[PathBuf], input: &str) -> String {
    match read(granted, input) {
        Ok(ok) => json!({ "ok": ok }),
        Err(error) => json!({ "error": error }),
    }
    .to_string()
}

pub fn to(granted: Vec<PathBuf>) -> Files {
    Box::new(move |input| answer(&granted, input))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(granted: &[PathBuf], input: Value) -> Value {
        serde_json::from_str(&answer(granted, &input.to_string())).unwrap()
    }

    fn dir() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical(dir.path()).unwrap();
        std::fs::create_dir(root.join("q7xk2mvp")).unwrap();
        std::fs::write(root.join("q7xk2mvp/k3vn8rtc.txt"), "吾輩は猫である").unwrap();
        std::fs::write(root.join("h3nd8wzr.txt"), "名前はまだ無い").unwrap();
        (dir, root)
    }

    #[test]
    fn a_granted_folder_gives_its_files_and_listing() {
        let (_keep, root) = dir();
        let folder = root.join("q7xk2mvp");
        let granted = vec![folder.clone()];
        assert_eq!(
            told(&granted, json!({}))["ok"]["granted"],
            json!([{"path": folder, "directory": true}])
        );
        assert_eq!(
            told(&granted, json!({"path": folder}))["ok"]["entries"],
            json!([{"name": "k3vn8rtc.txt", "directory": false, "size": 21}])
        );
        let file = folder.join("k3vn8rtc.txt");
        assert_eq!(
            told(&granted, json!({"path": file}))["ok"],
            json!({"size": 21, "text": "吾輩は猫である"})
        );
        assert_eq!(
            told(
                &granted,
                json!({"path": file, "as": "base64", "offset": 3, "length": 3})
            )["ok"],
            json!({"size": 21, "base64": "6Lyp"})
        );
    }

    #[test]
    fn a_granted_file_gives_only_itself() {
        let (_keep, root) = dir();
        let granted = vec![root.join("h3nd8wzr.txt")];
        let asked = |path: PathBuf| told(&granted, json!({ "path": path }));
        assert!(asked(root.join("h3nd8wzr.txt"))["ok"].is_object());
        assert!(asked(root.join("q7xk2mvp/k3vn8rtc.txt"))["error"].is_string());
        assert!(asked(root.clone())["error"].is_string());
    }

    #[test]
    fn paths_out_of_the_grant_are_refused() {
        let (_keep, root) = dir();
        let granted = vec![root.join("q7xk2mvp")];
        for path in [
            root.join("h3nd8wzr.txt"),
            root.join("q7xk2mvp/../h3nd8wzr.txt"),
            root.join("t4hz9w"),
            PathBuf::from("k3vn8rtc.txt"),
        ] {
            let got = told(&granted, json!({ "path": path }));
            assert!(got["error"].as_str().unwrap().contains("許可"), "{got}");
        }
        assert!(told(&[], json!({"path": root}))["error"].is_string());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_leading_out_of_the_grant_is_refused_and_not_listed() {
        let (_keep, root) = dir();
        let folder = root.join("q7xk2mvp");
        std::os::unix::fs::symlink(root.join("h3nd8wzr.txt"), folder.join("t4hz9w")).unwrap();
        let granted = vec![folder.clone()];
        assert!(told(&granted, json!({"path": folder.join("t4hz9w")}))["error"].is_string());
        let listed = told(&granted, json!({ "path": folder }));
        assert_eq!(listed["ok"]["entries"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn up_to_the_limit_is_read_at_once() {
        let (_keep, root) = dir();
        let file = root.join("t4hz9w");
        let granted = vec![root.clone()];
        for (size, fits) in [(MAX_READ_BYTES, true), (MAX_READ_BYTES + 1, false)] {
            std::fs::File::create(&file).unwrap().set_len(size).unwrap();
            let got = told(&granted, json!({"path": file, "as": "base64"}));
            assert_eq!(got["ok"].is_object(), fits, "{size}");
        }
        let part = told(&granted, json!({"path": file, "as": "base64", "length": 4}));
        assert_eq!(part["ok"]["size"], MAX_READ_BYTES + 1);
    }

    #[test]
    fn windows_long_path_prefixes_are_dropped_from_drive_paths_only() {
        assert_eq!(
            plain(PathBuf::from(r"\\?\C:\q7xk2mvp")),
            PathBuf::from(r"C:\q7xk2mvp")
        );
        let share = PathBuf::from(r"\\?\UNC\q7xk2mvp\k3vn8rtc");
        assert_eq!(plain(share.clone()), share);
    }
}
