use std::path::{Path, PathBuf};

use malakt_words::say;
use serde_json::{json, Value};

use crate::harm::{self, Harm};
use crate::tools::at_home;

pub const MANY: usize = 10;
const SHOWN: usize = 5;

fn local(path: &str) -> PathBuf {
    let host = crate::files::from_wsl(path, cfg!(windows));
    match host.as_os_str() == path {
        true => at_home(path),
        false => host,
    }
}

fn named(args: &Value) -> Vec<PathBuf> {
    args.get("paths")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|path| !path.trim().is_empty())
        .map(local)
        .collect()
}

fn temporary(path: &Path) -> bool {
    let scratch = crate::stage::root(&std::env::temp_dir(), "");
    harm::scratch_path(&path.to_string_lossy(), Some(&scratch.to_string_lossy()))
}

fn files_in(path: &Path) -> usize {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| files_in(&entry.path()))
            .sum(),
        Ok(_) => 1,
        Err(_) => 0,
    }
}

fn kept(args: &Value) -> Vec<PathBuf> {
    let mut paths = named(args);
    paths.retain(|path| !temporary(path));
    paths
}

pub fn count(args: &Value) -> usize {
    kept(args).iter().map(|path| files_in(path)).sum()
}

pub fn bulk(args: &Value) -> bool {
    let found = count(args);
    let expected = args["expected"].as_u64().unwrap_or_default();
    found >= MANY && found as u64 > expected.saturating_mul(2)
}

pub fn harm(args: &Value, home: Option<&str>) -> Harm {
    let guarded = named(args)
        .iter()
        .any(|path| harm::system_path(&path.to_string_lossy(), home));
    if guarded {
        Harm::System
    } else if kept(args).is_empty() {
        Harm::None
    } else {
        Harm::Lasting
    }
}

pub fn question(args: &Value) -> String {
    let paths = kept(args);
    let mut lines = vec![say!(
        "想定より多い {n} 個のファイルをごみ箱へ移します。",
        n = count(args)
    )];
    lines.extend(
        paths
            .iter()
            .take(SHOWN)
            .map(|path| path.display().to_string()),
    );
    if paths.len() > SHOWN {
        lines.push(say!("ほか {n} 件", n = paths.len() - SHOWN));
    }
    lines.join("\n")
}

pub fn recycle(path: &Path) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut bin = trash::TrashContext::default();
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        bin.set_delete_method(DeleteMethod::NsFileManager);
    }
    bin.delete(path).map_err(|e| e.to_string())
}

