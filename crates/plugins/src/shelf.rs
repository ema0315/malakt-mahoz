use malakt_words::{mark, say};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use malakt_core::Store;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::discover::{
    default_dir, discover, folders, read_one, Discovery, Folder, Found, Source, ENV_DIRS, ORIGIN,
};
use crate::fetch::{safe_name, Fetched, Origin};
use crate::files;
use crate::manifest::{self, tool_name, Place};

pub const SETTING_APPROVED: &str = "plugins.approved";
const SETTING_FILES: &str = "plugins.files.";
pub const SETTING_DIRS: &str = "plugins.dirs";
pub const SETTING_DEFAULT: &str = "plugins.default";
pub const CHANGED: &str =
    mark!("有効にしたあとでファイルが変わりました。もう一度有効にするまで動きません");
pub const REWRITTEN: &str =
    mark!("保存したあとでファイルが書き換えられています。更新すると取得し直します");
pub const MOVED_ON: &str =
    mark!("警告を出したあとで、プラグインが変わりました。もう一度取得してください");
pub const SAME_ID: &str = mark!("同じ ID のプラグインが登録されています");

const NO_FOLDER: &str = mark!("プラグインのフォルダーを追加してください");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub hash: String,
    pub permissions: Vec<String>,
}

impl Approval {
    pub fn of(plugin: &Found) -> Self {
        let permissions = plugin.manifest.permissions.iter();
        Self {
            hash: plugin.hash.clone(),
            permissions: permissions.map(|p| p.code().to_owned()).collect(),
        }
    }

