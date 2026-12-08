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
        .map_err(|e| format!("拡張機能の一覧を読めませんでした: {e}"))?
    else {
        return Ok(Vec::new());
    };
    serde_json::from_str(&text).map_err(|e| format!("拡張機能の一覧を読めませんでした: {e}"))
}

pub fn save(store: &mut Store, entries: &[Entry]) -> Result<(), String> {
    let text = serde_json::to_string(entries).map_err(|e| e.to_string())?;
    store
        .set_setting(SETTING, (!entries.is_empty()).then_some(text.as_str()))
        .map_err(|e| format!("拡張機能の一覧を保存できませんでした: {e}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub version: Vec<u32>,
    pub popup: Option<String>,
    pub options: Option<String>,
}

impl Manifest {
    pub fn page(&self) -> Option<&str> {
        self.popup.as_deref().or(self.options.as_deref())
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("「{}」を読めませんでした: {e}", path.display()))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("「{}」を読めませんでした: {e}", path.display()))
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
        .ok_or_else(|| format!("「{}」の manifest.json に名前がありません", dir.display()))?;
    Ok(Manifest {
        name,
        version: version_of(json.get("version").and_then(Value::as_str).unwrap_or("")),
        popup: field(&["action", "default_popup"])
            .or_else(|| field(&["browser_action", "default_popup"]))
            .or_else(|| field(&["page_action", "default_popup"])),
        options: field(&["options_ui", "page"]).or_else(|| field(&["options_page"])),
    })
}

pub fn unpacked(dir: &Path) -> Result<(PathBuf, Manifest), String> {
    if dir.join("manifest.json").is_file() {
        return Ok((dir.to_path_buf(), manifest(dir)?));
    }
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("「{}」を開けませんでした: {e}", dir.display()))?;
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("manifest.json").is_file())
        .filter_map(|path| manifest(&path).ok().map(|m| (path, m)))
        .max_by(|a, b| a.1.version.cmp(&b.1.version))
        .ok_or_else(|| {
            format!(
                "「{}」に拡張機能の manifest.json がありません",
                dir.display()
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
            .unwrap_or_else(|_| Err("ブラウザが答えを返しませんでした".to_owned()));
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

fn update(cx: &mut App, change: impl FnOnce(&mut Vec<Entry>)) -> Result<(), String> {
    let db = crate::term::shared(cx).read(cx).db.clone();
    db.update(cx, |db, _| {
        let mut list = saved(&db.store)?;
        change(&mut list);
        save(&mut db.store, &list)
    })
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

fn install(entry: Entry, replace: Option<String>, notice: bool, cx: &mut App) {
    let (path, manifest) = match unpacked(&entry.dir) {
        Ok(found) => found,
        Err(e) => {
            return fail(
                format!("拡張機能「{}」を読み込めませんでした: {e}", entry.name),
                cx,
            )
        }
    };
    if !begin(&entry.dir, cx) {
        return;
    }
    let host = host(cx);
    let add = {
        let host = host.clone();
        let path = path.clone();
        move |done: Done<String>| host.add(&path, done)
    };
    let added = move |result: Result<String, String>, cx: &mut App| {
        end(&entry.dir, cx);
        let name = manifest.name.clone();
        let saved = result.and_then(|id| {
            update(cx, |list| {
                let next = Entry {
                    dir: entry.dir.clone(),
                    name: name.clone(),
                    id: Some(id),
                    path: Some(path),
                };
                match list.iter_mut().find(|e| e.dir == entry.dir) {
                    Some(have) => *have = next,
                    None => list.push(next),
                }
            })
        });
        match saved {
            Ok(()) if notice => tell(format!("拡張機能「{name}」を追加しました"), cx),
            Ok(()) => {}
            Err(e) => fail(format!("拡張機能「{name}」を読み込めませんでした: {e}"), cx),
        }
    };
    match replace {
        Some(id) => wait(
            cx,
            move |done| host.remove(&id, done),
            move |removed, cx| match removed {
                Ok(()) => wait(cx, add, added),
                Err(e) => added(Err(e), cx),
            },
        ),
        None => wait(cx, add, added),
    }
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
                Err(e) => return fail(format!("拡張機能の一覧を読めませんでした: {e}"), cx),
            };
            for entry in list {
                let have = entry.id.clone().filter(|id| installed.contains(id));
                let path = unpacked(&entry.dir).ok().map(|(path, _)| path);
                if have.is_some() && path.is_some() && path == entry.path {
                    continue;
                }
                install(entry, have, false, cx);
            }
        },
    );
}

pub fn add(dir: PathBuf, cx: &mut App) {
    let name = match unpacked(&dir) {
        Ok((_, manifest)) => manifest.name,
        Err(e) => return fail(format!("拡張機能を追加できませんでした: {e}"), cx),
    };
    install(
        Entry {
            dir,
            name,
            id: None,
            path: None,
        },
        None,
        true,
        cx,
    );
}

pub fn remove(entry: Entry, cx: &mut App) {
    let name = entry.name.clone();
    let drop_entry = move |cx: &mut App| {
        match update(cx, |list| list.retain(|e| e.dir != entry.dir)) {
            Ok(()) => tell(format!("拡張機能「{name}」を外しました"), cx),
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
            Err(e) => fail(format!("拡張機能「{name}」を外せませんでした: {e}"), cx),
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
            format!("拡張機能「{}」には開く画面がありません", entry.name),
            cx,
        ),
        Err(e) => fail(
            format!("拡張機能「{}」を開けませんでした: {e}", entry.name),
            cx,
        ),
    }
}

fn choose_folder(cx: &mut App) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("追加する".into()),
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
            Err(e) => fail(format!("フォルダを選べませんでした: {e}"), cx),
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
        let label = format!("{} を {} から追加", found.name, found.browser);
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
        PopupMenuItem::new("フォルダから追加…")
            .icon(app_icon("folder"))
            .on_click(|_, _, cx| choose_folder(cx)),
    );
    if !list.is_empty() {
        menu = menu.separator();
    }
    for entry in list {
        let label = format!("{} を外す", entry.name);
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
        browsers, found_in, is_page, manifest, page_url, save, saved, unpacked, version_of, Entry,
        Found, SETTING,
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
