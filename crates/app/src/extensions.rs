use malakt_words::say;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use malakt_core::Store;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::render::app_icon;

pub const SETTING: &str = "browser.extensions";

const SCHEME: &str = "chrome-extension://";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub dir: PathBuf,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
}

pub fn saved(store: &Store) -> Result<Vec<Entry>, String> {
    let Some(text) = store
        .setting(SETTING)
        .map_err(|e| say!("拡張機能の一覧を読めませんでした: {e}", e))?
    else {
        return Ok(Vec::new());
    };
    serde_json::from_str(&text).map_err(|e| say!("拡張機能の一覧を読めませんでした: {e}", e))
}

pub fn save(store: &mut Store, entries: &[Entry]) -> Result<(), String> {
    let text = serde_json::to_string(entries).map_err(|e| e.to_string())?;
    store
        .set_setting(SETTING, (!entries.is_empty()).then_some(text.as_str()))
        .map_err(|e| say!("拡張機能の一覧を保存できませんでした: {e}", e))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub version: Vec<u32>,
    pub popup: Option<String>,
    pub options: Option<String>,
    pub keyed: bool,
}

impl Manifest {
    pub fn page(&self) -> Option<&str> {
        self.popup.as_deref().or(self.options.as_deref())
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        say!(
            "「{path}」を読めませんでした: {e}",
            path = path.display(),
            e
        )
    })?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| {
        say!(
            "「{path}」を読めませんでした: {e}",
            path = path.display(),
            e
        )
    })
}

fn message(dir: &Path, default_locale: Option<&str>, key: &str) -> Option<String> {
    ["ja", "ja_JP"]
        .into_iter()
        .chain(default_locale)
        .find_map(|locale| {
            let path = dir.join("_locales").join(locale).join("messages.json");
            let messages = read_json(&path).ok()?;
            messages
                .as_object()?
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(key))
                .and_then(|(_, value)| value.get("message")?.as_str().map(str::to_owned))
        })
}

fn text_of(dir: &Path, default_locale: Option<&str>, value: &str) -> String {
    value
        .strip_prefix("__MSG_")
        .and_then(|rest| rest.strip_suffix("__"))
        .and_then(|key| message(dir, default_locale, key))
        .unwrap_or_else(|| value.to_owned())
}

pub fn version_of(text: &str) -> Vec<u32> {
    text.split('.')
        .map(|part| part.trim().parse().unwrap_or(0))
        .collect()
}

pub fn manifest(dir: &Path) -> Result<Manifest, String> {
    let json = read_json(&dir.join("manifest.json"))?;
    let locale = json.get("default_locale").and_then(Value::as_str);
    let field = |path: &[&str]| {
        path.iter()
            .try_fold(&json, |at, key| at.get(key))
            .and_then(Value::as_str)
            .filter(|page| !page.trim().is_empty())
            .map(|page| page.trim_start_matches('/').to_owned())
    };
    let name = json
        .get("name")
        .and_then(Value::as_str)
        .map(|name| text_of(dir, locale, name))
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| {
            say!(
                "「{path}」の manifest.json に名前がありません",
                path = dir.display()
            )
        })?;
    Ok(Manifest {
        name,
        version: version_of(json.get("version").and_then(Value::as_str).unwrap_or("")),
        popup: field(&["action", "default_popup"])
            .or_else(|| field(&["browser_action", "default_popup"]))
            .or_else(|| field(&["page_action", "default_popup"])),
        options: field(&["options_ui", "page"]).or_else(|| field(&["options_page"])),
        keyed: json.get("key").and_then(Value::as_str).is_some(),
    })
}