    pub fn fetched(fetched: &Fetched) -> Self {
        let permissions = fetched.manifest.permissions.iter();
        Self {
            hash: fetched.origin.hash.clone(),
            permissions: permissions.map(|p| p.code().to_owned()).collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Off,
    On,
    Changed,
}

impl State {
    pub fn code(self) -> &'static str {
        match self {
            State::Off => "off",
            State::On => "on",
            State::Changed => "changed",
        }
    }
}

#[derive(Debug, Clone)]
pub enum ShelfChange {
    Enable {
        hash: String,
    },
    Disable {
        hash: String,
    },
    Save {
        hash: String,
        settings: Value,
    },
    Remove {
        hash: String,
    },
    Add {
        id: String,
        files: Vec<(String, Vec<u8>)>,
    },
    Keep {
        fetched: Box<Fetched>,
        over: Option<String>,
    },
    AddFolder {
        path: PathBuf,
    },
    RemoveFolder {
        path: PathBuf,
    },
    DefaultFolder {
        on: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct OfferedTool {
    pub name: String,
    pub description: String,
    pub input: Value,
    pub writes: bool,
}

impl OfferedTool {
    pub fn mcp(&self) -> Value {
        json!({"name": self.name, "description": self.description, "inputSchema": self.input})
    }
}

#[derive(Debug, Clone, Default)]
pub struct Plugins {
    pub folders: Vec<Folder>,
    pub found: Discovery,
    pub approved: BTreeMap<String, Approval>,
    pub error: Option<String>,
}

impl Plugins {
    pub fn state(&self, plugin: &Found) -> State {
        match self.approved.get(&plugin.manifest.id) {
            _ if plugin.rewritten() => State::Changed,
            None => State::Off,
            Some(a) if a.hash == plugin.hash => State::On,
            Some(_) => State::Changed,
        }
    }

    pub fn plugin(&self, id: &str) -> Option<&Found> {
        self.found.plugins.iter().find(|p| p.manifest.id == id)
    }

    pub fn by_hash(&self, hash: &str) -> Result<&Found, String> {
        let mut plugins = self.found.plugins.iter();
        plugins
            .find(|plugin| plugin.hash == hash)
            .ok_or_else(|| say!("プラグインが見つかりません").to_owned())
    }

    pub fn active(&self) -> impl Iterator<Item = &Found> {
        let plugins = self.found.plugins.iter();
        plugins.filter(|p| self.state(p) == State::On)
    }

    pub fn approved_hash(&self, plugin: &Found) -> Result<String, String> {
        let name = &plugin.manifest.name;
        match self.state(plugin) {
            State::On => Ok(plugin.hash.clone()),
            State::Off => Err(say!("プラグイン「{name}」は無効です", name)),
            State::Changed => Err(say!("プラグイン「{name}」のファイルが、有効にしたあとで変わりました。設定の「プラグイン」でもう一度有効にしてください", name)),
        }
    }

    pub fn commands(&self, place: Place) -> Vec<(String, String, String)> {
        self.active()
            .flat_map(|p| {
                let commands = p.manifest.commands.iter().filter(move |c| c.on == place);
                commands.map(move |c| (p.manifest.id.clone(), c.id.clone(), c.title.clone()))
            })
            .collect()
    }

    pub fn tools(&self) -> Vec<OfferedTool> {
        self.active()
            .flat_map(|p| {
                let m = &p.manifest;
                m.tools.iter().map(move |t| OfferedTool {
                    name: tool_name(&m.id, &t.name),
                    description: format!("プラグイン「{}」のツール。{}", m.name, t.description),
                    input: t.input.clone(),
                    writes: m.changes_things(),
                })
            })
            .collect()
    }

    pub fn watches(&self) -> Vec<(String, String)> {
        self.active()
            .flat_map(|p| {
                let m = &p.manifest;
                m.watches.iter().map(move |w| {
                    let key = format!("{}/{}", m.id, w.id);
                    (key, format!("{}: {}", m.name, w.title))
                })
            })
            .collect()
    }

    pub fn watch(&self, key: &str) -> Result<(&Found, String), String> {
        let found = key.split_once('/').and_then(|(id, watch)| {
            let found = self.plugin(id)?;
            let mut watches = found.manifest.watches.iter();
            watches.find(|w| w.id == watch)?;
            Some((found, watch.to_owned()))
        });
        found.ok_or_else(|| say!("プラグインの定期実行 {key} がありません", key))
    }

    pub fn tool(&self, name: &str) -> Option<(&Found, String)> {
        let (id, tool) = manifest::split_tool_name(name)?;
        let found = self.plugin(id)?;
        let mut tools = found.manifest.tools.iter();
        let tool = tools.find(|t| t.name == tool)?;
        Some((found, tool.name.clone()))
    }

    pub fn tool_label(&self, name: &str) -> Option<String> {
        let (found, tool) = self.tool(name)?;
        Some(say!(
            "プラグイン「{name}」: {tool}",
            name = found.manifest.name,
            tool
        ))
    }

    pub fn shown_folders(&self) -> Vec<(Folder, bool)> {
        let used = self.folders.iter().any(|f| f.from == Source::Default);
        let unused = default_dir().filter(|_| !used).map(|path| Folder {
            path,
            from: Source::Default,
        });
        let unused = unused.into_iter().map(|folder| (folder, false));
        unused
            .chain(self.folders.iter().map(|folder| (folder.clone(), true)))
            .collect()
    }

    pub fn listed(&self, store: &Store) -> Value {
        let plugins = self.found.plugins.iter().map(|p| {
            let m = &p.manifest;
            let values = values(store, p).unwrap_or_else(|error| json!({"error": error}));
            json!({
                "id": m.id,
                "name": m.name,
                "version": m.version,
                "description": m.description,
                "dir": p.dir.display().to_string(),
                "state": self.state(p).code(),
                "permissions": m.permissions.iter().map(|p| p.code()).collect::<Vec<_>>(),
                "hosts": m.hosts,
                "commands": m.commands.iter().map(|c| json!({
                    "id": c.id, "title": c.title, "on": c.on.code(),
                })).collect::<Vec<_>>(),
                "settings": m.settings.iter().map(|s| json!({
                    "id": s.id,
                    "title": s.title,
                    "type": s.kind.code(),
                    "options": s.options,
                    "value": values.get(&s.id),
                })).collect::<Vec<_>>(),
                "fields": m.fields.iter().map(|f| json!({"id": f.id, "title": f.title})).collect::<Vec<_>>(),
                "columns": m.columns.iter().map(|c| json!({"id": c.id, "title": c.title})).collect::<Vec<_>>(),
                "languages": m.languages.iter().map(|l| json!({"id": l.id, "title": l.title})).collect::<Vec<_>>(),
                "tools": m.tools.iter().map(|t| tool_name(&m.id, &t.name)).collect::<Vec<_>>(),
                "watches": m.watches.iter().map(|w| json!({"id": format!("{}/{}", m.id, w.id), "title": w.title})).collect::<Vec<_>>(),
            })
        });
        json!({
            "plugins": plugins.collect::<Vec<_>>(),
            "folders": self.folders.iter().map(|f| json!({
                "path": f.path.display().to_string(), "from": f.from.code(),
            })).collect::<Vec<_>>(),
            "problems": self.found.problems.iter().map(|p| json!({
                "path": p.path.display().to_string(), "text": p.text,
            })).collect::<Vec<_>>(),
        })
    }

    pub fn opened(mut self) -> Result<Self, String> {
        match self.error.take() {
            Some(error) => Err(error),
            None => Ok(self),
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub use_default: bool,
    pub dirs: Vec<PathBuf>,
    pub approved: BTreeMap<String, Approval>,
}

pub fn read_settings(store: &Store) -> Result<Settings, String> {
    let saved = |key: &str| store.setting(key).map_err(|e| e.to_string());
    let use_default = saved(SETTING_DEFAULT)?.as_deref() != Some("off");
    let dirs = match saved(SETTING_DIRS)? {
        Some(text) => serde_json::from_str::<Vec<String>>(&text)
            .map_err(|e| say!("プラグインのフォルダーの設定を読めませんでした: {e}", e))?
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        None => Vec::new(),
    };
    let approved = match saved(SETTING_APPROVED)? {
        Some(text) => serde_json::from_str(&text)
            .map_err(|e| say!("プラグインの承認の設定を読めませんでした: {e}", e))?,
        None => BTreeMap::new(),
    };
    Ok(Settings {
        use_default,
        dirs,
        approved,
    })
}

pub fn files_key(id: &str) -> String {
    format!("{SETTING_FILES}{id}")
}

pub fn granted(store: &Store, id: &str) -> Result<Vec<PathBuf>, String> {
    let saved = store.setting(&files_key(id)).map_err(|e| e.to_string())?;
    let Some(saved) = saved else {
        return Ok(Vec::new());
    };
    serde_json::from_str(&saved)
        .map_err(|e| say!("読むことを許可したパスの設定を読めませんでした: {e}", e))
}

fn save_granted(store: &mut Store, id: &str, paths: &[PathBuf]) -> Result<(), String> {
    let text = serde_json::to_string(paths).map_err(|e| e.to_string())?;
    let value = (!paths.is_empty()).then_some(text.as_str());
    store
        .set_setting(&files_key(id), value)
        .map_err(|e| e.to_string())
}

pub fn grant(store: &mut Store, id: &str, chosen: &[PathBuf]) -> Result<(), String> {
    let mut paths = granted(store, id)?;
    for path in chosen {
        let real = files::canonical(path).map_err(|e| {
            say!(
                "ファイルを読めません（{path}）: {e}",
                path = path.display(),
                e
            )
        })?;
        if !paths.contains(&real) {
            paths.push(real);
        }
    }
    save_granted(store, id, &paths)
}

pub fn revoke(store: &mut Store, id: &str, path: &Path) -> Result<(), String> {
    let mut paths = granted(store, id)?;
    paths.retain(|kept| kept != path);
    save_granted(store, id, &paths)
}

fn with_grants(store: &Store, mut plugins: Plugins) -> Plugins {
    for plugin in &mut plugins.found.plugins {
        match granted(store, &plugin.manifest.id) {
            Ok(paths) => plugin.granted = paths,
            Err(error) => plugins.error = Some(error),
        }
    }
    plugins
}

pub fn load(store: &Store) -> Plugins {
    with_grants(
        store,
        with_settings(read_settings(store), Vec::new(), roots),
    )
}

pub fn roots(settings: &Settings) -> Vec<Folder> {
    let env = std::env::var_os(ENV_DIRS);
    folders(settings.use_default, &settings.dirs, env.as_deref())
}

pub fn load_own(store: &Store, dir: Option<PathBuf>, bundled: Vec<Found>) -> Plugins {
    let own = dir.map(|path| Folder {
        path,
        from: Source::Default,
    });
    let plugins = with_settings(read_settings(store), bundled, |_| own.into_iter().collect());
    with_grants(store, plugins)
}

fn with_settings(
    settings: Result<Settings, String>,
    mut plugins: Vec<Found>,
    folders: impl FnOnce(&Settings) -> Vec<Folder>,
) -> Plugins {
    let settings = match settings {
        Ok(settings) => settings,
        Err(error) => {
            return Plugins {
                error: Some(error),
                ..Default::default()
            }
        }
    };
    let folders = folders(&settings);
    let mut found = discover(&folders);
    for plugin in std::mem::take(&mut found.plugins) {
        let id = &plugin.manifest.id;
        if let Some(first) = plugins.iter_mut().find(|p| p.manifest.id == *id) {
            first.shadowed.push(plugin.dir);
            continue;
        }
        plugins.push(plugin);
    }
    found.plugins = plugins;
    Plugins {
        folders,
        found,
        approved: settings.approved,
        error: None,
    }
}

pub fn save_dirs(store: &mut Store, dirs: &[PathBuf]) -> malakt_core::Result<()> {
    let list: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
    let text =
        serde_json::to_string(&list).map_err(|e| malakt_core::Error::Invalid(e.to_string()))?;
    store.set_setting(SETTING_DIRS, (!list.is_empty()).then_some(text.as_str()))
}

pub fn save_approved(
    store: &mut Store,
    approved: &BTreeMap<String, Approval>,
) -> malakt_core::Result<()> {
    let before = read_settings(store)
        .map_err(malakt_core::Error::Invalid)?
        .approved;
    for id in before.keys().filter(|id| !approved.contains_key(*id)) {
        store.forget_plugin_events(id)?;
    }
    for (id, approval) in approved {
        if before.get(id) != Some(approval) {
            store.start_plugin_events(id)?;
        }
    }
    let text =
        serde_json::to_string(approved).map_err(|e| malakt_core::Error::Invalid(e.to_string()))?;
    store.set_setting(
        SETTING_APPROVED,
        (!approved.is_empty()).then_some(text.as_str()),
    )
}

pub fn values_key(id: &str) -> String {
    format!("plugins.values.{id}")
}

pub fn saved_values(store: &Store, id: &str) -> Result<Value, String> {
    match store.setting(&values_key(id)).map_err(|e| e.to_string())? {
        None => Ok(json!({})),
        Some(text) => serde_json::from_str::<Value>(&text)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| say!("プラグイン {id} の設定の値を読めませんでした", id)),
    }
}

pub fn values(store: &Store, plugin: &Found) -> Result<Value, String> {
    let m = &plugin.manifest;
    Ok(m.values(&saved_values(store, &m.id)?))
}

pub fn set_value(store: &mut Store, plugin: &Found, key: &str, value: Value) -> Result<(), String> {
    let m = &plugin.manifest;
    let setting = m.settings.iter().find(|s| s.id == key).ok_or_else(|| {
        say!(
            "プラグイン「{name}」に設定 {key} はありません",
            name = m.name,
            key
        )
    })?;
    setting.check(&value)?;
    let mut saved = saved_values(store, &m.id)?;
    if saved.get(key) == Some(&value) {
        return Ok(());
    }
    saved[key] = value;
    store
        .set_setting(&values_key(&m.id), Some(&saved.to_string()))
        .map_err(|e| e.to_string())
}

fn place(plugins: &Plugins, id: &str, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    if plugins.plugin(id).is_some() {
        return Err(malakt_words::tell(SAME_ID).into());
    }
    let dir = vacant(plugins, id)?;
    let write = |at: PathBuf, data: &[u8]| {
        std::fs::create_dir_all(at.parent().unwrap_or(&dir))?;
        std::fs::write(at, data)
    };
    for (name, data) in files.iter().rev() {
        write(dir.join(name), data).map_err(|e| {
            say!(
                "{path} に書き込めませんでした: {e}",
                path = dir.display(),
                e
            )
        })?;
    }
    Ok(())
}

fn vacant(plugins: &Plugins, id: &str) -> Result<PathBuf, String> {
    let own = |from: Source| plugins.folders.iter().find(move |f| f.from == from);
    let folder = own(Source::Default).or_else(|| own(Source::Setting));
    let dir = folder.ok_or(malakt_words::tell(NO_FOLDER))?.path.join(id);
    if dir.exists() {
        return Err(say!("{path} はもうあります", path = dir.display()));
    }
    Ok(dir)
}

fn take_away(found: &Found) -> Result<(), String> {
    if found.bundled.is_some() {
        return Err(say!("同梱のプラグインは削除できません").into());
    }
    let mut files: Vec<PathBuf> = found.files.iter().map(|f| found.dir.join(f)).collect();
    if let Some(origin) = &found.origin {
        let left = origin.left.iter().filter(|name| safe_name(name).is_ok());
        let left = left.map(|name| found.dir.join(name));
        let left = left.filter(|at| at.symlink_metadata().is_ok() && !files.contains(at));
        files.extend(left.collect::<Vec<_>>());
        files.push(found.dir.join(ORIGIN));
    }
    remove_files(&found.dir, files)
}

fn remove_files(dir: &Path, files: Vec<PathBuf>) -> Result<(), String> {
    for file in &files {
        std::fs::remove_file(file).map_err(|e| {
            say!(
                "{path} を削除できませんでした: {e}",
                path = file.display(),
                e
            )
        })?;
    }
    for file in files {
        let mut at: &Path = &file;
        while let Some(parent) = at.parent().filter(|p| p.starts_with(dir)) {
            if std::fs::remove_dir(parent).is_err() {
                break;
            }
            at = parent;
        }
    }
    Ok(())
}

pub fn renewed<'a>(plugins: &'a Plugins, fetched: &Fetched) -> Result<Option<&'a Found>, String> {
    let Some(found) = plugins.plugin(&fetched.manifest.id) else {
        return Ok(None);
    };
    match &found.origin {
        Some(origin) if origin.same_place(&fetched.origin) => Ok(Some(found)),
        _ => Err(malakt_words::tell(SAME_ID).into()),
    }
}

pub fn over(plugins: &Plugins, asked: &str, fetched: &Fetched) -> Result<Option<String>, String> {
    let id = &fetched.manifest.id;
    if !asked.is_empty() && id != asked {
        return Err(say!("取得したプラグインの ID が違います: {id}", id));
    }
    Ok(renewed(plugins, fetched)?.map(|old| old.hash.clone()))
}

fn keep(plugins: &Plugins, fetched: &Fetched, over: Option<&str>) -> Result<(), String> {
    let id = &fetched.manifest.id;
    safe_name(id)?;
    for (name, _) in &fetched.files {
        safe_name(name)?;
    }
    let old = renewed(plugins, fetched)?;
    let now = old.map(|found| read_one(&found.dir)).transpose()?;
    if now.map(|now| now.hash).as_deref() != over {
        return Err(malakt_words::tell(MOVED_ON).into());
    }
    let dir = match old {
        Some(found) => found.dir.clone(),
        None => vacant(plugins, id)?,
    };
    let mut left: Vec<String> = Vec::new();
    for name in old.into_iter().flat_map(|found| {
        let earlier = found.origin.iter().flat_map(|origin| &origin.left);
        found.files.iter().chain(earlier)
    }) {
        if !left.contains(name) && !fetched.files.iter().any(|(new, _)| new == name) {
            left.push(name.clone());
        }
    }
    let origin = Origin {
        left,
        ..fetched.origin.clone()
    };
    let origin = serde_json::to_vec_pretty(&origin).map_err(|e| e.to_string())?;
    let origin = (ORIGIN.to_owned(), origin);
    let unwritten = |e: std::io::Error| {
        say!(
            "{path} に書き込めませんでした: {e}",
            path = dir.display(),
            e
        )
    };
    let mut staged = Vec::new();
    for (name, data) in fetched.files.iter().chain([&origin]) {
        let to = dir.join(name);
        let mut parent = dir.clone();
        std::fs::create_dir_all(&parent).map_err(unwritten)?;
        for part in Path::new(name).parent().into_iter().flatten() {
            parent.push(part);
            if parent.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
                return Err(say!("リンクを経由したファイルは使えません").into());
            }
            std::fs::create_dir_all(&parent).map_err(unwritten)?;
        }
        let from = parent.join(format!(".{}.new", staged.len()));
        if from.symlink_metadata().is_ok() {
            std::fs::remove_file(&from).map_err(unwritten)?;
        }
        std::fs::write(&from, data).map_err(unwritten)?;
        staged.push((from, to));
    }
    for (from, to) in staged {
        std::fs::rename(from, to).map_err(unwritten)?;
    }
    Ok(())
}

pub fn change(store: &mut Store, plugins: &Plugins, change: ShelfChange) -> Result<(), String> {
    let mut approved = plugins.approved.clone();
    let mut dirs = read_settings(store)?.dirs;
    let saved = match change {
        ShelfChange::Enable { hash } => {
            let found = plugins.by_hash(&hash)?;
            if found.rewritten() {
                return Err(malakt_words::tell(REWRITTEN).into());
            }
            approved.insert(found.manifest.id.clone(), Approval::of(found));
            save_approved(store, &approved)
        }
        ShelfChange::Disable { hash } => {
            approved.remove(&plugins.by_hash(&hash)?.manifest.id);
            save_approved(store, &approved)
        }
        ShelfChange::Save { hash, settings } => {
            let key = values_key(&plugins.by_hash(&hash)?.manifest.id);
            store.set_setting(&key, Some(&settings.to_string()))
        }
        ShelfChange::Remove { hash } => {
            let found = plugins.by_hash(&hash)?;
            take_away(found)?;
            approved.remove(&found.manifest.id);
            save_granted(store, &found.manifest.id, &[])?;
            store
                .set_setting(&values_key(&found.manifest.id), None)
                .and_then(|()| save_approved(store, &approved))
        }
        ShelfChange::Add { id, files } => return place(plugins, &id, &files),
        ShelfChange::Keep { fetched, over } => {
            keep(plugins, &fetched, over.as_deref())?;
            let id = &fetched.manifest.id;
            let on = plugins.plugin(id).map(|p| plugins.state(p)) == Some(State::On);
            if !on {
                return Ok(());
            }
            approved.insert(id.clone(), Approval::fetched(&fetched));
            save_approved(store, &approved)
        }
        ShelfChange::AddFolder { path } => {
            if !path.is_absolute() || !path.is_dir() {
                return Err(say!("PC のフォルダーの絶対パスを入力してください").into());
            }
            if !dirs.contains(&path) {
                dirs.push(path);
            }
            save_dirs(store, &dirs)
        }
        ShelfChange::RemoveFolder { path } => {
            dirs.retain(|dir| *dir != path);
            save_dirs(store, &dirs)
        }
        ShelfChange::DefaultFolder { on } => {
            store.set_setting(SETTING_DEFAULT, (!on).then_some("off"))
        }
    };
    saved.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOML: &str = r#"
id = "q7xk2mvp"
name = "t4hz9w"
version = "1"
api = 1
permissions = ["read"]
[[commands]]
id = "k3vn8rtc"
title = "h3nd8wzr"
on = "task"
[[tools]]
name = "n4rj9w"
description = "w2hd5qpe"
[tools.input]
type = "object"
[tools.input.properties]
"#;

    fn shelf(store: &Store, dir: &Path) -> Plugins {
        let bundled = Found::bundled(&TOML.replace("q7xk2mvp", "c6wj3n"), b"\0asm").unwrap();
        load_own(store, Some(dir.join("plugins")), vec![bundled])
    }

    fn files() -> Vec<(String, Vec<u8>)> {
        let wasm = (manifest::DEFAULT_WASM.to_owned(), b"\0asm".to_vec());
        vec![(manifest::FILE.to_owned(), TOML.into()), wasm]
    }

    #[test]
    fn a_plugin_is_added_enabled_changed_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let id = "q7xk2mvp".to_owned();
        let add = || ShelfChange::Add {
            id: id.clone(),
            files: files(),
        };
        let now = shelf(&store, dir.path());
        change(&mut store, &now, add()).unwrap();
        let now = shelf(&store, dir.path());
        assert_eq!(change(&mut store, &now, add()).unwrap_err(), SAME_ID);
        let found = now.plugin(&id).unwrap();
        let hash = found.hash.clone();
        assert_eq!(now.state(found), State::Off);
        assert!(now.approved_hash(found).is_err());
        assert!(now.tools().is_empty() && now.commands(Place::Task).is_empty());
        change(&mut store, &now, ShelfChange::Enable { hash: hash.clone() }).unwrap();
        let now = shelf(&store, dir.path());
        let found = now.plugin(&id).unwrap();
        assert_eq!(now.approved_hash(found).unwrap(), hash);
        assert_eq!(found.code(&hash).unwrap(), b"\0asm");
        assert_eq!(now.commands(Place::Task).len(), 1);
        assert!(now.commands(Place::Workspace).is_empty());
        let tool = &now.tools()[0];
        assert_eq!(tool.name, "q7xk2mvp__n4rj9w");
        assert_eq!(tool.description, "プラグイン「t4hz9w」のツール。w2hd5qpe");
        assert!(!tool.writes);
        assert_eq!(
            now.tool_label(&tool.name).as_deref(),
            Some("プラグイン「t4hz9w」: n4rj9w")
        );
        std::fs::write(found.wasm_path(), b"\0asm2").unwrap();
        assert!(found.code(&hash).is_err());
        let now = shelf(&store, dir.path());
        let found = now.plugin(&id).unwrap();
        assert_eq!(now.state(found), State::Changed);
        assert_eq!(now.listed(&store)["plugins"][1]["state"], "changed");
        let hash = found.hash.clone();
        change(&mut store, &now, ShelfChange::Remove { hash }).unwrap();
        assert!(!found.dir.exists());
        let now = shelf(&store, dir.path());
        assert!(now.plugin(&id).is_none() && now.approved.is_empty());
    }

