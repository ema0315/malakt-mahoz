use malakt_words::say;
use std::path::{Path, PathBuf};

use gpui_kit::base::{Disableable, TestSupportExt};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::tools;
use malakt_core::{Id, Store};
pub use malakt_plugins::shelf::{
    files_key, grant, load, read_settings, revoke, save_approved, save_dirs, values,
    SETTING_APPROVED, SETTING_DEFAULT, SETTING_DIRS,
};
use malakt_plugins::{
    discover::Found, permit, run::start, run::Asked, Folder, Manifest, OfferedTool, Outcome,
    Permission, Place, Request, Source, ENV_DIRS,
};
pub use malakt_plugins::{Approval, Plugins, State};
use serde_json::{json, Value};

use crate::db::Shared;
use crate::feel;
use crate::fonts::MonoFont;
use crate::press::button;
use crate::render::{app_icon, col, px, remove_x, row, Framed};
use crate::state::{MainView, SubModal};

pub const RUN_TOOL: &str = "run_plugin_command";

#[derive(Default)]
struct Shelved(Plugins, Choices);

impl Global for Shelved {}

type Choices = Vec<Option<String>>;

fn choices(store: &Store, plugins: &Plugins) -> Choices {
    let shared = [SETTING_DIRS, SETTING_DEFAULT, SETTING_APPROVED].map(str::to_owned);
    let found = plugins.found.plugins.iter();
    let files = found.map(|p| files_key(&p.manifest.id));
    shared
        .into_iter()
        .chain(files)
        .map(|key| store.setting(&key).ok().flatten())
        .collect()
}

pub fn init(cx: &mut App) {
    refresh(cx);
    let Some(shared) = cx.try_global::<Shared>() else {
        return;
    };
    let db = shared.0.clone();
    cx.observe(&db, |db, cx| {
        let now = choices(&db.read(cx).store, get(cx));
        if cx.try_global::<Shelved>().is_some_and(|had| had.1 != now) {
            refresh(cx);
        }
    })
    .detach();
}

pub fn get(cx: &App) -> &Plugins {
    static EMPTY: std::sync::LazyLock<Plugins> = std::sync::LazyLock::new(Plugins::default);
    cx.try_global::<Shelved>()
        .map_or(&EMPTY, |shelved| &shelved.0)
}

pub fn refresh(cx: &mut App) {
    let Some(shared) = cx.try_global::<Shared>() else {
        return;
    };
    let plugins = load(&shared.0.read(cx).store);
    let chosen = choices(&shared.0.read(cx).store, &plugins);
    let store = &shared.0.read(cx).store;
    let locale = malakt_words::os_locale();
    if malakt_plugins::languages::speak(store, &plugins, locale.as_deref()) {
        gpui_kit::component::set_locale(crate::language::component_locale(malakt_words::shown()));
        cx.defer(crate::language::retell);
    }
    cx.set_global(Shelved(plugins, chosen));
}

pub fn mcp_tools(store: &Store) -> Vec<Value> {
    load(store).tools().iter().map(OfferedTool::mcp).collect()
}

pub enum McpRefused {
    ReadOnly,
    Failed(String),
}

pub fn mcp_call(
    store: &mut Store,
    name: &str,
    args: &Value,
    read_only: bool,
) -> Option<Result<String, McpRefused>> {
    malakt_plugins::split_tool_name(name)?;
    let plugins = load(store);
    let failed = |text: String| Some(Err(McpRefused::Failed(text)));
    let Some((found, tool)) = plugins.tool(name) else {
        return failed(say!("{name} というツールはありません", name));
    };
    let approved = match plugins.approved_hash(found) {
        Ok(hash) => hash,
        Err(error) => return failed(error),
    };
    if read_only && found.manifest.changes_things() {
        return Some(Err(McpRefused::ReadOnly));
    }
    let settings = match values(store, found) {
        Ok(settings) => settings,
        Err(error) => return failed(error),
    };
    let input = json!({"tool": tool, "args": args, "settings": settings});
    let run = |store: &mut Store| {
        let tool = malakt_plugins::EXPORT_TOOL;
        let text = permit::run_in(store, found, &approved, tool, &input)?;
        malakt_plugins::tool_result(&text)
    };
    let result = if read_only {
        store
            .read_only(|store| run(store))
            .map_err(|e| e.to_string())
            .and_then(|r| r)
    } else {
        run(store)
    };
    Some(result.map_err(McpRefused::Failed))
}

const POLL: std::time::Duration = std::time::Duration::from_millis(5);

#[derive(Debug, Clone)]
pub enum Target {
    Task(Id),
    Workspace(Id),
}

impl MainView {
    fn plugins_changed(&mut self, cx: &mut Context<Self>) {
        refresh(cx);
        cx.notify();
    }