pub fn unpacked(dir: &Path) -> Result<(PathBuf, Manifest), String> {
    if dir.join("manifest.json").is_file() {
        return Ok((dir.to_path_buf(), manifest(dir)?));
    }
    let entries = std::fs::read_dir(dir)
        .map_err(|e| say!("「{path}」を開けませんでした: {e}", path = dir.display(), e))?;
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("manifest.json").is_file())
        .filter_map(|path| manifest(&path).ok().map(|m| (path, m)))
        .max_by(|a, b| a.1.version.cmp(&b.1.version))
        .ok_or_else(|| {
            say!(
                "「{path}」に拡張機能の manifest.json がありません",
                path = dir.display()
            )
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub browser: &'static str,
    pub dir: PathBuf,
    pub id: String,
    pub name: String,
    pub version: Vec<u32>,
}

fn profiles(user_data: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(user_data)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("Extensions").is_dir())
        .collect();
    dirs.sort_by_key(|path| {
        (
            path.file_name().is_none_or(|name| name != "Default"),
            path.clone(),
        )
    });
    dirs
}

pub fn found_in(browsers: &[(&'static str, PathBuf)]) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for (browser, user_data) in browsers {
        for profile in profiles(user_data) {
            let Ok(entries) = std::fs::read_dir(profile.join("Extensions")) else {
                continue;
            };
            let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            dirs.sort();
            for dir in dirs {
                let Some(id) = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
                    continue;
                };
                let Ok((_, manifest)) = unpacked(&dir) else {
                    continue;
                };
                match found.iter_mut().find(|f| f.id == id) {
                    Some(have) if have.version >= manifest.version => {}
                    Some(have) => {
                        *have = Found {
                            browser,
                            dir,
                            id,
                            name: manifest.name,
                            version: manifest.version,
                        }
                    }
                    None => found.push(Found {
                        browser,
                        dir,
                        id,
                        name: manifest.name,
                        version: manifest.version,
                    }),
                }
            }
        }
    }
    found.sort_by_key(|a| a.name.to_lowercase());
    found
}

pub fn browsers() -> Vec<(&'static str, PathBuf)> {
    let Some(local) = dirs::data_local_dir() else {
        return Vec::new();
    };
    vec![
        (
            "Chrome",
            local.join("Google").join("Chrome").join("User Data"),
        ),
        (
            "Edge",
            local.join("Microsoft").join("Edge").join("User Data"),
        ),
        (
            "Brave",
            local
                .join("BraveSoftware")
                .join("Brave-Browser")
                .join("User Data"),
        ),
        ("Vivaldi", local.join("Vivaldi").join("User Data")),
    ]
}

pub fn page_url(id: &str, page: &str) -> String {
    format!("{SCHEME}{id}/{}", page.trim_start_matches('/'))
}

pub fn is_page(url: &str) -> bool {
    url.trim().to_ascii_lowercase().starts_with(SCHEME)
}

pub type Done<T> = Box<dyn FnOnce(Result<T, String>)>;

pub trait Host {
    fn installed(&self, done: Done<Vec<String>>);
    fn add(&self, path: &Path, done: Done<String>);
    fn remove(&self, id: &str, done: Done<()>);
}

#[derive(Clone)]
pub struct HostOf(pub Rc<dyn Host>);

impl Global for HostOf {}

pub fn use_host(host: Rc<dyn Host>, cx: &mut App) {
    cx.set_global(HostOf(host));
}

pub struct Support(pub bool);

impl Global for Support {}

pub fn supported(cx: &App) -> bool {
    cx.try_global::<Support>().map_or(cfg!(windows), |s| s.0)
}