    #[test]
    fn allowed_paths_are_kept_per_plugin_until_taken_back_or_removed() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let id = "q7xk2mvp".to_owned();
        let now = shelf(&store, dir.path());
        let add = ShelfChange::Add {
            id: id.clone(),
            files: files(),
        };
        change(&mut store, &now, add).unwrap();
        let root = files::canonical(dir.path()).unwrap();
        let file = root.join("h3nd8wzr");
        std::fs::write(&file, "").unwrap();
        grant(&mut store, &id, std::slice::from_ref(&file)).unwrap();
        grant(&mut store, &id, &[root.clone(), file.clone()]).unwrap();
        let now = shelf(&store, dir.path());
        assert_eq!(
            now.plugin(&id).unwrap().granted,
            [file.clone(), root.clone()]
        );
        assert!(now.plugin("c6wj3n").unwrap().granted.is_empty());
        revoke(&mut store, &id, &root).unwrap();
        assert_eq!(granted(&store, &id).unwrap(), [file]);
        assert!(grant(&mut store, &id, &[root.join("t4hz9w")]).is_err());
        let hash = now.plugin(&id).unwrap().hash.clone();
        let now = shelf(&store, dir.path());
        change(&mut store, &now, ShelfChange::Remove { hash }).unwrap();
        assert!(granted(&store, &id).unwrap().is_empty());
    }

    const WASM: &str = "wasm_base64 = \"AGFzbQ==\"\n";

    fn fetched(url: &str, body: &str) -> Fetched {
        let send = |_: &url::Url, _: &str, _: u64| {
            Ok(crate::Reply {
                status: 200,
                body: body.into(),
                ..Default::default()
            })
        };
        crate::fetch(&send, url, "").unwrap()
    }

    fn kept(now: &Plugins, fetched: Fetched) -> ShelfChange {
        let old = now.plugin(&fetched.manifest.id);
        ShelfChange::Keep {
            over: old.map(|found| found.hash.clone()),
            fetched: Box::new(fetched),
        }
    }

    #[test]
    fn a_plugin_changed_after_the_warning_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let at = |version: &str| {
            let body = format!("{WASM}{TOML}").replace("version = \"1\"", version);
            fetched("https://q7xk2mvp.example/w5c8hz.toml", &body)
        };
        let now = shelf(&store, dir.path());
        let new = kept(&now, at("version = \"1\""));
        change(&mut store, &now, kept(&now, at("version = \"1\""))).unwrap();
        let warned = shelf(&store, dir.path());
        assert_eq!(change(&mut store, &warned, new).unwrap_err(), MOVED_ON);
        change(&mut store, &warned, kept(&warned, at("version = \"3\""))).unwrap();
        let second = || kept(&warned, at("version = \"2\""));
        assert_eq!(change(&mut store, &warned, second()).unwrap_err(), MOVED_ON);
        let now = shelf(&store, dir.path());
        assert_eq!(change(&mut store, &now, second()).unwrap_err(), MOVED_ON);
        let found = now.plugin("q7xk2mvp").unwrap();
        assert_eq!(found.manifest.version, "3");
        let hash = found.hash.clone();
        change(&mut store, &now, ShelfChange::Remove { hash }).unwrap();
        let now = shelf(&store, dir.path());
        assert_eq!(change(&mut store, &now, second()).unwrap_err(), MOVED_ON);
    }

    #[test]
    fn a_plugin_from_the_net_is_kept_off_and_renewed_only_from_the_same_place() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let url = "https://q7xk2mvp.example/w5c8hz.toml";
        let keep = |store: &mut Store, fetched: Fetched| {
            let now = shelf(store, dir.path());
            change(store, &now, kept(&now, fetched))
        };
        let first = format!("{WASM}{TOML}");
        keep(&mut store, fetched(url, &first)).unwrap();
        let now = shelf(&store, dir.path());
        let found = now.plugin("q7xk2mvp").unwrap();
        assert_eq!(now.state(found), State::Off);
        assert_eq!(found.origin.as_ref().unwrap().url, url);
        let mut names: Vec<_> = std::fs::read_dir(&found.dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, [manifest::FILE, ORIGIN]);

        let hash = found.hash.clone();
        change(&mut store, &now, ShelfChange::Enable { hash: hash.clone() }).unwrap();
        assert_eq!(found.code(&hash).unwrap(), b"\0asm");
        let same = fetched(url, &first);
        assert_eq!(over(&now, "q7xk2mvp", &same), Ok(Some(hash.clone())));
        assert!(over(&now, "k3vn8rtc", &same).is_err());
        let next = first
            .replace("version = \"1\"", "version = \"2\"")
            .replace("[\"read\"]", "[\"read\", \"write\"]");
        keep(&mut store, fetched(url, &next)).unwrap();
        let now = shelf(&store, dir.path());
        let found = now.plugin("q7xk2mvp").unwrap();
        assert_eq!(found.manifest.version, "2");
        assert_eq!(now.state(found), State::On);
        assert_eq!(now.approved["q7xk2mvp"].permissions, ["read", "write"]);
        let other = fetched("https://k3vn8rtc.example/w5c8hz.toml", &first);
        assert_eq!(keep(&mut store, other).unwrap_err(), SAME_ID);

        let hash = found.hash.clone();
        change(&mut store, &now, ShelfChange::Remove { hash }).unwrap();
        assert!(!found.dir.exists());
    }

    #[test]
    fn a_kept_file_written_by_another_hand_is_not_enabled_until_it_is_fetched_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let body = format!("{WASM}{TOML}");
        let keep =
            |now: &Plugins| kept(now, fetched("https://q7xk2mvp.example/w5c8hz.toml", &body));
        let now = shelf(&store, dir.path());
        change(&mut store, &now, keep(&now)).unwrap();
        let file = dir.path().join("plugins/q7xk2mvp").join(manifest::FILE);
        std::fs::write(&file, body.replace("AGFzbQ==", "AGFzbTI=")).unwrap();
        let now = shelf(&store, dir.path());
        let found = now.plugin("q7xk2mvp").unwrap();
        assert_eq!(now.state(found), State::Changed);
        let hash = found.hash.clone();
        let refused = change(&mut store, &now, ShelfChange::Enable { hash });
        assert_eq!(refused.unwrap_err(), REWRITTEN);
        change(&mut store, &now, keep(&now)).unwrap();
        let now = shelf(&store, dir.path());
        assert_eq!(now.state(now.plugin("q7xk2mvp").unwrap()), State::Off);
    }

    #[test]
    fn files_an_update_no_longer_uses_stay_until_the_plugin_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let url = "https://q7xk2mvp.example/w5c8hz.toml";
        let mut first = fetched(url, &format!("{WASM}{TOML}"));
        let toml = format!("wasm = \"n4/k9.wasm\"\n{TOML}");
        first.origin.hash = crate::discover::hash(toml.as_bytes(), b"\0asm");
        first.files = vec![
            (manifest::FILE.to_owned(), toml.into()),
            ("n4/k9.wasm".to_owned(), b"\0asm".to_vec()),
        ];
        let now = shelf(&store, dir.path());
        change(&mut store, &now, kept(&now, first.clone())).unwrap();
        let now = shelf(&store, dir.path());
        let found = now.plugin("q7xk2mvp").unwrap();
        assert!(!found.rewritten() && found.dir.join("n4/k9.wasm").is_file());
        let one = fetched(url, &format!("{WASM}{TOML}"));
        change(&mut store, &now, kept(&now, one.clone())).unwrap();
        let now = shelf(&store, dir.path());
        change(&mut store, &now, kept(&now, one)).unwrap();
        assert!(found.dir.join("n4/k9.wasm").is_file());
        first.files[1].0 = "../k9.wasm".to_owned();
        let now = shelf(&store, dir.path());
        assert!(change(&mut store, &now, kept(&now, first)).is_err());
        assert!(!dir.path().join("plugins/k9.wasm").exists());
        let hash = now.plugin("q7xk2mvp").unwrap().hash.clone();
        change(&mut store, &now, ShelfChange::Remove { hash }).unwrap();
        assert!(!found.dir.exists());
    }

    #[test]
    fn a_bundled_plugin_runs_when_enabled_and_stays() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let hash = || crate::discover::BUNDLED.to_owned();
        let now = shelf(&store, dir.path());
        change(&mut store, &now, ShelfChange::Enable { hash: hash() }).unwrap();
        let now = shelf(&store, dir.path());
        assert_eq!(now.active().count(), 1);
        assert!(now.active().next().unwrap().code(&hash()).is_ok());
        assert!(change(&mut store, &now, ShelfChange::Remove { hash: hash() }).is_err());
        change(&mut store, &now, ShelfChange::Disable { hash: hash() }).unwrap();
        assert_eq!(shelf(&store, dir.path()).active().count(), 0);
    }

    #[test]
    fn removing_a_pack_removes_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let toml = "id = \"w5c8hz\"\nname = \"t4hz9w\"\nversion = \"1\"\napi = 1\n[[sounds]]\nid = \"n4rj9w\"\ntitle = \"k92cvb\"\nfile = \"n4rj9w.wav\"\n";
        let files = vec![
            (manifest::FILE.to_owned(), toml.into()),
            ("n4rj9w.wav".to_owned(), b"k3vn8rtc".to_vec()),
        ];
        let id = "w5c8hz".to_owned();
        let now = shelf(&store, dir.path());
        change(&mut store, &now, ShelfChange::Add { id, files }).unwrap();
        let now = shelf(&store, dir.path());
        let found = now.plugin("w5c8hz").unwrap();
        let hash = found.hash.clone();
        change(&mut store, &now, ShelfChange::Remove { hash }).unwrap();
        assert!(!found.dir.exists());
    }

    #[test]
    fn removing_a_folder_keeps_the_other_folders() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let removed = dir.path().join("k3vn8rtc");
        let kept = dir.path().join("h3nd8wzr");
        for path in [&removed, &kept] {
            std::fs::create_dir(path).unwrap();
            let now = shelf(&store, dir.path());
            let path = path.clone();
            change(&mut store, &now, ShelfChange::AddFolder { path }).unwrap();
        }
        let now = shelf(&store, dir.path());
        change(
            &mut store,
            &now,
            ShelfChange::RemoveFolder { path: removed },
        )
        .unwrap();
        assert_eq!(read_settings(&store).unwrap().dirs, [kept]);
    }

    #[test]
    fn settings_are_read_back() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(
            read_settings(&store).unwrap(),
            Settings {
                use_default: true,
                ..Default::default()
            }
        );
        let mut approved = BTreeMap::new();
        approved.insert(
            "a".to_owned(),
            Approval {
                hash: "h".into(),
                permissions: vec!["read".into()],
            },
        );
        save_approved(&mut store, &approved).unwrap();
        save_dirs(&mut store, &[PathBuf::from("/p"), PathBuf::from("/憶して")]).unwrap();
        store.set_setting(SETTING_DEFAULT, Some("off")).unwrap();
        let read = read_settings(&store).unwrap();
        assert!(!read.use_default);
        assert_eq!(read.dirs, [PathBuf::from("/p"), PathBuf::from("/憶して")]);
        assert_eq!(read.approved, approved);
        save_dirs(&mut store, &[]).unwrap();
        save_approved(&mut store, &BTreeMap::new()).unwrap();
        assert_eq!(store.setting(SETTING_DIRS).unwrap(), None);
        assert_eq!(store.setting(SETTING_APPROVED).unwrap(), None);
        store.set_setting(SETTING_DIRS, Some("{")).unwrap();
        assert!(read_settings(&store).unwrap_err().contains("フォルダー"));
    }
}