    pub fn ask_enable_plugin(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
        refresh(cx);
        let plugin = get(cx)
            .plugin(id)
            .ok_or_else(|| say!("プラグイン {id} が見つかりません", id))?;
        if plugin.rewritten() {
            return Err(malakt_words::tell(malakt_plugins::shelf::REWRITTEN).into());
        }
        self.plugin_approving = Some((id.to_owned(), plugin.hash.clone()));
        self.sub_modal = Some(SubModal::EnablePlugin);
        cx.notify();
        Ok(())
    }

    pub fn confirm_enable_plugin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lock_enabled(cx) {
            let name = self
                .plugin_approving
                .as_ref()
                .and_then(|(id, _)| get(cx).plugin(id))
                .map(|p| p.manifest.name.clone())
                .unwrap_or_default();
            self.with_passkey(
                &say!("プラグイン「{name}」を有効にする", name),
                window,
                cx,
                |this, cx| this.approve_plugin(cx),
            );
        } else {
            self.approve_plugin(cx);
        }
    }

    fn approve_plugin(&mut self, cx: &mut Context<Self>) {
        let Some((id, hash)) = self.plugin_approving.clone() else {
            return;
        };
        refresh(cx);
        let plugins = get(cx);
        let Some(plugin) = plugins.plugin(&id) else {
            self.error = Some(say!("プラグイン {id} が見つかりません。", id).into());
            cx.notify();
            return;
        };
        if plugin.hash != hash {
            self.error = Some(
                say!("承認の画面を出したあとで、プラグインのファイルが変わりました。もう一度開いてください。")
                    .into(),
            );
            self.close_plugin_approval();
            cx.notify();
            return;
        }
        let mut approved = plugins.approved.clone();
        approved.insert(id, Approval::of(plugin));
        if self.write(cx, |s| save_approved(s, &approved)).is_some() {
            self.close_plugin_approval();
        }
        self.plugins_changed(cx);
    }

    pub fn cancel_enable_plugin(&mut self, cx: &mut Context<Self>) {
        self.close_plugin_approval();
        cx.notify();
    }

    fn close_plugin_approval(&mut self) {
        self.plugin_approving = None;
        self.sub_modal = None;
        if self.modal == crate::state::Modal::PluginApproval {
            self.modal = crate::state::Modal::None;
        }
    }

    pub fn disable_plugin(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let mut approved = match read_settings(&self.db.read(cx).store) {
            Ok(settings) => settings.approved,
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                return false;
            }
        };
        if approved.remove(id).is_none() {
            self.plugins_changed(cx);
            return true;
        }
        let saved = self.write(cx, |s| save_approved(s, &approved)).is_some();
        self.plugins_changed(cx);
        saved
    }

    fn toggle_plugin(&mut self, id: &str, cx: &mut Context<Self>) {
        let state = get(cx).plugin(id).map(|p| get(cx).state(p));
        match state {
            Some(State::On) => {
                self.disable_plugin(id, cx);
            }
            Some(_) => {
                if let Err(error) = self.ask_enable_plugin(id, cx) {
                    self.error = Some(error.into());
                    cx.notify();
                }
            }
            None => self.plugins_changed(cx),
        }
    }

    fn extra_plugin_dirs(&self, cx: &App) -> Result<Vec<PathBuf>, String> {
        read_settings(&self.db.read(cx).store).map(|s| s.dirs)
    }

    pub fn add_plugin_folders(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) -> bool {
        let mut dirs = match self.extra_plugin_dirs(cx) {
            Ok(dirs) => dirs,
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                return false;
            }
        };
        for path in paths {
            if !dirs.contains(&path) {
                dirs.push(path);
            }
        }
        let saved = self.write(cx, |s| save_dirs(s, &dirs)).is_some();
        self.plugins_changed(cx);
        saved
    }

    pub fn remove_plugin_folder(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let mut dirs = match self.extra_plugin_dirs(cx) {
            Ok(dirs) => dirs,
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                return false;
            }
        };
        dirs.retain(|d| d != path);
        let saved = self.write(cx, |s| save_dirs(s, &dirs)).is_some();
        self.plugins_changed(cx);
        saved
    }

    pub fn set_default_plugin_folder(&mut self, on: bool, cx: &mut Context<Self>) -> bool {
        let saved = self
            .write(cx, |s| {
                s.set_setting(SETTING_DEFAULT, (!on).then_some("off"))
            })
            .is_some();
        self.plugins_changed(cx);
        saved
    }

    pub fn pick_plugin_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(say!("プラグインのフォルダーにする").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match chosen.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.error =
                            Some(say!("フォルダーを選べませんでした: {error}", error).into());
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| this.add_plugin_folders(paths, cx));
        })
        .detach();
    }

    pub fn add_plugin_files(&mut self, id: &str, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.write_plugin_files(cx, |store| grant(store, id, paths));
    }

    pub fn remove_plugin_file(&mut self, id: &str, path: &Path, cx: &mut Context<Self>) {
        self.write_plugin_files(cx, |store| revoke(store, id, path));
    }

    fn write_plugin_files(
        &mut self,
        cx: &mut Context<Self>,
        write: impl FnOnce(&mut Store) -> Result<(), String>,
    ) {
        let saved = self.db.update(cx, |db, cx| {
            let saved = write(&mut db.store);
            cx.notify();
            saved
        });
        if let Err(error) = saved {
            self.error = Some(error.into());
        }
        self.plugins_changed(cx);
    }

    fn ask_plugin_files(
        &mut self,
        id: String,
        directories: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plugins = get(cx);
        let on = plugins
            .plugin(&id)
            .filter(|p| plugins.state(p) == State::On)
            .map(|p| p.manifest.name.clone());
        match on.filter(|_| self.lock_enabled(cx)) {
            Some(name) => self.with_passkey(
                &say!("プラグイン「{name}」が読むファイルを追加する", name),
                window,
                cx,
                move |this, cx| this.pick_plugin_files(id, directories, cx),
            ),
            None => self.pick_plugin_files(id, directories, cx),
        }
    }

    fn pick_plugin_files(&mut self, id: String, directories: bool, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: true,
            prompt: Some(say!("読むことを許可する").into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match chosen.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.error =
                            Some(say!("ファイルを選べませんでした: {error}", error).into());
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| this.add_plugin_files(&id, &paths, cx));
        })
        .detach();
    }

    pub(crate) fn plugin_files_editor(&self, plugin: &Found, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let mut list = col().gap_1();
        for (ix, path) in plugin.granted.iter().enumerate() {
            let icon = if path.is_dir() { "folder" } else { "file-text" };
            let (view, id, removed) = (
                cx.entity().downgrade(),
                plugin.manifest.id.clone(),
                path.clone(),
            );
            list = list.child(
                row()
                    .id(("plugin-file", ix))
                    .gap_2()
                    .child(app_icon(icon).size_4().text_color(theme.muted_foreground))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .mono_font(cx)
                            .child(path.display().to_string()),
                    )
                    .child(
                        remove_x(
                            ("plugin-file-remove", ix),
                            say!("外す"),
                            move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.remove_plugin_file(&id, &removed, cx)
                                });
                            },
                            cx,
                        )
                        .test_support(),
                    )
                    .test_support(),
            );
        }
        let pick = |element: &'static str, icon, label: &'static str, directories: bool| {
            let id = plugin.manifest.id.clone();
            feel::gloss(
                button(element)
                    .icon(app_icon(icon))
                    .framed(cx)
                    .label(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.ask_plugin_files(id.clone(), directories, window, cx)
                    })),
            )
        };
        let buttons = row()
            .gap_2()
            .child(pick(
                "plugin-file-add",
                "file-plus",
                say!("ファイルを追加"),
                false,
            ))
            .child(pick(
                "plugin-dir-add",
                "folder-plus",
                say!("フォルダーを追加"),
                true,
            ));
        let scrolled = div()
            .max_h(px(200.))
            .overflow_y_scrollbar()
            .child(list.pr_3());
        col()
            .gap_2()
            .when(!plugin.granted.is_empty(), |d| d.child(scrolled))
            .child(buttons)
    }

    fn open_plugin_folder(&mut self, folder: &Folder, cx: &mut Context<Self>) {
        if folder.from == Source::Default {
            if let Err(error) = std::fs::create_dir_all(&folder.path) {
                self.error = Some(
                    say!(
                        "フォルダー {path} を作れませんでした: {error}",
                        path = folder.path.display(),
                        error
                    )
                    .into(),
                );
                cx.notify();
                return;
            }
        }
        cx.open_with_system(&folder.path);
    }

    pub(crate) fn launch_plugin(
        &mut self,
        plugin_id: &str,
        export: &'static str,
        input: Value,
        cx: &mut Context<Self>,
    ) -> Result<async_channel::Receiver<Result<String, String>>, String> {
        if !self.unlocked(cx) {
            return Err(say!("アプリがロックされています").into());
        }
        let plugins = get(cx);
        let plugin = plugins
            .plugin(plugin_id)
            .ok_or_else(|| say!("プラグイン {plugin_id} が見つかりません", plugin_id))?
            .clone();
        let name = plugin.manifest.name.clone();
        let approved = plugins.approved_hash(&plugin)?;
        let permissions = permit::granted(&plugin, export);
        let rx = start(&plugin, &approved, export, &input)?;
        let (answer, answered) = async_channel::bounded(1);
        let told = malakt_words::held();
        cx.spawn(async move |this, cx| {
            let mut done = None;
            loop {
                let msg = match rx.try_recv() {
                    Ok(msg) => msg,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        cx.background_executor().timer(POLL).await;
                        continue;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                };
                match msg {
                    Asked::Call(tool, args, reply) => {
                        let result = this
                            .update(cx, |this, cx| {
                                this.plugin_tool(&name, &permissions, &tool, &args, cx)
                            })
                            .unwrap_or_else(|_| {
                                Err(say!("アプリのウィンドウが閉じられました").into())
                            });
                        let _ = reply.send(result);
                    }
                    Asked::Done(result) => {
                        done = Some(result);
                        break;
                    }
                }
            }
            let result = done.unwrap_or_else(|| {
                Err(told
                    .run(|| malakt_words::tell(malakt_plugins::run::STOPPED))
                    .into())
            });
            let _ = answer.send(result).await;
        })
        .detach();
        Ok(answered)
    }

    pub(crate) fn plugin_settings_of(&self, plugin_id: &str, cx: &App) -> Result<Value, String> {
        let plugin = get(cx)
            .plugin(plugin_id)
            .ok_or_else(|| say!("プラグイン {plugin_id} が見つかりません", plugin_id))?;
        values(&self.db.read(cx).store, plugin)
    }

    pub fn start_plugin_command(
        &mut self,
        plugin_id: &str,
        command_id: &str,
        target: Target,
        from_ai: bool,
        cx: &mut Context<Self>,
    ) -> Result<async_channel::Receiver<Result<Outcome, String>>, String> {
        let plugin = get(cx)
            .plugin(plugin_id)
            .ok_or_else(|| say!("プラグイン {plugin_id} が見つかりません", plugin_id))?
            .clone();
        let name = plugin.manifest.name.clone();
        let command = plugin
            .manifest
            .commands
            .iter()
            .find(|c| c.id == command_id)
            .ok_or_else(|| {
                say!(
                    "プラグイン「{name}」にコマンド {command_id} はありません",
                    name,
                    command_id
                )
            })?
            .clone();
        let settings = self.plugin_settings_of(plugin_id, cx)?;
        let request = match (&target, command.on) {
            (Target::Task(id), Place::Task) => Request {
                command: command.id.clone(),
                task_id: Some(id.clone()),
                workspace_id: None,
                settings,
            },
            (Target::Workspace(id), Place::Workspace) => Request {
                command: command.id.clone(),
                task_id: None,
                workspace_id: Some(id.clone()),
                settings,
            },
            (_, Place::Task) => {
                return Err(say!(
                    "コマンド「{title}」には task_id が要ります",
                    title = command.title
                ))
            }
            (_, Place::Workspace) => {
                return Err(say!(
                    "コマンド「{title}」には workspace_id が要ります",
                    title = command.title
                ))
            }
        };
        let input = serde_json::to_value(&request).map_err(|e| e.to_string())?;
        let ran = self.launch_plugin(plugin_id, malakt_plugins::EXPORT, input, cx)?;
        let (answer, answered) = async_channel::bounded(1);
        let title = command.title.clone();
        let told = malakt_words::held();
        cx.spawn(async move |this, cx| {
            let ran = ran.recv().await;
            let result = told.run(|| match ran {
                Ok(result) => result.and_then(|text| malakt_plugins::run::outcome(&text)),
                Err(_) => Err(malakt_words::tell(malakt_plugins::run::STOPPED).into()),
            });
            let shown = this.update(cx, |this, cx| {
                match &result {
                    Ok(outcome) => {
                        if let Some(text) = &outcome.copy {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        }
                    }
                    Err(error) if !from_ai => {
                        this.error = Some(
                            say!(
                                "プラグイン「{name}」の「{title}」が失敗しました: {error}",
                                name,
                                title,
                                error
                            )
                            .into(),
                        );
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
            let result = match shown {
                Ok(()) => result,
                Err(_) => result.and(Err(say!("アプリのウィンドウが閉じられました").into())),
            };
            let _ = answer.send(result).await;
        })
        .detach();
        Ok(answered)
    }

    pub fn run_plugin_from_menu(
        &mut self,
        plugin_id: &str,
        command_id: &str,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.start_plugin_command(plugin_id, command_id, target, false, cx) {
            self.error = Some(error.into());
            cx.notify();
        }
    }

    fn plugin_tool(
        &mut self,
        plugin: &str,
        permissions: &[Permission],
        tool: &str,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        if !self.unlocked(cx) {
            return Err(say!("アプリがロックされています").into());
        }
        self.db.update(cx, |db, cx| {
            let done = permit::call(&mut db.store, plugin, permissions, tool, args);
            if tools::writes(tool) {
                cx.notify();
            }
            done
        })
    }

    pub(crate) fn plugins_json(&mut self, cx: &mut Context<Self>) -> Value {
        refresh(cx);
        let plugins = get(cx);
        let store = &self.db.read(cx).store;
        let mut listed = plugins.listed(store);
        for (key, sound) in [("styles", false), ("sounds", true)] {
            let choices = crate::studio::choices(sound, cx).into_iter();
            listed[key] = choices
                .map(|(id, title)| json!({"id": id, "title": title}))
                .collect();
        }
        listed
    }

    pub(crate) fn ai_plugin_tool(
        &mut self,
        name: &str,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let text = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .ok_or_else(|| say!("{key} が必要です", key))
        };
        let flag = |key: &str| {
            args.get(key)
                .and_then(Value::as_bool)
                .ok_or_else(|| say!("{key}（true か false）が必要です", key))
        };
        match name {
            "list_plugins" => Ok(self.plugins_json(cx)),
            "set_plugin_enabled" => {
                let id = text("plugin_id")?;
                if flag("enabled")? {
                    self.ask_enable_plugin(id, cx)?;
                    if self.modal != crate::state::Modal::Appearance {
                        self.sub_modal = None;
                        self.modal = crate::state::Modal::PluginApproval;
                        self.focus.focus(window, cx);
                    }
                    Ok(json!({"approval_shown": true}))
                } else {
                    refresh(cx);
                    if get(cx).plugin(id).is_none() && !get(cx).approved.contains_key(id) {
                        return Err(say!("プラグイン {id} が見つかりません", id));
                    }
                    if !self.disable_plugin(id, cx) {
                        return Err(self.error_text());
                    }
                    Ok(json!({"plugin_id": id, "state": "off"}))
                }
            }
            "plugin_folder" => {
                let path = tools::expand_dir(text("path")?);
                let done = match text("action")? {
                    "add" => {
                        if !path.is_absolute() {
                            return Err(say!("path はフォルダーの絶対パスにしてください").into());
                        }
                        self.add_plugin_folders(vec![path], cx)
                    }
                    "remove" => {
                        let dirs = self.extra_plugin_dirs(cx)?;
                        if !dirs.contains(&path) {
                            return Err(say!(
                                "{path} は設定で追加したフォルダーにありません",
                                path = path.display()
                            ));
                        }
                        self.remove_plugin_folder(&path, cx)
                    }
                    other => return Err(say!("action {other} はありません（add・remove）", other)),
                };
                if !done {
                    return Err(self.error_text());
                }
                Ok(self.plugins_json(cx))
            }
            "set_plugin_setting" => {
                let id = text("plugin_id")?;
                let key = text("setting_id")?;
                refresh(cx);
                if get(cx).plugin(id).is_none() {
                    return Err(say!("プラグイン {id} が見つかりません", id));
                }
                let mut value = args.get("value").cloned().ok_or(say!("value が必要です"))?;
                let toggle = get(cx).plugin(id).is_some_and(|p| {
                    p.manifest
                        .settings
                        .iter()
                        .any(|s| s.id == key && s.kind == malakt_plugins::SettingKind::Toggle)
                });
                if toggle {
                    value = match value.as_str() {
                        Some("true") => json!(true),
                        Some("false") => json!(false),
                        _ => value,
                    };
                }
                self.set_plugin_setting(id, key, value, cx)?;
                Ok(self.plugins_json(cx))
            }
            "new_language_plugin" => {
                let (code, name) = (text("code")?, text("name")?);
                let files = malakt_plugins::languages::started(code, name)?;
                let dir = malakt_plugins::default_dir()
                    .ok_or_else(|| say!("ホームのフォルダーがありません").to_owned())?
                    .join(format!("language-{code}"));
                let failed = |e: std::io::Error| format!("{}: {e}", dir.display());
                if let Some(parent) = dir.parent() {
                    std::fs::create_dir_all(parent).map_err(failed)?;
                }
                std::fs::create_dir(&dir).map_err(failed)?;
                for (file, text) in files {
                    std::fs::write(dir.join(file), text).map_err(failed)?;
                }
                let file = dir.join(malakt_plugins::languages::WORDS);
                refresh(cx);
                Ok(json!({"plugin_id": format!("language-{code}"), "file": file}))
            }
            "set_plugin_default_folder" => {
                if !self.set_default_plugin_folder(flag("enabled")?, cx) {
                    return Err(self.error_text());
                }
                Ok(self.plugins_json(cx))
            }
            other => Err(say!("{other} というツールはありません", other)),
        }
    }

    fn error_text(&self) -> String {
        self.error
            .as_ref()
            .map(|e| e.to_string())
            .unwrap_or_else(|| say!("保存できませんでした").into())
    }

    pub(crate) fn plugins_editor(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let plugins = get(cx);
        let mut list = col().gap_1();
        for (ix, plugin) in plugins.found.plugins.iter().enumerate() {
            let m = &plugin.manifest;
            let state = plugins.state(plugin);
            let id = m.id.clone();
            let mut about = format!("{}\n{}", m.id, plugin.dir.display());
            if !m.description.is_empty() {
                about = format!("{}\n{about}", m.description);
            }
            if let Some(origin) = &plugin.origin {
                about = format!("{about}\n{}\n{}", origin.url, origin.short_revision());
            }
            for dir in &plugin.shadowed {
                about.push_str(&say!(
                    "\n同じ ID で使っていないもの: {dir}",
                    dir = dir.display()
                ));
            }
            let about: SharedString = about.into();
            list = list.child(
                row()
                    .id(("plugin", ix))
                    .h(px(36.))
                    .gap_2()
                    .px_2()
                    .rounded(feel::md())
                    .child(
                        app_icon("puzzle")
                            .size_4()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        row()
                            .id(("plugin-name", ix))
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(div().truncate().child(m.name.clone()))
                            .child(
                                div()
                                    .flex_none()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(m.version.clone()),
                            )
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(about.clone())
                                    .build(window, cx)
                            })
                            .test_support(),
                    )
                    .when(state == State::Changed, |d| {
                        let why = match plugin.rewritten() {
                            true => malakt_plugins::shelf::REWRITTEN,
                            false => malakt_plugins::shelf::CHANGED,
                        };
                        d.child(
                            div()
                                .id(("plugin-changed", ix))
                                .flex_none()
                                .text_sm()
                                .text_color(theme.danger)
                                .child(say!("変更あり"))
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(malakt_words::tell(
                                        why,
                                    ))
                                    .build(window, cx)
                                })
                                .test_support(),
                        )
                    })
                    .when(!m.settings.is_empty() || m.allows(Permission::Files), |d| {
                        let id = m.id.clone();
                        d.child(feel::gloss(
                            button(("plugin-settings", ix))
                                .icon(app_icon("sliders-horizontal"))
                                .ghost()
                                .xsmall()
                                .tooltip(say!("設定"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Err(error) = this.open_plugin_settings(&id, window, cx) {
                                        this.error = Some(error.into());
                                        cx.notify();
                                    }
                                })),
                        ))
                    })
                    .when(plugin.origin.is_some(), |d| {
                        let id = m.id.clone();
                        d.child(feel::gloss(
                            button(("plugin-update", ix))
                                .icon(app_icon("refresh-cw"))
                                .ghost()
                                .xsmall()
                                .tooltip(say!("更新"))
                                .loading(self.plugin_net.fetches(&id))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.update_plugin(&id, cx);
                                })),
                        ))
                    })
                    .child(crate::render::on_off(
                        state == State::On,
                        Switch::new(("plugin-switch", ix))
                            .checked(state == State::On)
                            .on_click(cx.listener(move |this, _: &bool, _, cx| {
                                this.toggle_plugin(&id, cx)
                            })),
                        cx,
                    ))
                    .test_support(),
            );
        }
        if plugins.found.plugins.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(say!("プラグインはありません。")),
            );
        }
        let problems = plugins
            .error
            .iter()
            .map(|e| (String::new(), e.clone()))
            .chain(
                plugins
                    .found
                    .problems
                    .iter()
                    .map(|p| (p.path.display().to_string(), p.text.clone())),
            )
            .collect::<Vec<_>>();
        col()
            .gap_3()
            .child(list)
            .when(!problems.is_empty(), |d| {
                d.child(
                    col()
                        .gap_1()
                        .px_2()
                        .children(problems.into_iter().map(|(path, text)| {
                            col()
                                .text_sm()
                                .child(div().text_color(theme.danger).child(text))
                                .when(!path.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_color(theme.muted_foreground)
                                            .mono_font(cx)
                                            .child(path),
                                    )
                                })
                        })),
                )
            })
            .child(
                row()
                    .gap_2()
                    .child(feel::gloss(
                        button("plugin-from-url")
                            .icon(app_icon("link"))
                            .framed(cx)
                            .label(say!("URL から追加"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.ask_plugin_url(window, cx)),
                            ),
                    ))
                    .child(feel::gloss(
                        button("plugins-reload")
                            .icon(app_icon("refresh-cw"))
                            .framed(cx)
                            .label(say!("読み直す"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plugins_changed(cx);
                            })),
                    )),
            )
    }

    pub(crate) fn plugin_folders_editor(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let plugins = get(cx);
        let use_default = plugins.folders.iter().any(|f| f.from == Source::Default);
        let mut shown: Vec<Folder> = plugins
            .shown_folders()
            .into_iter()
            .map(|(f, _)| f)
            .collect();
        shown.sort_by_key(|f| f.from != Source::Default);
        let mut list = col().gap_1();
        for (ix, folder) in shown.into_iter().enumerate() {
            let label = match folder.from {
                Source::Default => say!("標準"),
                Source::Setting => "",
                Source::Env => ENV_DIRS,
            };
            let off = folder.from == Source::Default && !use_default;
            let open = folder.clone();
            let remove = folder.path.clone();
            list = list.child(
                row()
                    .h(px(32.))
                    .gap_2()
                    .px_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .mono_font(cx)
                            .when(off, |d| d.text_color(theme.muted_foreground))
                            .child(folder.path.display().to_string()),
                    )
                    .when(!label.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(label),
                        )
                    })
                    .child(feel::gloss(
                        button(("plugin-folder-open", ix))
                            .icon(app_icon("folder-open"))
                            .ghost()
                            .xsmall()
                            .tooltip(say!("フォルダーを開く"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_plugin_folder(&open, cx)
                            })),
                    ))
                    .map(|d| match folder.from {
                        Source::Default if use_default => {
                            let view = cx.entity().downgrade();
                            d.child(
                                remove_x(
                                    "plugin-default-remove",
                                    say!("外す"),
                                    move |_, _, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.set_default_plugin_folder(false, cx);
                                        });
                                    },
                                    cx,
                                )
                                .test_support(),
                            )
                        }
                        Source::Default => d.child(feel::gloss(
                            button("plugin-default-add")
                                .icon(app_icon("plus"))
                                .ghost()
                                .xsmall()
                                .label(say!("追加"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_default_plugin_folder(true, cx);
                                })),
                        )),
                        Source::Setting => {
                            let view = cx.entity().downgrade();
                            d.child(
                                remove_x(
                                    ("plugin-folder-remove", ix),
                                    say!("外す"),
                                    move |_, _, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.remove_plugin_folder(&remove, cx)
                                        });
                                    },
                                    cx,
                                )
                                .test_support(),
                            )
                        }
                        Source::Env => d,
                    }),
            );
        }
        col().gap_3().child(list).child(
            row().child(feel::gloss(
                button("plugin-folder-add")
                    .icon(app_icon("plus"))
                    .framed(cx)
                    .label(say!("フォルダーを追加"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.pick_plugin_folders(window, cx)),
                    ),
            )),
        )
    }

    pub(crate) fn plugin_approval(&self, cx: &mut Context<Self>) -> (String, Div) {
        let theme = cx.theme().clone();
        let plugin = self
            .plugin_approving
            .as_ref()
            .and_then(|(id, _)| get(cx).plugin(id))
            .cloned();
        let Some(plugin) = plugin else {
            return (say!("プラグイン").into(), col());
        };
        let m = &plugin.manifest;
        let lines = allowed_lines(m, None, cx);
        let body = col()
            .gap_4()
            .when(!m.description.is_empty(), |d| {
                d.child(div().text_sm().child(m.description.clone()))
            })
            .child(lines)
            .when(m.allows(Permission::Files), |d| {
                d.child(self.plugin_files_editor(&plugin, cx))
            })
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .mono_font(cx)
                    .child(plugin.dir.display().to_string()),
            )
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("plugin-approve-cancel")
                            .label(say!("キャンセル"))
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_enable_plugin(cx))),
                    ))
                    .child(feel::gloss(
                        button("plugin-approve")
                            .icon(app_icon("puzzle"))
                            .label(say!("有効にする"))
                            .primary()
                            .disabled(self.verifying(cx))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.confirm_enable_plugin(window, cx)
                            })),
                    )),
            );
        (format!("{} {}", m.name, m.version), body)
    }
}