pub struct Browsers(pub Vec<(&'static str, PathBuf)>);

impl Global for Browsers {}

fn browsers_of(cx: &App) -> Vec<(&'static str, PathBuf)> {
    cx.try_global::<Browsers>()
        .map_or_else(browsers, |b| b.0.clone())
}

#[derive(Default)]
struct State {
    checked: bool,
    busy: Vec<PathBuf>,
}

impl Global for State {}

fn host(cx: &App) -> Rc<dyn Host> {
    cx.try_global::<HostOf>()
        .map(|h| h.0.clone())
        .unwrap_or_else(|| Rc::new(crate::webview::ExtensionHost))
}

fn wait<T: 'static>(
    cx: &mut App,
    start: impl FnOnce(Done<T>),
    then: impl FnOnce(Result<T, String>, &mut App) + 'static,
) {
    let (tx, rx) = async_channel::bounded(1);
    start(Box::new(move |result| {
        let _ = tx.try_send(result);
    }));
    cx.spawn(async move |cx| {
        let result = rx
            .recv()
            .await
            .unwrap_or_else(|_| Err(say!("ブラウザが答えを返しませんでした").to_owned()));
        cx.update(|cx| then(result, cx));
    })
    .detach();
}

fn entries(cx: &App) -> Result<Vec<Entry>, String> {
    let terms = crate::term::shared(cx);
    let db = terms.read(cx).db.clone();
    let store = &db.read(cx).store;
    saved(store)
}

pub fn change(store: &mut Store, change: impl FnOnce(&mut Vec<Entry>)) -> Result<(), String> {
    let mut wrong = None;
    let changed = store.change_setting(SETTING, |now| {
        let parsed = now
            .as_deref()
            .map(serde_json::from_str::<Vec<Entry>>)
            .transpose();
        let mut list = match parsed {
            Ok(list) => list.unwrap_or_default(),
            Err(e) => {
                wrong = Some(say!("拡張機能の一覧を読めませんでした: {e}", e));
                return now;
            }
        };
        change(&mut list);
        if list.is_empty() {
            return None;
        }
        match serde_json::to_string(&list) {
            Ok(text) => Some(text),
            Err(e) => {
                wrong = Some(say!("拡張機能の一覧を保存できませんでした: {e}", e));
                now
            }
        }
    });
    changed.map_err(|e| say!("拡張機能の一覧を保存できませんでした: {e}", e))?;
    wrong.map_or(Ok(()), Err)
}

fn update(cx: &mut App, edit: impl FnOnce(&mut Vec<Entry>)) -> Result<(), String> {
    let db = crate::term::shared(cx).read(cx).db.clone();
    db.update(cx, |db, _| change(&mut db.store, edit))
}

fn fail(text: String, cx: &mut App) {
    crate::term::shared(cx).update(cx, |terms, cx| terms.fail(text, cx));
}

fn tell(text: String, cx: &mut App) {
    crate::term::shared(cx).update(cx, |terms, cx| terms.tell(text, cx));
}

fn begin(dir: &Path, cx: &mut App) -> bool {
    let state = cx.default_global::<State>();
    if state.busy.iter().any(|d| d == dir) {
        return false;
    }
    state.busy.push(dir.to_path_buf());
    true
}

fn end(dir: &Path, cx: &mut App) {
    cx.default_global::<State>().busy.retain(|d| d != dir);
    cx.refresh_windows();
}

fn copy_dir(from: &Path, to: &Path, top: bool) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let reserved = name.to_string_lossy().starts_with('_') && name != "_locales";
        if top && reserved {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &to.join(&name), false)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}

fn folder_of(dir: &Path) -> String {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let hash = dir
        .to_string_lossy()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{name}-{hash:016x}")
}

pub fn staged_path(root: &Path, dir: &Path, manifest: &Manifest) -> PathBuf {
    let version: Vec<String> = manifest.version.iter().map(u32::to_string).collect();
    root.join(folder_of(dir)).join(version.join("."))
}

pub fn stage(root: &Path, dir: &Path) -> Result<(PathBuf, Manifest), String> {
    let (from, manifest) = unpacked(dir)?;
    let to = staged_path(root, dir, &manifest);
    if to.join("manifest.json").is_file() {
        return Ok((to, manifest));
    }
    let part = to.with_extension("part");
    let copied = copy_dir(&from, &part, true).and_then(|()| std::fs::rename(&part, &to));
    if let Err(e) = copied {
        if part.exists() {
            let cleaned = std::fs::remove_dir_all(&part);
            if let Err(left) = cleaned {
                return Err(say!("「{path}」を写せませんでした: {e}。書きかけの「{to}」も消せませんでした: {left}", path = from.display(), e, to = part.display(), left));
            }
        }
        return Err(say!(
            "「{path}」を写せませんでした: {e}",
            path = from.display(),
            e
        ));
    }
    Ok((to, manifest))
}

