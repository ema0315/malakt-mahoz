use std::path::{Path, PathBuf};

use malakt_core::Store;
use malakt_mobile::plugins::{Shelf, ShelfChange, Shelved};
use malakt_plugins::{Found, Permission, Source, EXPORT, EXPORT_COLUMN, EXPORT_FIELD, EXPORT_TOOL};
use serde_json::{json, Value};

use crate::plugin_views::{values, values_key};
use crate::plugins::{
    approval, load, read_settings, run_in, save_approved, save_dirs, source_code, Plugins, State,
    SETTING_DEFAULT,
};

const NO_FOLDER: &str = "プラグインのフォルダーを追加してください";
const SAME_ID: &str = "同じ ID のプラグインが登録されています";

fn opened(store: &Store) -> Result<Plugins, String> {
    let mut plugins = load(store);
    match plugins.error.take() {
        Some(error) => Err(error),
        None => Ok(plugins),
    }
}

fn of<'a>(plugins: &'a Plugins, hash: &str) -> Result<&'a Found, String> {
    let mut found = plugins.found.plugins.iter();
    found
        .find(|plugin| plugin.hash == hash)
        .ok_or_else(|| "プラグインが見つかりません".to_owned())
}

pub(super) fn shelf(store: &Store) -> Result<Shelf, String> {
    let plugins = opened(store)?;
    let mut problems: Vec<String> = Vec::new();
    for problem in &plugins.found.problems {
        problems.push(format!("{}: {}", problem.path.display(), problem.text));
    }
    let mut shelved = Vec::new();
    for found in &plugins.found.plugins {
        let read = std::fs::read_to_string(found.dir.join(malakt_plugins::manifest::FILE));
        match read {
            Ok(toml) => shelved.push(Shelved {
                hash: found.hash.clone(),
                toml,
                assets: found
                    .assets
                    .iter()
                    .map(|(name, data)| (name.clone(), data.to_vec()))
                    .collect(),
                enabled: plugins.state(found) == State::On,
                changed: plugins.state(found) == State::Changed,
                settings: values(store, found)?,
            }),
            Err(error) => problems.push(format!("{}: {error}", found.dir.display())),
        }
    }
    let mut folders: Vec<Value> = Vec::new();
    let used = plugins.folders.iter().any(|f| f.from == Source::Default);
    if let Some(path) = malakt_plugins::default_dir().filter(|_| !used) {
        folders.push(json!({"path": path, "from": "default", "on": false}));
    }
    for folder in &plugins.folders {
        folders.push(json!({
            "path": folder.path, "from": source_code(folder.from), "on": true,
        }));
    }
    Ok(Shelf {
        plugins: shelved,
        folders: json!(folders),
        problems,
    })
}

fn place(plugins: &Plugins, id: &str, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    if plugins.plugin(id).is_some() {
        return Err(SAME_ID.into());
    }
    let own = |from: Source| plugins.folders.iter().find(move |f| f.from == from);
    let folder = own(Source::Default).or_else(|| own(Source::Setting));
    let dir = folder.ok_or(NO_FOLDER)?.path.join(id);
    if dir.exists() {
        return Err(format!("{} はもうあります", dir.display()));
    }
    let write = |at: PathBuf, data: &[u8]| {
        std::fs::create_dir_all(at.parent().unwrap_or(&dir))?;
        std::fs::write(at, data)
    };
    for (name, data) in files.iter().rev() {
        write(dir.join(name), data)
            .map_err(|e| format!("{} に書き込めませんでした: {e}", dir.display()))?;
    }
    Ok(())
}

fn take_away(found: &Found) -> Result<(), String> {
    let files = [
        found.dir.join(malakt_plugins::manifest::FILE),
        found.wasm_path(),
    ];
    for file in files {
        std::fs::remove_file(&file)
            .map_err(|e| format!("{} を削除できませんでした: {e}", file.display()))?;
    }
    let mut at = found.wasm_path();
    while at.pop() && at.starts_with(&found.dir) {
        if std::fs::remove_dir(&at).is_err() {
            break;
        }
    }
    Ok(())
}

pub(super) fn change(store: &mut Store, change: ShelfChange) -> Result<(), String> {
    let plugins = opened(store)?;
    let mut approved = plugins.approved.clone();
    let mut dirs = read_settings(store)?.dirs;
    let saved = match change {
        ShelfChange::Enable { hash } => {
            let found = of(&plugins, &hash)?;
            approved.insert(found.manifest.id.clone(), approval(found));
            save_approved(store, &approved)
        }
        ShelfChange::Disable { hash } => {
            approved.remove(&of(&plugins, &hash)?.manifest.id);
            save_approved(store, &approved)
        }
        ShelfChange::Save { hash, settings } => {
            let key = values_key(&of(&plugins, &hash)?.manifest.id);
            store.set_setting(&key, Some(&settings.to_string()))
        }
        ShelfChange::Remove { hash } => {
            let found = of(&plugins, &hash)?;
            take_away(found)?;
            approved.remove(&found.manifest.id);
            store
                .set_setting(&values_key(&found.manifest.id), None)
                .and_then(|()| save_approved(store, &approved))
        }
        ShelfChange::Add { id, files } => return place(&plugins, &id, &files),
        ShelfChange::AddFolder { path } => {
            let path = malakt_ai::tools::expand_dir(&path);
            if !path.is_absolute() || !path.is_dir() {
                return Err("PC のフォルダーの絶対パスを入力してください".into());
            }
            if !dirs.contains(&path) {
                dirs.push(path);
            }
            save_dirs(store, &dirs)
        }
        ShelfChange::RemoveFolder { path } => {
            dirs.retain(|dir| dir != Path::new(&path));
            save_dirs(store, &dirs)
        }
        ShelfChange::DefaultFolder { on } => {
            store.set_setting(SETTING_DEFAULT, (!on).then_some("off"))
        }
    };
    saved.map_err(|e| e.to_string())
}

pub(super) fn run(
    store: &mut Store,
    hash: &str,
    export: &str,
    input: &Value,
) -> Result<String, String> {
    let plugins = opened(store)?;
    let found = of(&plugins, hash)?;
    let mut permissions = found.manifest.permissions.clone();
    let export = match export {
        "field" => EXPORT_FIELD,
        "column" => EXPORT_COLUMN,
        "tool" => EXPORT_TOOL,
        _ => EXPORT,
    };
    if [EXPORT_FIELD, EXPORT_COLUMN].contains(&export) {
        permissions.retain(|p| *p == Permission::Read);
    }
    run_in(store, found, hash, export, input, &permissions)
}