pub(crate) fn allowed_lines(m: &Manifest, before: Option<&Manifest>, cx: &App) -> Div {
    let theme = cx.theme().clone();
    let line = |id: (&'static str, usize), icon: &'static str, text: String| {
        row()
            .id(id)
            .gap_2()
            .text_sm()
            .child(app_icon(icon).size_4().text_color(theme.muted_foreground))
            .child(div().flex_1().min_w_0().child(text))
            .test_support()
    };
    let mut lines = col().gap_2();
    if let Some(text) = m.materials_line() {
        lines = lines.child(line(("plugin-material", 0), "palette", text));
    }
    for (ix, text) in m.language_lines().enumerate() {
        lines = lines.child(line(("plugin-language", ix), "languages", text));
    }
    for (ix, permission) in m.permissions.iter().enumerate() {
        let icon = match permission {
            Permission::Read => "eye",
            Permission::Write => "pencil",
            Permission::Files => "folder-open",
        };
        let added = before.is_some_and(|m| !m.allows(*permission));
        let shown = line(
            ("plugin-permission", ix),
            icon,
            permission.label().to_owned(),
        );
        lines = lines.child(shown.when(added, |d| {
            d.text_color(theme.danger).child(
                div()
                    .id(("plugin-permission-added", ix))
                    .flex_none()
                    .child(say!("追加"; "permission"))
                    .test_support(),
            )
        }));
    }
    for (ix, (_, text, added)) in m.host_lines(before).enumerate() {
        let shown = line(("plugin-host", ix), "globe", text);
        lines = lines.child(shown.when(added, |d| {
            d.text_color(theme.danger).child(
                div()
                    .id(("plugin-host-added", ix))
                    .flex_none()
                    .child(say!("追加"; "permission"))
                    .test_support(),
            )
        }));
    }
    if let Some(text) = m.sends_files() {
        let added = before.is_some_and(|old| old.sends_files().is_none());
        let shown = line(("plugin-sends-files", 0), "globe", text.to_owned());
        lines = lines.child(shown.when(added, |d| {
            d.text_color(theme.danger).child(
                div()
                    .id("plugin-sends-files-added")
                    .flex_none()
                    .child(say!("追加"; "permission"))
                    .test_support(),
            )
        }));
    }
    for (ix, command) in m.commands.iter().enumerate() {
        let place = match command.on {
            Place::Task => say!("タスク"),
            Place::Workspace => say!("ワークスペース"),
        };
        lines = lines.child(line(
            ("plugin-command", ix),
            "mouse-pointer-click",
            say!(
                "{place}の右クリックに「{title}」",
                place,
                title = command.title
            ),
        ));
    }
    for (ix, field) in m.fields.iter().enumerate() {
        lines = lines.child(line(
            ("plugin-field-line", ix),
            "file-text",
            say!("タスクの詳細に欄「{title}」", title = field.title),
        ));
    }
    for (ix, column) in m.columns.iter().enumerate() {
        lines = lines.child(line(
            ("plugin-column-line", ix),
            "columns-3",
            say!("タスクの一覧に列「{title}」", title = column.title),
        ));
    }
    for (ix, event) in m.event_lines().enumerate() {
        lines = lines.child(line(("plugin-event-line", ix), "repeat", event.to_string()));
    }
    for (ix, watch) in m.watches.iter().enumerate() {
        lines = lines.child(line(
            ("plugin-watch-line", ix),
            "repeat",
            say!("ルーティンの定期実行「{title}」", title = watch.title),
        ));
    }
    for (ix, tool) in m.tools.iter().enumerate() {
        lines = lines.child(line(
            ("plugin-tool-line", ix),
            "wrench",
            say!("AI と MCP にツール「{name}」", name = tool.name),
        ));
    }
    lines
}

pub(crate) fn menu_items(
    mut menu: PopupMenu,
    commands: &[(String, String, String)],
    view: &WeakEntity<MainView>,
    target: &Target,
) -> PopupMenu {
    if commands.is_empty() {
        return menu;
    }
    menu = menu.separator();
    for (plugin, command, title) in commands {
        let (view, plugin, command, target) = (
            view.clone(),
            plugin.clone(),
            command.clone(),
            target.clone(),
        );
        menu = menu.item(
            PopupMenuItem::new(title.clone())
                .icon(app_icon("puzzle"))
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.run_plugin_from_menu(&plugin, &command, target.clone(), cx)
                    });
                }),
        );
    }
    menu
}