fn erase(path: &Path) -> Result<(), String> {
    let folder = std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
    let gone = if folder {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    gone.map_err(|e| e.to_string())
}

pub fn run(args: &Value, recycle: &dyn Fn(&Path) -> Result<(), String>) -> Result<String, String> {
    let paths = named(args);
    if paths.is_empty() {
        return Err(say!("paths が必要です").into());
    }
    let home = dirs::home_dir().map(|home| home.to_string_lossy().into_owned());
    if harm(args, home.as_deref()) == Harm::System {
        return Err(
            say!("OS のファイルと、ドライブやホーム全体は、削除も上書きもできません").into(),
        );
    }
    let missing: Vec<String> = paths
        .iter()
        .filter(|path| !path.is_absolute() || std::fs::symlink_metadata(path).is_err())
        .map(|path| path.display().to_string())
        .collect();
    if !missing.is_empty() {
        return Err(say!(
            "この PC に見つからないので、何も消していません。WSL の中のファイルはコマンドで消してください: {paths}",
            paths = missing.join(", ")
        ));
    }
    let (mut trashed, mut removed, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for path in &paths {
        let shown = path.display().to_string();
        let throwaway = temporary(path);
        let done = if throwaway {
            erase(path)
        } else {
            recycle(path)
        };
        match done {
            Ok(()) if throwaway => removed.push(shown),
            Ok(()) => trashed.push(shown),
            Err(e) => failed.push(format!("{shown}: {e}")),
        }
    }
    if !failed.is_empty() {
        return Err(say!(
            "ごみ箱へ移せませんでした。コマンドで消すと確認が出ます。\n{failed}\n移せたもの: {done}",
            failed = failed.join("\n"),
            done = trashed.into_iter().chain(removed).collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(json!({"trashed": trashed, "removed": removed}).to_string())
}

pub fn run_for_phone(
    args: &Value,
    recycle: &dyn Fn(&Path) -> Result<(), String>,
) -> Result<Value, String> {
    let home = dirs::home_dir().map(|home| home.to_string_lossy().into_owned());
    let guarded = harm(args, home.as_deref()) == Harm::System;
    if !guarded && args["confirmed"] != true && bulk(args) {
        return Ok(json!({"ask": question(args)}));
    }
    let done = run(args, recycle)?;
    serde_json::from_str(&done).map_err(|why| why.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn folder(name: &str, files: usize) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{name}-{}", malakt_core::new_id()));
        std::fs::create_dir_all(dir.join("k3v")).unwrap();
        for n in 0..files {
            std::fs::write(dir.join("k3v").join(n.to_string()), "q7x").unwrap();
        }
        dir
    }

    fn args(path: &Path) -> Value {
        json!({"paths": [path.to_string_lossy()]})
    }

    #[test]
    fn only_ten_or_more_files_far_beyond_the_expected_number_are_bulk() {
        for (files, expected, asks) in [
            (9, 0, false),
            (10, 0, true),
            (10, 4, true),
            (10, 5, false),
            (40, 40, false),
        ] {
            let dir = folder("q7xk2mvp", files);
            let asked = json!({"paths": [dir.to_string_lossy()], "expected": expected});
            assert_eq!(bulk(&asked), asks, "{files} {expected}");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_phone_is_asked_back_before_a_bulk_delete() {
        let dir = folder("q7xk2mvp", 10);
        let keep = |_: &Path| Ok(());
        let asked = |confirmed: bool| {
            let args = json!({"paths": [dir.to_string_lossy()], "confirmed": confirmed});
            run_for_phone(&args, &keep).unwrap()
        };
        assert!(asked(false)["ask"].is_string());
        assert!(asked(true)["trashed"].is_array());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_counts_the_files_inside_it() {
        let dir = folder("q7xk2mvp", 3);
        assert_eq!(count(&args(&dir)), 3);
        assert_eq!(harm(&args(&dir), None), Harm::Lasting);
        assert!(question(&args(&dir)).contains(&*dir.to_string_lossy()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ordinary_files_go_to_the_trash_and_temporary_ones_are_erased() {
        let dir = folder("q7xk2mvp", 1);
        let scratch = crate::stage::scratch().join(malakt_core::new_id());
        std::fs::create_dir_all(&scratch).unwrap();
        std::fs::write(scratch.join("k3v"), "q7x").unwrap();
        let asked = json!({"paths": [dir.to_string_lossy(), scratch.to_string_lossy()]});
        assert_eq!(count(&asked), 1);
        let moved = RefCell::new(Vec::new());
        let keep = |path: &Path| {
            moved.borrow_mut().push(path.to_owned());
            Ok(())
        };
        run(&asked, &keep).unwrap();
        assert_eq!(*moved.borrow(), std::slice::from_ref(&dir));
        assert!(!scratch.exists());
        assert_eq!(harm(&args(&scratch), None), Harm::None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_name_is_taken_with_its_spaces() {
        let asked = json!({"paths": ["/tmp/q7xk2mvp "]});
        assert_eq!(named(&asked), [PathBuf::from("/tmp/q7xk2mvp ")]);
    }

    #[test]
    fn nothing_is_moved_when_a_path_is_missing_or_belongs_to_the_system() {
        let never = |_: &Path| -> Result<(), String> { panic!() };
        let gone = std::env::temp_dir().join(malakt_core::new_id());
        assert!(run(&args(&gone), &never).is_err());
        assert!(run(&json!({"paths": ["/"]}), &never).is_err());
        assert!(run(&json!({"paths": ["~"]}), &never).is_err());
    }
}