pub fn clear_older(root: &Path, dir: &Path, keep: &Path) -> Result<(), String> {
    let folder = root.join(folder_of(dir));
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path != keep {
            std::fs::remove_dir_all(&path).map_err(|e| {
                say!(
                    "古いコピー「{path}」を消せませんでした: {e}",
                    path = path.display(),
                    e
                )
            })?;
        }
    }
    Ok(())
}

pub fn clear_all(root: &Path, dir: &Path) -> Result<(), String> {
    let folder = root.join(folder_of(dir));
    if !folder.exists() {
        return Ok(());
    }
    std::fs::remove_dir_all(&folder).map_err(|e| {
        say!(
            "コピー「{path}」を消せませんでした: {e}",
            path = folder.display(),
            e
        )
    })
}

pub struct Staging(pub PathBuf);

impl Global for Staging {}

fn staging(cx: &App) -> PathBuf {
    cx.try_global::<Staging>().map_or_else(
        || {
            crate::database_path()
                .parent()
                .map(|dir| dir.join("extensions"))
                .unwrap_or_else(|| PathBuf::from("extensions"))
        },
        |s| s.0.clone(),
    )
}

fn kept_copy(entry: &Entry) -> Option<(PathBuf, Manifest)> {
    let path = entry.path.clone()?;
    let manifest = manifest(&path).ok()?;
    (!manifest.keyed).then_some((path, manifest))
}

fn take_back(id: String, root: PathBuf, dir: PathBuf, name: String, cx: &mut App) {
    let host = host(cx);
    wait(
        cx,
        move |done| host.remove(&id, done),
        move |result, cx| {
            if let Err(e) = result.and_then(|()| clear_all(&root, &dir)) {
                fail(
                    say!("拡張機能「{name}」を外せませんでした: {e}", name, e),
                    cx,
                );
            }
        },
    );
}

fn install(entry: Entry, notice: bool, cx: &mut App) {
    let root = staging(cx);
    let found = match (!notice).then(|| kept_copy(&entry)).flatten() {
        Some(kept) => Ok(kept),
        None => stage(&root, &entry.dir),
    };
    let (path, manifest) = match found {
        Ok(staged) => staged,
        Err(e) => {
            return fail(
                say!(
                    "拡張機能「{name}」を読み込めませんでした: {e}",
                    name = entry.name,
                    e
                ),
                cx,
            )
        }
    };
    if !begin(&entry.dir, cx) {
        return;
    }
    let host = host(cx);
    let add = {
        let path = path.clone();
        move |done: Done<String>| host.add(&path, done)
    };
    wait(cx, add, move |result, cx| {
        end(&entry.dir, cx);
        let name = manifest.name.clone();
        let id = match result {
            Ok(id) => id,
            Err(e) => {
                return fail(
                    say!("拡張機能「{name}」を読み込めませんでした: {e}", name, e),
                    cx,
                )
            }
        };
        let mut kept = true;
        let saved = update(cx, |list| {
            let next = Entry {
                dir: entry.dir.clone(),
                name: name.clone(),
                id: Some(id.clone()),
                path: Some(path.clone()),
            };
            match list.iter_mut().find(|e| e.dir == entry.dir) {
                Some(have) => *have = next,
                None if notice => list.push(next),
                None => kept = false,
            }
        });
        if !kept {
            return take_back(id, root, entry.dir, name, cx);
        }
        let cleared = saved.and_then(|()| clear_older(&root, &entry.dir, &path));
        match cleared {
            Ok(()) if notice => tell(say!("拡張機能「{name}」を追加しました", name), cx),
            Ok(()) => {}
            Err(e) => fail(
                say!("拡張機能「{name}」を読み込めませんでした: {e}", name, e),
                cx,
            ),
        }
    });
}

fn current(entry: &Entry, root: &Path, installed: &[String]) -> bool {
    let loaded = entry.id.as_ref().is_some_and(|id| installed.contains(id));
    let newest = match kept_copy(entry) {
        Some((path, _)) => Some(path),
        None => unpacked(&entry.dir)
            .ok()
            .map(|(_, manifest)| staged_path(root, &entry.dir, &manifest)),
    };
    let path = newest.or_else(|| entry.path.clone());
    loaded
        && path.is_some()
        && path == entry.path
        && path.is_some_and(|p| p.join("manifest.json").is_file())
}