pub fn run_from_ai(
    args: &Value,
    cx: &mut App,
) -> Result<async_channel::Receiver<Result<Outcome, String>>, String> {
    let text = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| say!("{key} が必要です", key))
    };
    let (plugin, command) = (
        text("plugin_id")?.to_owned(),
        text("command_id")?.to_owned(),
    );
    let target = match (
        args.get("task_id").and_then(Value::as_str),
        args.get("workspace_id").and_then(Value::as_str),
    ) {
        (Some(id), None) => Target::Task(id.to_owned()),
        (None, Some(id)) => Target::Workspace(id.to_owned()),
        (Some(_), Some(_)) => {
            return Err(say!("task_id と workspace_id は、どちらか 1 つにしてください").into())
        }
        (None, None) => return Err(say!("task_id か workspace_id が必要です").into()),
    };
    let (window, view) =
        crate::ai_tools::target(cx).ok_or(say!("タスクのウィンドウが開いていません"))?;
    window
        .update(cx, |_, _, cx| {
            view.update(cx, |this, cx| {
                this.start_plugin_command(&plugin, &command, target, true, cx)
            })
        })
        .map_err(|_| say!("タスクのウィンドウが閉じられました").to_owned())?
}

pub fn tool_defs(cx: &App) -> Vec<malakt_ai::wire::ToolDef> {
    let tools = get(cx).tools().into_iter();
    tools
        .map(|t| malakt_ai::wire::ToolDef {
            name: t.name.into(),
            description: t.description.into(),
            schema: t.input,
        })
        .collect()
}

pub fn plugin_tool(name: &str, cx: &App) -> Option<(String, String, bool)> {
    let (found, tool) = get(cx).tool(name)?;
    let m = &found.manifest;
    Some((m.id.clone(), tool, !m.changes_things()))
}

pub fn tool_summary(name: &str, cx: &App) -> Option<String> {
    get(cx).tool_label(name)
}

pub fn run_tool_from_ai(
    name: &str,
    args: &Value,
    cx: &mut App,
) -> Result<async_channel::Receiver<Result<String, String>>, String> {
    let (plugin, tool, _) =
        plugin_tool(name, cx).ok_or_else(|| say!("{name} というツールはありません", name))?;
    let (window, view) =
        crate::ai_tools::target(cx).ok_or(say!("タスクのウィンドウが開いていません"))?;
    let args = args.clone();
    window
        .update(cx, |_, _, cx| {
            view.update(cx, |this, cx| {
                let settings = this.plugin_settings_of(&plugin, cx)?;
                let input = json!({"tool": tool, "args": args, "settings": settings});
                this.launch_plugin(&plugin, malakt_plugins::EXPORT_TOOL, input, cx)
            })
        })
        .map_err(|_| say!("タスクのウィンドウが閉じられました").to_owned())?
}

pub fn outcome_json(outcome: &Outcome) -> String {
    json!({"notice": outcome.notice, "copied": outcome.copy}).to_string()
}