pub fn check(cx: &mut App) {
    if !supported(cx) || cx.default_global::<State>().checked {
        return;
    }
    cx.default_global::<State>().checked = true;
    let list = match entries(cx) {
        Ok(list) => list,
        Err(e) => return fail(e, cx),
    };
    if list.is_empty() {
        return;
    }
    let host = host(cx);
    wait(
        cx,
        move |done| host.installed(done),
        move |installed, cx| {
            let installed = match installed {
                Ok(ids) => ids,
                Err(e) => return fail(say!("拡張機能の一覧を読めませんでした: {e}", e), cx),
            };
            let root = staging(cx);
            for entry in list {
                if !current(&entry, &root, &installed) {
                    install(entry, false, cx);
                }
            }
        },
    );
}

pub fn add(dir: PathBuf, cx: &mut App) {
    let name = match unpacked(&dir) {
        Ok((_, manifest)) => manifest.name,
        Err(e) => return fail(say!("拡張機能を追加できませんでした: {e}", e), cx),
    };
    install(
        Entry {
            dir,
            name,
            id: None,
            path: None,
        },
        true,
        cx,
    );
}

pub fn remove(entry: Entry, cx: &mut App) {
    let name = entry.name.clone();
    let root = staging(cx);
    let drop_entry = move |cx: &mut App| {
        let dropped = update(cx, |list| list.retain(|e| e.dir != entry.dir))
            .and_then(|()| clear_all(&root, &entry.dir));
        match dropped {
            Ok(()) => tell(say!("拡張機能「{name}」を外しました", name), cx),
            Err(e) => fail(e, cx),
        }
        cx.refresh_windows();
    };
    let Some(id) = entry.id.clone() else {
        return drop_entry(cx);
    };
    let host = host(cx);
    let name = entry.name.clone();
    wait(
        cx,
        move |done| host.remove(&id, done),
        move |result, cx| match result {
            Ok(()) => drop_entry(cx),
            Err(e) => fail(
                say!("拡張機能「{name}」を外せませんでした: {e}", name, e),
                cx,
            ),
        },
    );
}

pub fn open(entry: &Entry, window: &mut Window, cx: &mut App) {
    let Some(id) = entry.id.as_deref() else {
        return;
    };
    let page = entry
        .path
        .as_deref()
        .map(manifest)
        .transpose()
        .map(|m| m.and_then(|m| m.page().map(str::to_owned)));
    match page {
        Ok(Some(page)) => {
            let from = window.window_handle().window_id();
            crate::browser_popup::open(&page_url(id, &page), Some(from), None, cx)
        }
        Ok(None) => fail(
            say!(
                "拡張機能「{name}」には開く画面がありません",
                name = entry.name
            ),
            cx,
        ),
        Err(e) => fail(
            say!(
                "拡張機能「{name}」を開けませんでした: {e}",
                name = entry.name,
                e
            ),
            cx,
        ),
    }
}

fn choose_folder(cx: &mut App) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(say!("追加する").into()),
    });
    cx.spawn(async move |cx| {
        let picked = match chosen.await {
            Ok(Ok(Some(mut paths))) if !paths.is_empty() => Ok(paths.remove(0)),
            Ok(Ok(_)) => return,
            Ok(Err(e)) => Err(e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        cx.update(|cx| match picked {
            Ok(dir) => add(dir, cx),
            Err(e) => fail(say!("フォルダを選べませんでした: {e}", e), cx),
        });
    })
    .detach();
}

pub fn menu(menu: PopupMenu, cx: &mut Context<PopupMenu>) -> PopupMenu {
    crate::browser::note_menu(cx);
    let list = entries(cx).unwrap_or_default();
    let busy = cx.default_global::<State>().busy.clone();
    let found: Vec<Found> = found_in(&browsers_of(cx))
        .into_iter()
        .filter(|f| {
            !list
                .iter()
                .any(|e| e.dir == f.dir || e.id.as_ref() == Some(&f.id))
        })
        .collect();
    let mut menu = menu;
    for entry in list.iter().filter(|e| e.id.is_some()) {
        let entry = entry.clone();
        menu = menu.item(
            PopupMenuItem::new(entry.name.clone())
                .icon(app_icon("puzzle"))
                .on_click(move |_, window, cx| open(&entry, window, cx)),
        );
    }
    if !list.is_empty() {
        menu = menu.separator();
    }
    for found in found {
        let label = say!(
            "{name} を {browser} から追加",
            name = found.name,
            browser = found.browser
        );
        let wait = busy.contains(&found.dir);
        let dir = found.dir;
        menu = menu.item(
            PopupMenuItem::new(label)
                .icon(app_icon("plus"))
                .disabled(wait)
                .on_click(move |_, _, cx| add(dir.clone(), cx)),
        );
    }
    menu = menu.item(
        PopupMenuItem::new(say!("フォルダから追加…"))
            .icon(app_icon("folder"))
            .on_click(|_, _, cx| choose_folder(cx)),
    );
    if !list.is_empty() {
        menu = menu.separator();
    }
    for entry in list {
        let label = say!("{name} を外す", name = entry.name);
        menu = menu.item(
            PopupMenuItem::new(label)
                .icon(app_icon("trash"))
                .on_click(move |_, _, cx| remove(entry.clone(), cx)),
        );
    }
    menu
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use malakt_core::Store;

    use super::{
        browsers, change, clear_all, clear_older, found_in, is_page, manifest, page_url, save,
        saved, stage, staged_path, unpacked, version_of, Entry, Found, SETTING,
    };

    const ID: &str = "kfmpbgnaojcdlhiekfmpbgnaojcdlhie";

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn extension(root: &Path, profile: &str, version: &str) -> PathBuf {
        let dir = root
            .join(profile)
            .join("Extensions")
            .join(ID)
            .join(format!("{version}_0"));
        write(
            &dir.join("manifest.json"),
            &serde_json::json!({
                "manifest_version": 3,
                "name": "__MSG_extName__",
                "version": version,
                "default_locale": "en",
                "action": {"default_popup": "/popup/index.html"},
            })
            .to_string(),
        );
        write(
            &dir.join("_locales").join("en").join("messages.json"),
            r#"{"ExtName": {"message": "q7xk2mvp"}}"#,
        );
        dir
    }

    #[test]
    fn the_name_comes_from_the_locale_and_the_popup_is_the_page_to_open() {
        let root = tempfile::tempdir().unwrap();
        let dir = extension(root.path(), "Default", "8.12.48.25");
        let manifest = manifest(&dir).unwrap();
        assert_eq!(manifest.name, "q7xk2mvp");
        assert_eq!(manifest.version, vec![8, 12, 48, 25]);
        assert_eq!(manifest.page(), Some("popup/index.html"));
    }

    #[test]
    fn the_options_page_opens_when_there_is_no_popup() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("manifest.json"),
            r#"{"name": "w3nq8tdz", "version": "2", "options_ui": {"page": "options.html"}}"#,
        );
        let manifest = manifest(root.path()).unwrap();
        assert_eq!(manifest.name, "w3nq8tdz");
        assert_eq!(manifest.popup, None);
        assert_eq!(manifest.page(), Some("options.html"));
    }

    #[test]
    fn the_newest_version_folder_is_loaded() {
        let root = tempfile::tempdir().unwrap();
        extension(root.path(), "Default", "8.12.9");
        let newest = extension(root.path(), "Default", "8.12.10");
        let (path, manifest) = unpacked(newest.parent().unwrap()).unwrap();
        assert_eq!(path, newest);
        assert_eq!(manifest.version, vec![8, 12, 10]);
        assert_eq!(unpacked(&newest).unwrap().0, newest);
    }

    #[test]
    fn an_extension_in_many_profiles_is_found_once_at_its_newest_version() {
        let root = tempfile::tempdir().unwrap();
        extension(root.path(), "Default", "8.12.44");
        let newest = extension(root.path(), "Profile 4", "8.12.48");
        let found = found_in(&[("Chrome", root.path().to_path_buf())]);
        assert_eq!(
            found,
            vec![Found {
                browser: "Chrome",
                dir: newest.parent().unwrap().to_path_buf(),
                id: ID.to_owned(),
                name: "q7xk2mvp".to_owned(),
                version: vec![8, 12, 48],
            }]
        );
    }

    #[test]
    fn a_staged_copy_leaves_out_the_browser_files_and_keeps_the_locales() {
        let root = tempfile::tempdir().unwrap();
        let dir = extension(root.path(), "Default", "8.12.48");
        write(&dir.join("_metadata").join("verified_contents.json"), "[]");
        write(&dir.join("popup").join("index.html"), "<p>q7xk2mvp</p>");
        let source = dir.parent().unwrap();
        let into = root.path().join("staged");
        let (copy, manifest) = stage(&into, source).unwrap();
        assert_eq!(copy, staged_path(&into, source, &manifest));
        assert!(copy.ends_with("8.12.48"));
        assert!(copy.join("popup").join("index.html").is_file());
        assert!(copy
            .join("_locales")
            .join("en")
            .join("messages.json")
            .is_file());
        assert!(!copy.join("_metadata").exists());
        assert_eq!(stage(&into, source).unwrap().0, copy);
        let newer = extension(root.path(), "Default", "8.12.50");
        let (next, _) = stage(&into, newer.parent().unwrap()).unwrap();
        clear_older(&into, source, &next).unwrap();
        assert!(next.is_dir());
        assert!(!copy.exists());
        clear_all(&into, source).unwrap();
        assert!(!next.exists());
        assert!(newer.join("manifest.json").is_file());
    }

    #[test]
    fn saved_extensions_come_back_and_an_empty_list_clears_the_setting() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(saved(&store).unwrap(), Vec::new());
        let entries = vec![Entry {
            dir: PathBuf::from("k2vd8qmz"),
            name: "q7xk2mvp".to_owned(),
            id: Some(ID.to_owned()),
            path: Some(PathBuf::from("k2vd8qmz").join("1_0")),
        }];
        save(&mut store, &entries).unwrap();
        assert_eq!(saved(&store).unwrap(), entries);
        save(&mut store, &[]).unwrap();
        assert_eq!(store.setting(SETTING).unwrap(), None);
    }

    #[test]
    fn two_windows_adding_extensions_keep_both() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut one = Store::open(&path).unwrap();
        let mut two = Store::open(&path).unwrap();
        let entry = |name: &str| Entry {
            dir: PathBuf::from(name),
            name: name.to_owned(),
            id: None,
            path: None,
        };
        change(&mut one, |list| list.push(entry("q7xk2mvp"))).unwrap();
        change(&mut two, |list| list.push(entry("w3nq8tdz"))).unwrap();
        assert_eq!(
            saved(&one).unwrap(),
            vec![entry("q7xk2mvp"), entry("w3nq8tdz")]
        );
        change(&mut one, |list| list.retain(|e| e.name != "q7xk2mvp")).unwrap();
        change(&mut two, |list| list.retain(|e| e.name != "w3nq8tdz")).unwrap();
        assert_eq!(one.setting(SETTING).unwrap(), None);
    }

    #[test]
    fn an_extension_page_is_a_chrome_extension_url() {
        let url = page_url(ID, "/popup/index.html");
        assert_eq!(url, format!("chrome-extension://{ID}/popup/index.html"));
        assert!(is_page(&url));
        assert!(!is_page("https://q7xk2mvp.example/"));
        assert_eq!(version_of("8.x.3"), vec![8, 0, 3]);
    }

    #[test]
    fn browsers_are_looked_for_in_the_local_app_data() {
        let names: Vec<&str> = browsers().iter().map(|(name, _)| *name).collect();
        assert_eq!(names, vec!["Chrome", "Edge", "Brave", "Vivaldi"]);
    }
}
