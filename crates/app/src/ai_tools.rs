use gpui_kit::*;
use malakt_ai::api::{self, Group};
use malakt_ai::permit::export_path;
pub use malakt_ai::permit::{app_question as confirmation_text, asks as needs_confirmation};
use malakt_ai::view_args::{
    self, arrange_columns, bool_arg, columns_json, key_of, names, parse_in, str_arg, width_arg,
    PRIORITIES, SORTS, TIME_FILTERS,
};
use malakt_ai::wire::ToolDef;
use malakt_core::autonomy::Autonomy;
use malakt_core::view::{AssigneeFilter, ChatTime, DueFormat, Tab, WorkspaceFilter};
use malakt_core::{archive, Status};
use malakt_words::{say, tell};
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::ai::Session;
use crate::state::{MainView, Modal, Nav};
use malakt_ai::settings_patch::SettingsPatch;
use malakt_core::settings::{self, Switch};

use crate::theme::{self, Choice, Density, Feel, Layout, Preset, Scene, Slot};

fn mark(name: &str, pick: fn(&api::Tool) -> bool) -> bool {
    api::tool(Group::App, name).is_some_and(pick)
}

pub fn is_view_tool(name: &str) -> bool {
    mark(name, |t| t.view)
}

pub fn is_session_tool(name: &str) -> bool {
    mark(name, |t| t.session)
}

pub fn is_app_tool(name: &str) -> bool {
    is_view_tool(name)
        || is_session_tool(name)
        || name == crate::browser::READ_TOOL
        || name == crate::browser::CALL_TOOL
        || name == crate::term::bot::TOOL
        || name == crate::plugins::RUN_TOOL
}

const MODES: [(&str, Choice); 3] = [
    ("system", Choice::System),
    ("light", Choice::Light),
    ("dark", Choice::Dark),
];

const DENSITIES: [(&str, Density); 3] = [
    ("roomy", Density::Roomy),
    ("standard", Density::Standard),
    ("compact", Density::Compact),
];

const FEELS: [(&str, Feel); 4] = [
    ("standard", Feel::Standard),
    ("glass", Feel::Glass),
    ("crisp", Feel::Crisp),
    ("tint", Feel::Tint),
];

const DUE_FORMATS: [(&str, DueFormat); 2] =
    [("date", DueFormat::Date), ("relative", DueFormat::Relative)];
const CHAT_TIMES: [(&str, ChatTime); 2] = [
    ("relative", ChatTime::Relative),
    ("absolute", ChatTime::Absolute),
];

const SCENES: [(&str, Scene); 4] = [
    ("none", Scene::None),
    ("sky", Scene::Sky),
    ("forest", Scene::Forest),
    ("dusk", Scene::Dusk),
];

pub fn definitions() -> Vec<ToolDef> {
    api::definitions(Group::App)
}

pub fn summary(name: &str, args: &Value) -> Option<String> {
    match name {
        crate::term::groups::TOOL => Some(crate::term::groups::summary(args)),
        crate::term::bot::TOOL => Some(crate::term::bot::summary(args)),
        _ => malakt_ai::app_summary::summary(name, args),
    }
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    str_arg(args, key)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| say!("{key} が必要です", key))
}

#[derive(Default)]
struct Views {
    list: Vec<(AnyWindowHandle, WeakEntity<MainView>)>,
    local_at: u64,
    remote: Option<(u64, u64)>,
    tick: u64,
    pending: HashMap<u64, (u64, ViewAnswer)>,
    next: u64,
    asking: Option<Option<String>>,
}

type ViewAnswer = async_channel::Sender<Result<String, String>>;

impl Global for Views {}

pub fn register(window: AnyWindowHandle, view: WeakEntity<MainView>, cx: &mut App) {
    let views = cx.default_global::<Views>();
    views
        .list
        .retain(|(_, v)| v.entity_id() != view.entity_id() && v.upgrade().is_some());
    views.list.push((window, view));
    views.tick += 1;
    views.local_at = views.tick;
    if crate::ipc::is_child(cx) {
        cx.defer(|cx| {
            if target(cx).is_some() {
                crate::ipc::send_note(Some(0), "ai.view_used", json!({}), cx);
            }
        });
    }
}

pub fn init(cx: &mut App) {
    crate::ipc::on_note(REVEAL_SHELL, |_, _, cx| reveal_shell_in_target(cx), cx);
    crate::ipc::on_note(
        "ai.view_used",
        |_, from, cx| {
            let views = cx.default_global::<Views>();
            views.tick += 1;
            views.remote = Some((from, views.tick));
        },
        cx,
    );
    crate::ipc::on_note(
        "ai.view_tool",
        |body, from, cx| {
            let id = body.get("id").and_then(Value::as_u64).unwrap_or(0);
            let name = body.get("name").and_then(Value::as_str).unwrap_or_default();
            let args = body.get("args").cloned().unwrap_or(Value::Null);
            let of = body.get("of").and_then(Value::as_str).map(str::to_owned);
            let result = run_view_tool(name, &args, of, cx);
            let answer = match result {
                Ok(text) => json!({ "id": id, "ok": text }),
                Err(error) => json!({ "id": id, "error": error }),
            };
            if !crate::ipc::send_note(Some(from), "ai.view_done", answer, cx) {
                eprintln!("画面のツールの結果を、アプリに返せませんでした");
            }
        },
        cx,
    );
    crate::ipc::on_note(
        "ai.view_done",
        |body, from, cx| {
            let id = body.get("id").and_then(Value::as_u64).unwrap_or(0);
            let views = cx.default_global::<Views>();
            let Some((proc, answer)) = views.pending.remove(&id) else {
                return;
            };
            if proc != from {
                return;
            }
            let result = match (body.get("ok"), body.get("error")) {
                (Some(Value::String(text)), _) => Ok(text.clone()),
                (_, Some(Value::String(error))) => Err(error.clone()),
                _ => {
                    Err(say!("別のウィンドウから、画面のツールの結果を読めませんでした").to_owned())
                }
            };
            let _ = answer.try_send(result);
        },
        cx,
    );
    crate::ipc::on_child_gone(
        |proc, cx| {
            let views = cx.default_global::<Views>();
            if views.remote.is_some_and(|(p, _)| p == proc) {
                views.remote = None;
            }
            let gone: Vec<u64> = views
                .pending
                .iter()
                .filter(|(_, (p, _))| *p == proc)
                .map(|(id, _)| *id)
                .collect();
            for id in gone {
                if let Some((_, answer)) = views.pending.remove(&id) {
                    let _ = answer.try_send(Err(say!(
                        "画面のツールを動かしていたウィンドウが閉じられました"
                    )
                    .to_owned()));
                }
            }
        },
        cx,
    );
}

pub fn asking(cx: &mut App) -> Option<String> {
    cx.default_global::<Views>().asking.clone().flatten()
}

pub fn bot_asking(cx: &mut App) -> bool {
    cx.default_global::<Views>().asking.is_some()
}

fn runs_beside_the_tabs(name: &str, args: &Value) -> bool {
    name == crate::term::groups::TOOL
        || name == "browser" && args.get("action").and_then(Value::as_str) != Some("show")
}

pub fn run_view_tool_elsewhere(
    name: &str,
    args: &Value,
    of: Option<&str>,
    cx: &mut App,
) -> Option<async_channel::Receiver<Result<String, String>>> {
    if crate::ipc::is_child(cx) || runs_beside_the_tabs(name, args) {
        return None;
    }
    let views = cx.default_global::<Views>();
    let (proc, at) = views.remote?;
    if at < views.local_at {
        return None;
    }
    views.next += 1;
    let id = views.next;
    let (tx, rx) = async_channel::bounded(1);
    views.pending.insert(id, (proc, tx));
    let asked = json!({ "id": id, "name": name, "args": args, "of": of });
    if !crate::ipc::send_note(Some(proc), "ai.view_tool", asked, cx) {
        cx.default_global::<Views>().pending.remove(&id);
        return None;
    }
    Some(rx)
}

pub(crate) fn target(cx: &mut App) -> Option<(AnyWindowHandle, Entity<MainView>)> {
    let active = cx.active_window();
    let list: Vec<(AnyWindowHandle, Entity<MainView>)> = {
        let views = cx.default_global::<Views>();
        views.list.retain(|(_, v)| v.upgrade().is_some());
        views
            .list
            .iter()
            .filter_map(|(w, v)| Some((*w, v.upgrade()?)))
            .collect()
    };
    let list: Vec<_> = list
        .into_iter()
        .filter(|(_, v)| !v.read(cx).embedded && v.read(cx).hosted.is_none())
        .collect();
    list.iter()
        .find(|(w, _)| Some(*w) == active)
        .or_else(|| list.last())
        .cloned()
}

pub fn reveal_shell(window: &mut Window, cx: &mut App) {
    let here = window.window_handle();
    if let crate::ai::ShellPlace::Window(handle) = crate::ai::shared(cx).read(cx).shell_place {
        if handle == crate::ipc::win_ref(here, cx) {
            window.activate_window();
            return;
        }
    }
    let views: Vec<Entity<MainView>> = cx
        .default_global::<Views>()
        .list
        .iter()
        .filter(|(w, _)| *w == here)
        .filter_map(|(_, v)| v.upgrade())
        .collect();
    let own = views
        .into_iter()
        .find(|v| !v.read(cx).embedded && v.read(cx).hosted.is_none());
    match own {
        Some(view) => view.update(cx, |view, cx| view.reveal_shell(window, cx)),
        None => {
            if crate::ipc::is_child(cx) {
                crate::ipc::allow_foreground();
                if crate::ipc::send_note(Some(0), REVEAL_SHELL, json!({}), cx) {
                    return;
                }
            }
            reveal_shell_in_target(cx);
        }
    }
}

pub fn leave_settings(window: &Window, cx: &mut App) {
    let here = window.window_handle();
    let views: Vec<Entity<MainView>> = cx
        .default_global::<Views>()
        .list
        .iter()
        .filter(|(w, _)| *w == here)
        .filter_map(|(_, v)| v.upgrade())
        .collect();
    for view in views {
        view.update(cx, |view, cx| view.leave_settings(cx));
    }
}

const REVEAL_SHELL: &str = "ai.reveal_shell";

fn reveal_shell_in_target(cx: &mut App) {
    let Some((other, view)) = target(cx) else {
        return;
    };
    let _ = other.update(cx, |_, window, cx| {
        view.update(cx, |view, cx| view.reveal_shell(window, cx));
        let place = crate::ai::shared(cx).read(cx).shell_place;
        if place == crate::ai::ShellPlace::Docked {
            window.activate_window();
        }
    });
}

pub fn run_view_tool(
    name: &str,
    args: &Value,
    of: Option<String>,
    cx: &mut App,
) -> Result<String, String> {
    let (window, view) = target(cx).ok_or(say!("タスクのウィンドウが開いていません"))?;
    cx.default_global::<Views>().asking = Some(of);
    let result = window.update(cx, |_, window, cx| {
        view.update(cx, |this, cx| this.run_ai_tool(name, args, window, cx))
    });
    cx.default_global::<Views>().asking = None;
    result.map_err(|_| say!("タスクのウィンドウが閉じられました").to_owned())?
}

fn nav_json(nav: &Nav) -> Value {
    match nav {
        Nav::Home => json!("home"),
        Nav::All => json!("all"),
        Nav::Unfiled => json!("unfiled"),
        Nav::Workspace(id) => json!({"workspace_id": id}),
    }
}

fn status_name(status: Status) -> &'static str {
    status.as_str()
}

impl MainView {
    fn ai_pane_view(&self) -> Option<Entity<MainView>> {
        self.focused_child()
    }

    pub fn run_ai_tool(
        &mut self,
        name: &str,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        malakt_words::built_in(|| self.run_ai_tool_built_in(name, args, window, cx))
    }

    fn run_ai_tool_built_in(
        &mut self,
        name: &str,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        if matches!(
            name,
            "navigate" | "open_task" | "close_task" | "set_list_view" | "set_columns"
        ) {
            if let Some(child) = self.ai_pane_view() {
                let result = child.update(cx, |c, cx| c.pane_tool(name, args, window, cx));
                cx.notify();
                return result;
            }
            return self.pane_tool(name, args, window, cx);
        }
        let value = match name {
            "get_screen" => self.screen_json(cx),
            "set_panels" => self.ai_set_panels(args, window, cx)?,
            "pane" => self.ai_pane(args, window, cx)?,
            "open_dialog" => self.ai_open_dialog(args, window, cx)?,
            "list_plugins"
            | "set_plugin_enabled"
            | "plugin_folder"
            | "set_plugin_setting"
            | "set_plugin_default_folder"
            | "new_language_plugin" => self.ai_plugin_tool(name, args, window, cx)?,
            "open_window" => match str_arg(args, "kind").unwrap_or("main") {
                "main" => {
                    crate::open_main_window_anywhere(None, cx)
                        .map_err(|e| say!("ウィンドウを開けませんでした: {e}", e))?;
                    json!({"opened": true})
                }
                "pomodoro" => {
                    crate::pomodoro::show(cx);
                    json!({"opened": "pomodoro"})
                }
                "timer" => {
                    crate::timer::show(cx);
                    json!({"opened": "timer"})
                }
                other => {
                    return Err(say!(
                        "kind は main / pomodoro / timer のどれかです: {other}",
                        other
                    ))
                }
            },
            "set_on_top" => {
                let on = bool_arg(args, "on")?.ok_or(say!("on（true か false）が必要です"))?;
                let kind = crate::on_top::Kind::parse(str_arg(args, "window").unwrap_or("task"))?;
                if kind == crate::on_top::Kind::Task {
                    crate::on_top::set(window, on, cx)?;
                } else {
                    crate::on_top::set_kind(kind, None, on, cx)?;
                }
                json!({"window": kind.key(), "on_top": on})
            }
            "open_terminal" => self.ai_open_terminal(args, window, cx)?,
            "browser" => {
                let mut reveal = false;
                let value = crate::browser::run_tool(args, &mut reveal, cx)?;
                if reveal {
                    self.reveal_shell(window, cx);
                }
                value
            }
            crate::term::groups::TOOL => crate::term::groups::run_tool(args, cx)?,
            "lock" => match required(args, "action")? {
                "lock_now" => {
                    crate::db::lock_now(cx);
                    json!({"locked": true})
                }
                "enable" => {
                    self.enable_lock(window, cx);
                    json!({"asked": "OS の認証が出ています。通ると有効になります"})
                }
                "disable" => {
                    self.disable_lock(window, cx);
                    json!({"asked": "OS の認証が出ています。通ると無効になります"})
                }
                "set_options" => self.ai_set_lock_options(args, cx)?,
                other => return Err(say!("action が正しくありません: {other}", other)),
            },
            "set_app_options" => self.ai_set_options(args, cx)?,
            "update_now" => {
                if crate::update::ready_version(cx).is_none() {
                    return Err(say!("入れ替えられる新しいバージョンはまだありません").into());
                }
                crate::update::install_and_restart(cx)?;
                json!({"restarting": true})
            }
            "export_data" => {
                let path = export_path(args)?;
                if let Some(folder) = path.parent() {
                    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
                }
                let root = malakt_ai::safekeep::root();
                let kept = malakt_ai::safekeep::before_edit(&path, root.as_deref())?;
                let manifest = archive::export_to_path(&self.db.read(cx).store, &path)
                    .map_err(|e| e.to_string())?;
                cx.notify();
                let mut made =
                    json!({"path": path.display().to_string(), "tasks": manifest.counts.tasks});
                if let Some(folder) = kept {
                    made["copies"] = json!(malakt_ai::safekeep::note(&folder));
                }
                made
            }
            "import_data" => {
                let path = malakt_ai::tools::expand_dir(required(args, "path")?);
                let manifest = self
                    .write(cx, |s| archive::import_from_path(s, &path))
                    .ok_or_else(|| self.take_error(say!("取り込めませんでした")))?;
                json!({"tasks": manifest.counts.tasks})
            }
            "undo" | "redo" => {
                let redo = name == "redo";
                let done = self.db.update(cx, |db, cx| {
                    let done = if redo {
                        db.store.redo()
                    } else {
                        db.store.undo()
                    };
                    cx.notify();
                    done
                });
                let done = done.map_err(|e| e.to_string())?;
                cx.notify();
                json!({"done": done})
            }
            "find_icons" => {
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .map_or(30, |n| n.clamp(1, 100) as usize);
                json!(crate::icons::search(
                    required(args, "query")?,
                    None,
                    &[],
                    limit
                ))
            }
            "set_workspace_icon" => {
                let id = required(args, "id")?;
                let ws = self
                    .db
                    .read(cx)
                    .store
                    .workspace(id)
                    .map_err(|e| e.to_string())?;
                let pick = |key: &str, now: Option<String>| -> Result<Option<String>, String> {
                    match args.get(key) {
                        None => Ok(now),
                        Some(Value::Null) => Ok(None),
                        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
                        Some(Value::String(s)) => Ok(Some(s.trim().to_owned())),
                        Some(other) => Err(say!("{key} が正しくありません: {other}", key, other)),
                    }
                };
                let mut icon = pick("icon", ws.icon)?;
                let color = pick("color", ws.color)?;
                if let Some(path) = str_arg(args, "image_path").filter(|p| !p.trim().is_empty()) {
                    if args.get("icon").is_some() {
                        return Err(say!("icon と image_path は一緒に渡せません").into());
                    }
                    let path = malakt_ai::tools::expand_dir(path.trim());
                    let png = crate::icons::shrink_file(&path)?;
                    icon = Some(self.write(cx, |s| s.add_custom_icon(&png)).ok_or_else(|| {
                        self.take_error(say!("画像をアイコンにできませんでした"))
                    })?);
                }
                if let Some(icon) = &icon {
                    if !malakt_core::icon::is_custom(icon) && crate::icons::svg(icon).is_none() {
                        return Err(say!(
                            "アイコン「{icon}」はありません。find_icons で探してください",
                            icon
                        ));
                    }
                }
                let saved = self
                    .write(cx, |s| {
                        s.set_workspace_icon(id, icon.as_deref(), color.as_deref())
                    })
                    .ok_or_else(|| self.take_error(say!("アイコンを変えられませんでした")))?;
                json!({"id": saved.id, "icon": saved.icon, "color": saved.color})
            }
            "set_bot_icon" => {
                let id = required(args, "id")?;
                let bot = self
                    .db
                    .read(cx)
                    .store
                    .ai_bot(id)
                    .map_err(|e| e.to_string())?;
                let pick = |key: &str, now: Option<String>| -> Result<Option<String>, String> {
                    match args.get(key) {
                        None => Ok(now),
                        Some(Value::Null) => Ok(None),
                        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
                        Some(Value::String(s)) => Ok(Some(s.trim().to_owned())),
                        Some(other) => Err(say!("{key} が正しくありません: {other}", key, other)),
                    }
                };
                let mut icon = pick("icon", bot.icon)?;
                let color = pick("color", bot.color)?;
                if let Some(path) = str_arg(args, "image_path").filter(|p| !p.trim().is_empty()) {
                    if args.get("icon").is_some() {
                        return Err(say!("icon と image_path は一緒に渡せません").into());
                    }
                    let path = malakt_ai::tools::expand_dir(path.trim());
                    let png = crate::icons::shrink_file(&path)?;
                    icon = Some(self.write(cx, |s| s.add_custom_icon(&png)).ok_or_else(|| {
                        self.take_error(say!("画像をアイコンにできませんでした"))
                    })?);
                }
                if let Some(icon) = &icon {
                    if !malakt_core::icon::is_custom(icon) && crate::icons::svg(icon).is_none() {
                        return Err(say!(
                            "アイコン「{icon}」はありません。find_icons で探してください",
                            icon
                        ));
                    }
                }
                let patch = malakt_core::bots::BotPatch {
                    icon: Some(icon),
                    color: Some(color),
                    ..Default::default()
                };
                let saved = self
                    .write(cx, |s| s.update_ai_bot(id, &patch))
                    .ok_or_else(|| self.take_error(say!("bot のアイコンを変えられませんでした")))?;
                json!({"id": saved.id, "icon": saved.icon_name(), "color": saved.color})
            }
            "get_customization" => self.customization_json(cx),
            "list_fonts" => {
                let query = str_arg(args, "query").unwrap_or_default().to_lowercase();
                let fonts: Vec<String> = theme::fonts(cx)
                    .into_iter()
                    .filter(|f| f.to_lowercase().contains(query.trim()))
                    .take(200)
                    .collect();
                json!(fonts)
            }
            "apply_theme" => {
                let preset = self.find_theme(required(args, "name")?, cx)?;
                theme::apply_preset(&preset, window, cx)?;
                self.after_look_change(window, cx);
                json!({"applied": preset.name})
            }
            "save_theme" => {
                let name = required(args, "name")?.trim().to_owned();
                let mut presets = theme::own_presets(cx)?;
                if presets.iter().any(|p| p.name == name) {
                    return Err(say!("「{name}」という名前のテーマがもうあります", name));
                }
                presets.push(theme::current(&name, cx));
                self.ai_store_presets(presets, cx)?;
                json!({"saved": name})
            }
            "rename_theme" => {
                let name = required(args, "name")?;
                let new_name = required(args, "new_name")?.trim().to_owned();
                let mut presets = theme::own_presets(cx)?;
                if presets.iter().any(|p| p.name == new_name) {
                    return Err(say!(
                        "「{new_name}」という名前のテーマがもうあります",
                        new_name
                    ));
                }
                let preset = presets
                    .iter_mut()
                    .find(|p| p.name == name)
                    .ok_or_else(|| say!("自分のテーマに「{name}」はありません", name))?;
                preset.name = new_name.clone();
                self.ai_store_presets(presets, cx)?;
                json!({"renamed": new_name})
            }
            "delete_theme" => {
                let name = required(args, "name")?;
                let mut presets = theme::own_presets(cx)?;
                let before = presets.len();
                presets.retain(|p| p.name != name);
                if presets.len() == before {
                    return Err(say!("自分のテーマに「{name}」はありません", name));
                }
                self.ai_store_presets(presets, cx)?;
                json!({"deleted": name})
            }
            "apply_layout" => {
                let name = required(args, "name")?;
                let layout = Layout::PATTERNS
                    .iter()
                    .find(|l| l.name == name || l.name.replace(' ', "") == name.replace(' ', ""))
                    .ok_or_else(|| {
                        let all: Vec<_> = Layout::PATTERNS.iter().map(|l| l.name).collect();
                        say!(
                            "レイアウトは {choices} のどれかです: {name}",
                            choices = all.join(" / "),
                            name
                        )
                    })?;
                theme::apply_layout(layout, cx).map_err(|e| e.to_string())?;
                if layout
                    .chat
                    .is_some_and(|wanted| wanted != self.ai_docked(cx))
                {
                    self.toggle_ai(window, cx);
                }
                cx.notify();
                json!({"applied": layout.name})
            }
            "set_appearance" => self.ai_set_appearance(args, window, cx)?,
            "set_app_icon" => self.ai_set_app_icon(args, cx)?,
            other => return Err(say!("{other} というツールはありません", other)),
        };
        Ok(value.to_string())
    }

    fn take_error(&mut self, what: &str) -> String {
        match self.error.take() {
            Some(error) => error.to_string(),
            None => what.to_owned(),
        }
    }

    fn pane_tool(
        &mut self,
        name: &str,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let value = match name {
            "navigate" => {
                let to = required(args, "to")?;
                let nav = match to {
                    "home" => Nav::Home,
                    "all" => Nav::All,
                    "unfiled" => Nav::Unfiled,
                    id => {
                        self.db
                            .read(cx)
                            .store
                            .workspace(id)
                            .map_err(|e| e.to_string())?;
                        Nav::Workspace(id.to_owned())
                    }
                };
                self.go_here(nav, cx);
                json!({"shown": nav_json(&self.nav)})
            }
            "open_task" => {
                let id = required(args, "id")?;
                let task = self.db.read(cx).store.task(id).map_err(|e| e.to_string())?;
                self.open_panel(id, window, cx);
                json!({"opened": task.title})
            }
            "close_task" => {
                self.close_panel(cx);
                json!({"closed": true})
            }
            "set_list_view" => {
                self.ai_set_list_view(args, window, cx)?;
                self.list_json()
            }
            "set_columns" => {
                self.ai_set_columns(args, cx)?;
                columns_json(&self.columns)
            }
            other => return Err(say!("{other} というツールはありません", other)),
        };
        Ok(value.to_string())
    }

    fn list_json(&self) -> Value {
        let q = &self.query;
        json!({
            "tab": match q.tab {
                Tab::Open => "open",
                Tab::Closed => "closed",
                Tab::Others => "others",
            },
            "query": q.q,
            "status": q.status.map(status_name),
            "assignee": match &q.assignee {
                AssigneeFilter::All => Value::Null,
                AssigneeFilter::Me => json!("me"),
                AssigneeFilter::Unassigned => json!("unassigned"),
                AssigneeFilter::Person(id) => json!(id),
            },
            "priority": q.priority.map(|p| key_of(&PRIORITIES, p)),
            "category": q.category,
            "time": q.time.map(|f| key_of(&TIME_FILTERS, f)),
            "workspace": match &q.workspace {
                WorkspaceFilter::All => Value::Null,
                WorkspaceFilter::Unfiled => json!("unfiled"),
                WorkspaceFilter::Only(id) => json!(id),
            },
            "sort": key_of(&SORTS, q.sort),
            "descending": q.descending,
            "shown_tasks": self.visible.len(),
            "home_mine_only": self.due_mine,
        })
    }

    fn screen_json(&self, cx: &App) -> Value {
        let pane = self.ai_pane_view();
        let (nav, panel, list, columns) = match &pane {
            Some(child) => {
                let c = child.read(cx);
                (
                    c.nav.clone(),
                    c.panel.clone(),
                    c.list_json(),
                    columns_json(&c.columns),
                )
            }
            None => (
                self.nav.clone(),
                self.panel.clone(),
                self.list_json(),
                columns_json(&self.columns),
            ),
        };
        let session = self.ai_session.read(cx);
        let shell = match session.shell_place {
            crate::ai::ShellPlace::Closed => "closed",
            crate::ai::ShellPlace::Docked => "docked",
            crate::ai::ShellPlace::Window(_) => "window",
            crate::ai::ShellPlace::Pane(_) => "pane",
        };
        let chat = if session.chat_window.is_some() {
            "window"
        } else if self.ai_open {
            "docked"
        } else {
            "closed"
        };
        let terms = crate::term::shared(cx).read(cx);
        let shells: Vec<Value> = terms
            .profiles()
            .iter()
            .map(|p| json!({"id": p.id, "name": p.name}))
            .collect();
        let mut screen = json!({
            "shown": nav_json(&nav),
            "open_task_id": panel,
            "list": list,
            "columns": columns,
            "sidebar": !self.sidebar_hidden,
            "sidebar_width": self.sidebar_width,
            "detail_width": self.panel_width,
            "collapsed_workspace_ids": self.collapsed.iter().collect::<Vec<_>>(),
            "chat": chat,
            "shell": shell,
            "panes": self.layout.panes().len(),
            "pane_zoomed": self.layout.zoomed(),
            "pane_keys": self.pane_keys.code(),
            "settings_layout": self.settings_arrange.code(),
            "saved_pane_layouts": self.pane_presets.iter().map(|(n, _)| n).collect::<Vec<_>>(),
            "pane_layouts": malakt_core::panes::PRESETS.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            "lock_enabled": self.lock_enabled(cx),
            "lock": self.lock_json(cx),
            "reminders": crate::reminders::enabled(cx),
            "autostart": crate::autostart::enabled(cx),
            "auto_update": crate::update::enabled(cx),
            "early_update": crate::update::early(cx),
            "smart_update": crate::update::smart(cx),
            "update_ready": crate::update::ready_version(cx).map(|v| {
                malakt_update::commit_of(&v)
                    .map_or_else(|| v.to_string(), |_| malakt_update::title(&v))
            }),
            "terminal_shells": shells,
            "dialog_open": self.modal != Modal::None,
            "on_top": crate::on_top::states(self.on_top, cx),
        });
        add_app_options(&mut screen, cx);
        screen
    }

    fn ai_set_list_view(
        &mut self,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut q = self.query.clone();
        let people: Vec<_> = self.people.iter().map(|p| p.id.as_str()).collect();
        let workspaces: Vec<_> = self.workspaces.iter().map(|w| w.id.as_str()).collect();
        view_args::arrange_list(&mut q, args, &people, &self.categories, &workspaces)?;
        let mine = bool_arg(args, "home_mine_only")?;
        if q.q != self.query.q {
            let text = q.q.clone();
            self.inputs
                .search
                .update(cx, |s, cx| s.set_value(text, window, cx));
        }
        self.query = q;
        if let Some(mine) = mine {
            self.due_mine = mine;
        }
        self.reload(cx);
        Ok(())
    }

    fn ai_set_columns(&mut self, args: &Value, cx: &mut Context<Self>) -> Result<(), String> {
        self.change_columns(cx, |columns| arrange_columns(columns, args))
    }

    fn ai_set_panels(
        &mut self,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        use crate::state::{
            PANEL_MAX, PANEL_MIN, PANEL_WIDTH, SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH,
        };
        let sidebar = bool_arg(args, "sidebar")?;
        let sidebar_width = width_arg(args, "sidebar_width", SIDEBAR_MIN, SIDEBAR_MAX)?;
        let detail_width = width_arg(args, "detail_width", PANEL_MIN, PANEL_MAX)?;
        let chat = bool_arg(args, "chat")?;
        let shell = bool_arg(args, "shell")?;
        let mut expanded = Vec::new();
        if let Some(map) = args.get("expanded") {
            let map = map.as_object().ok_or(say!("expanded が正しくありません"))?;
            for (id, open) in map {
                let open = open
                    .as_bool()
                    .ok_or_else(|| say!("expanded の {id} が正しくありません", id))?;
                if !self.workspaces.iter().any(|w| w.id == *id) {
                    return Err(say!("ワークスペースが見つかりません: {id}", id));
                }
                expanded.push((id.clone(), open));
            }
        }
        if let Some(on) = sidebar {
            self.sidebar_hidden = !on;
            self.sidebar_open = on;
        }
        if let Some(width) = sidebar_width {
            self.set_sidebar_width(width.unwrap_or(SIDEBAR_WIDTH), cx);
        }
        if let Some(width) = detail_width {
            self.set_panel_width(width.unwrap_or(PANEL_WIDTH), cx);
        }
        for (id, open) in expanded {
            if self.collapsed.contains(&id) == open {
                self.toggle_collapsed(&id, cx);
            }
        }
        if let Some(shell) = shell {
            let place = self.ai_session.read(cx).shell_place;
            let elsewhere = shell
                && place != crate::ai::ShellPlace::Docked
                && crate::show_shell_home(crate::ai_tools::asking(cx), None, cx);
            match (shell, place) {
                (true, crate::ai::ShellPlace::Closed) if !elsewhere => {
                    self.ai_session.update(cx, |s, cx| {
                        s.put_shell(crate::ai::ShellPlace::Docked, None, cx);
                    })
                }
                (false, crate::ai::ShellPlace::Docked | crate::ai::ShellPlace::Pane(_)) => {
                    self.ai_session.update(cx, |s, cx| {
                        s.put_shell(crate::ai::ShellPlace::Closed, None, cx);
                    })
                }
                (false, crate::ai::ShellPlace::Window(handle)) => {
                    crate::ipc::window_op(handle, crate::ipc::WinOp::Close, cx);
                    self.ai_session.update(cx, |s, cx| {
                        s.put_shell(crate::ai::ShellPlace::Closed, None, cx);
                    });
                }
                _ => {}
            }
            if shell && !elsewhere && chat.is_none() && !self.ai_open {
                self.toggle_ai(window, cx);
            }
        }
        if let Some(chat) = chat {
            let window_handle = self.ai_session.read(cx).chat_window;
            if chat {
                if window_handle.is_none() && !self.ai_open {
                    self.toggle_ai(window, cx);
                }
            } else {
                if let Some(handle) = window_handle {
                    crate::ipc::window_op(handle, crate::ipc::WinOp::Close, cx);
                    self.ai_session
                        .update(cx, |s, cx| s.set_chat_window(None, cx));
                }
                if self.ai_open {
                    self.toggle_ai(window, cx);
                }
            }
        }
        cx.notify();
        Ok(json!({
            "sidebar": !self.sidebar_hidden,
            "sidebar_width": self.sidebar_width,
            "detail_width": self.panel_width,
            "chat": self.ai_open,
        }))
    }

    fn ai_pane(
        &mut self,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        use malakt_core::panes::{Action, Dir};
        let action = match required(args, "action")? {
            "split_right" => Action::Split(Dir::Right),
            "split_down" => Action::Split(Dir::Down),
            "close" => {
                if self.layout.panes().len() < 2 {
                    return Err(say!("ペインが 1 つだけなので閉じられません").into());
                }
                Action::Close
            }
            "zoom" => Action::Zoom,
            "focus_next" => Action::FocusNext,
            "focus_prev" => Action::FocusPrev,
            "focus_left" => Action::Focus(Dir::Left),
            "focus_right" => Action::Focus(Dir::Right),
            "focus_up" => Action::Focus(Dir::Up),
            "focus_down" => Action::Focus(Dir::Down),
            "swap_left" => Action::Swap(Dir::Left),
            "swap_right" => Action::Swap(Dir::Right),
            "swap_up" => Action::Swap(Dir::Up),
            "swap_down" => Action::Swap(Dir::Down),
            "duplicate" => Action::Duplicate,
            "pop_out" => Action::PopOut,
            "even" => Action::Even,
            "save_layout" => {
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|n| !n.is_empty());
                let saved = self.save_pane_preset(name, cx)?;
                return Ok(
                    json!({"saved": saved, "saved_pane_layouts": self.pane_presets.iter().map(|(n, _)| n).collect::<Vec<_>>()}),
                );
            }
            "rename_layout" => {
                let name = required(args, "name")?.trim().to_owned();
                let new_name = required(args, "new_name")?.trim().to_owned();
                self.rename_pane_preset(&name, &new_name, cx)?;
                return Ok(
                    json!({"saved_pane_layouts": self.pane_presets.iter().map(|(n, _)| n).collect::<Vec<_>>()}),
                );
            }
            "load_layout" => {
                let name = required(args, "name")?.trim();
                let text = malakt_core::panes::PRESETS
                    .iter()
                    .map(|(n, text)| (n.to_string(), text.to_string()))
                    .chain(self.pane_presets.iter().cloned())
                    .find(|(n, _)| n == name)
                    .map(|(_, text)| text)
                    .ok_or_else(|| say!("「{name}」という配置はありません", name))?;
                self.apply_pane_layout(&text, window, cx);
                if let Some(error) = self.error.take() {
                    return Err(error.to_string());
                }
                return Ok(json!({"panes": self.layout.panes().len()}));
            }
            "delete_layout" => {
                let name = required(args, "name")?.trim().to_owned();
                self.delete_pane_preset(&name, cx)?;
                return Ok(
                    json!({"saved_pane_layouts": self.pane_presets.iter().map(|(n, _)| n).collect::<Vec<_>>()}),
                );
            }
            other => return Err(say!("action が正しくありません: {other}", other)),
        };
        self.pane_action(action, window, cx);
        Ok(json!({"panes": self.layout.panes().len(), "zoomed": self.layout.zoomed()}))
    }

    fn ai_open_dialog(
        &mut self,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let name = required(args, "name")?;
        let workspace = || {
            str_arg(args, "workspace_id")
                .filter(|id| !id.is_empty())
                .ok_or_else(|| say!("workspace_id が必要です").to_owned())
        };
        match name {
            "notices" => {
                self.open_notices(cx);
                self.focus.focus(window, cx);
            }
            "keys" => self.open_keys(window, cx),
            "artifacts" => self.open_artifacts(window, cx),
            "workspace_settings" | "workspace_icon" => {
                let id = workspace()?;
                self.db
                    .read(cx)
                    .store
                    .workspace(id)
                    .map_err(|e| e.to_string())?;
                if name == "workspace_settings" {
                    self.open_workspace_settings(id, window, cx);
                } else {
                    self.modal = Modal::WorkspaceIcon(id.to_owned());
                    self.focus.focus(window, cx);
                }
            }
            "history" => {
                if self.panel.is_none() {
                    return Err(say!("変更履歴は、タスクを開いているときに出せます").into());
                }
                self.modal = Modal::History;
                self.focus.focus(window, cx);
            }
            "ticket" => {
                let id = str_arg(args, "task_id")
                    .filter(|id| !id.is_empty())
                    .ok_or(say!("task_id が必要です"))?;
                self.db.read(cx).store.task(id).map_err(|e| e.to_string())?;
                self.open_ticket_dialog(id, cx);
                self.focus.focus(window, cx);
            }
            other => return Err(say!("name が正しくありません: {other}", other)),
        }
        cx.notify();
        Ok(json!({"opened": name}))
    }

    fn ai_open_terminal(
        &mut self,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let shell = str_arg(args, "shell").filter(|s| !s.is_empty());
        if let Some(shell) = shell {
            let terms = crate::term::shared(cx).read(cx);
            if !terms.profiles().is_empty() && !terms.profiles().iter().any(|p| p.id == shell) {
                let ids: Vec<_> = terms.profiles().iter().map(|p| p.id.clone()).collect();
                return Err(say!(
                    "shell は {list} のどれかです: {shell}",
                    list = ids.join(" / "),
                    shell
                ));
            }
        }
        let before = crate::term::shared(cx).read(cx).tabs.len();
        match str_arg(args, "task_id").filter(|id| !id.is_empty()) {
            Some(id) => {
                self.db.read(cx).store.task(id).map_err(|e| e.to_string())?;
                self.open_terminal(Some(id), shell, window, cx);
            }
            None => self.open_terminal(None, shell, window, cx),
        }
        if let Some(error) = self.error.take() {
            return Err(error.to_string());
        }
        let terms = crate::term::shared(cx).read(cx);
        if let Some(error) = &terms.error {
            return Err(error.to_string());
        }
        if terms.tabs.len() <= before {
            return Err(say!("ターミナルを開けませんでした").into());
        }
        Ok(json!({"terminals": terms.tabs.len()}))
    }

    fn lock_json(&self, cx: &App) -> Value {
        json!({
            "enabled": self.lock_enabled(cx),
            "auto_lock_minutes": self.auto_lock(cx).unwrap_or(0),
            "locked_notices": self.locked_notices(cx).code(),
            "lock_screen_bot": self.lock_screen_bot(cx),
        })
    }

    fn ai_set_lock_options(
        &mut self,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let minutes = match args.get("auto_lock_minutes") {
            None | Some(Value::Null) => None,
            Some(value) => {
                let minutes = value
                    .as_u64()
                    .ok_or_else(|| say!("auto_lock_minutes は分数です: {value}", value))?;
                let choices = malakt_core::lock::AUTO_CHOICES;
                match u32::try_from(minutes) {
                    Ok(0) => Some(None),
                    Ok(m) if choices.contains(&m) => Some(Some(m)),
                    _ => {
                        return Err(say!(
                            "auto_lock_minutes は 0 / {list} のどれかです: {minutes}",
                            list = choices.map(|c| c.to_string()).join(" / "),
                            minutes
                        ))
                    }
                }
            }
        };
        let notices = match str_arg(args, "locked_notices") {
            None => None,
            Some(code) => Some(
                malakt_core::lock::LockedNotices::parse(code).ok_or_else(|| {
                    say!(
                        "locked_notices は title / hidden のどれかです: {code}",
                        code
                    )
                })?,
            ),
        };
        let bot = bool_arg(args, "lock_screen_bot")?;
        if minutes.is_none() && notices.is_none() && bot.is_none() {
            return Err(say!(
                "auto_lock_minutes か locked_notices か lock_screen_bot を渡してください"
            )
            .into());
        }
        if let Some(minutes) = minutes {
            if !self.set_auto_lock(minutes, cx) {
                return Err(
                    self.take_error(say!("自動でロックするまでの時間を保存できませんでした"))
                );
            }
        }
        if let Some(notices) = notices {
            if !self.set_locked_notices(notices, cx) {
                return Err(self.take_error(say!("ロック中の通知の設定を保存できませんでした")));
            }
        }
        if let Some(shows) = bot {
            if !self.set_lock_screen_bot(shows, cx) {
                return Err(self.take_error(say!("ロック画面の bot の設定を保存できませんでした")));
            }
        }
        Ok(self.lock_json(cx))
    }

    fn ai_set_options(&mut self, args: &Value, cx: &mut Context<Self>) -> Result<Value, String> {
        let reminders = bool_arg(args, "reminders")?;
        let autostart = bool_arg(args, "autostart")?;
        let auto_update = bool_arg(args, "auto_update")?;
        let early_update = bool_arg(args, "early_update")?;
        let smart_update = bool_arg(args, "smart_update")?;
        let keys = match str_arg(args, "pane_keys") {
            None => None,
            Some(code) => Some(
                malakt_core::panes::Keys::ALL
                    .into_iter()
                    .find(|k| k.code() == code)
                    .ok_or_else(|| say!("pane_keys は herdr / tmux のどれかです: {code}", code))?,
            ),
        };
        let arrange = match str_arg(args, "settings_layout") {
            None => None,
            Some(code) => Some(
                malakt_core::prefs::Arrange::ALL
                    .into_iter()
                    .find(|a| a.code() == code)
                    .ok_or_else(|| {
                        say!(
                            "settings_layout は columns / stacked / fold のどれかです: {code}",
                            code
                        )
                    })?,
            ),
        };
        let tabs_beside = bool_arg(args, "tabs_beside")?;
        let download_folder = text_or_none(args, "download_folder")?;
        let download_ask = bool_arg(args, "download_ask")?;
        let download_subfolder = text_or_none(args, "download_subfolder")?;
        let language = match str_arg(args, "language").map(str::trim) {
            None => None,
            Some("system") => Some(None),
            Some(code) => Some(Some(
                malakt_words::languages()
                    .into_iter()
                    .map(|l| l.code)
                    .find(|known| known == code)
                    .ok_or_else(|| {
                        let all: Vec<_> = malakt_words::languages()
                            .into_iter()
                            .map(|l| l.code)
                            .collect();
                        say!(
                            "language は system / {choices} のどれかです: {code}",
                            choices = all.join(" / "),
                            code
                        )
                    })?,
            )),
        };
        if download_folder.is_some() || download_ask.is_some() || download_subfolder.is_some() {
            let downloads = crate::downloads::shared(cx);
            let mut rules = downloads.read(cx).rules.clone();
            if let Some(folder) = download_folder {
                rules.folder = folder.map(|path| malakt_ai::tools::expand_dir(&path));
            }
            if let Some(ask) = download_ask {
                rules.ask = ask;
            }
            if let Some(pattern) = download_subfolder {
                rules.subfolder = pattern;
            }
            downloads.update(cx, |d, cx| d.set_rules(rules, cx))?;
        }
        if let Some(on) = tabs_beside {
            crate::term::shared(cx).update(cx, |terms, cx| terms.set_tabs_beside(on, cx));
        }
        if let Some(code) = language {
            self.error = None;
            self.set_language(code.as_deref(), cx);
            if let Some(error) = self.error.take() {
                return Err(error.to_string());
            }
        }
        if let Some(on) = autostart {
            crate::autostart::set_enabled(on, cx)?;
        }
        if let Some(on) = reminders {
            crate::reminders::set_enabled(on, cx)
                .map_err(|e| say!("リマインダーの設定を保存できませんでした: {e}", e))?;
        }
        if let Some(on) = auto_update {
            crate::update::set_enabled(on, cx)?;
        }
        if let Some(on) = early_update {
            crate::update::set_early(on, cx)?;
        }
        if let Some(on) = smart_update {
            crate::update::set_smart(on, cx)?;
        }
        if let Some(keys) = keys {
            self.set_pane_keys(keys, cx);
            if self.pane_keys != keys {
                return Err(self.take_error(say!("キー操作を保存できませんでした")));
            }
        }
        if let Some(arrange) = arrange {
            self.set_settings_arrange(arrange, cx);
            if self.settings_arrange != arrange {
                return Err(self.take_error(say!("設定の並べ方を保存できませんでした")));
            }
        }
        cx.refresh_windows();
        cx.notify();
        let mut now = json!({
            "reminders": crate::reminders::enabled(cx),
            "autostart": crate::autostart::enabled(cx),
            "auto_update": crate::update::enabled(cx),
            "early_update": crate::update::early(cx),
            "smart_update": crate::update::smart(cx),
            "pane_keys": self.pane_keys.code(),
            "settings_layout": self.settings_arrange.code(),
        });
        add_app_options(&mut now, cx);
        Ok(now)
    }

    fn find_theme(&self, name: &str, cx: &App) -> Result<Preset, String> {
        let own = theme::own_presets(cx)?;
        let recommended = Preset::recommended_with(&theme::fonts(cx));
        own.iter()
            .chain(&recommended)
            .find(|p| p.name == name)
            .or_else(|| {
                own.iter()
                    .chain(&recommended)
                    .find(|p| p.name.replace(' ', "") == name.replace(' ', ""))
            })
            .cloned()
            .ok_or_else(|| {
                let all: Vec<_> = own
                    .iter()
                    .chain(&recommended)
                    .map(|p| p.name.clone())
                    .collect();
                say!(
                    "テーマは {choices} のどれかです: {name}",
                    choices = all.join(" / "),
                    name
                )
            })
    }

    fn ai_store_presets(
        &mut self,
        presets: Vec<Preset>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        theme::set_own_presets(&presets, cx)?;
        self.own_presets = presets;
        self.preset_naming = None;
        cx.notify();
        Ok(())
    }

    fn after_look_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_color_pickers(window, cx);
        self.size_rows(cx);
        cx.notify();
    }

    fn customization_json(&self, cx: &App) -> Value {
        let look = theme::look(cx);
        let scene = match theme::scene(cx) {
            Scene::File(path) => json!(path.display().to_string()),
            other => json!(SCENES
                .iter()
                .find(|(_, s)| *s == other)
                .map_or("none", |(k, _)| k)),
        };
        let now = theme::current("", cx);
        let own = theme::own_presets(cx).unwrap_or_default();
        let recommended = Preset::recommended_with(&theme::fonts(cx));
        let current_theme = own
            .iter()
            .chain(&recommended)
            .find(|p| p.same_look(&now))
            .map(|p| p.name.clone());
        let chat = self.ai_docked(cx);
        let app = crate::app_look::current(cx).clone();
        let color = |slot: Slot| look.color(slot).map(|c| c.hex());
        json!({
            "mode": key_of(&MODES, theme::choice(cx)),
            "scene": scene,
            "clear": theme::clear(cx),
            "blur": theme::blur(cx),
            "cards": theme::cards(cx),
            "floating": theme::floating(cx),
            "overlay": theme::overlay(cx),
            "density": key_of(&DENSITIES, theme::density(cx)),
            "text_size": theme::text_zoom(cx).percent(),
            "feel": key_of(&FEELS, theme::feel(cx)),
            "due_format": key_of(&DUE_FORMATS, theme::due_format(cx)),
            "chat_time": key_of(&CHAT_TIMES, theme::chat_time(cx)),
            "fonts": crate::fonts::ui_list(cx),
            "mono_fonts": crate::fonts::mono_list(cx),
            "accent": color(Slot::Accent),
            "light_background": color(Slot::Light),
            "dark_background": color(Slot::Dark),
            "current_theme": current_theme,
            "recommended_themes": recommended.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
            "own_themes": own.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
            "layouts": Layout::PATTERNS.iter().map(|l| l.name).collect::<Vec<_>>(),
            "current_layout": Layout::PATTERNS.iter().find(|l| l.shown(chat, cx)).map(|l| l.name),
            "scenes": names(&SCENES),
            "modes": names(&MODES),
            "densities": names(&DENSITIES),
            "feels": names(&FEELS),
            "due_formats": names(&DUE_FORMATS),
            "chat_times": names(&CHAT_TIMES),
            "show_app_name": !app.hidden,
            "app_name": app.name,
            "app_icon": app.icon,
            "app_icon_color": app.color,
        })
    }

    fn ai_set_app_icon(&mut self, args: &Value, cx: &mut Context<Self>) -> Result<Value, String> {
        let now = crate::app_look::current(cx).clone();
        let pick = |key: &str, now: Option<String>| -> Result<Option<String>, String> {
            match args.get(key) {
                None => Ok(now),
                Some(Value::Null) => Ok(None),
                Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.trim().to_owned())),
                Some(other) => Err(say!("{key} が正しくありません: {other}", key, other)),
            }
        };
        let mut icon = pick("icon", now.icon)?;
        let mut color = pick("color", now.color)?;
        if let Some(path) = str_arg(args, "image_path").filter(|p| !p.trim().is_empty()) {
            if args.get("icon").is_some() {
                return Err(say!("icon と image_path は一緒に渡せません").into());
            }
            let path = malakt_ai::tools::expand_dir(path.trim());
            icon = Some(crate::app_look::add_image_file(&path, cx)?);
            color = None;
        }
        if icon.is_none() && args.get("color").is_some_and(|c| !c.is_null()) {
            icon = Some(crate::state::DEFAULT_WORKSPACE_ICON.to_owned());
        }
        crate::app_look::set_icon(icon.as_deref(), color.as_deref(), cx)?;
        cx.notify();
        let app = crate::app_look::current(cx);
        Ok(json!({"app_icon": app.icon, "app_icon_color": app.color}))
    }

    fn ai_set_appearance(
        &mut self,
        args: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let mode = str_arg(args, "mode")
            .map(|m| parse_in(&MODES, m, "mode"))
            .transpose()?;
        let scene = match str_arg(args, "scene").map(str::trim) {
            None => None,
            Some(key) => match SCENES.iter().find(|(k, _)| *k == key) {
                Some((_, scene)) => Some(scene.clone()),
                None => {
                    let path = malakt_ai::tools::expand_dir(key);
                    if !path.is_file() {
                        return Err(say!("scene は none / sky / forest / dusk か、画像ファイルの場所です（ファイルが見つかりません: {key}）", key));
                    }
                    Some(Scene::File(path))
                }
            },
        };
        let number = |key: &str, max: u64| -> Result<Option<u8>, String> {
            match args.get(key) {
                None => Ok(None),
                Some(v) => v
                    .as_u64()
                    .filter(|n| *n <= max)
                    .map(|n| Some(n as u8))
                    .ok_or_else(|| say!("{key} は 0〜{max} の整数です: {v}", key, max, v)),
            }
        };
        let clear = number("clear", u64::from(theme::MAX_CLEAR))?;
        let blur = number("blur", 100)?;
        let cards = bool_arg(args, "cards")?;
        let floating = bool_arg(args, "floating")?;
        let overlay = bool_arg(args, "overlay")?;
        let density = str_arg(args, "density")
            .map(|d| parse_in(&DENSITIES, d, "density"))
            .transpose()?;
        let text_size = match args.get("text_size") {
            None => None,
            Some(v) => Some(
                v.as_u64()
                    .filter(|n| {
                        (u64::from(theme::TextZoom::MIN)..=u64::from(theme::TextZoom::MAX))
                            .contains(n)
                    })
                    .map(|n| theme::TextZoom::new(n as u16))
                    .ok_or_else(|| {
                        say!(
                            "text_size は {min}〜{max} の整数です: {v}",
                            min = theme::TextZoom::MIN,
                            max = theme::TextZoom::MAX,
                            v
                        )
                    })?,
            ),
        };
        let feel = str_arg(args, "feel")
            .map(|f| parse_in(&FEELS, f, "feel"))
            .transpose()?;
        let due_format = str_arg(args, "due_format")
            .map(|f| parse_in(&DUE_FORMATS, f, "due_format"))
            .transpose()?;
        let chat_time = str_arg(args, "chat_time")
            .map(|f| parse_in(&CHAT_TIMES, f, "chat_time"))
            .transpose()?;
        let installed = theme::fonts(cx);
        let find = |name: &str| -> Result<String, String> {
            let name = name.trim();
            installed
                .iter()
                .find(|f| *f == name)
                .or_else(|| installed.iter().find(|f| f.eq_ignore_ascii_case(name)))
                .cloned()
                .ok_or_else(|| {
                    say!(
                        "書体「{name}」はこの PC にありません。list_fonts で探してください",
                        name
                    )
                })
        };
        let list = |key: &str| -> Result<Option<Option<Vec<String>>>, String> {
            match args.get(key) {
                None => Ok(None),
                Some(Value::Null) => Ok(Some(None)),
                Some(Value::Array(items)) => {
                    let names = items
                        .iter()
                        .map(|item| match item {
                            Value::String(name) => find(name),
                            other => Err(say!("{key} が正しくありません: {other}", key, other)),
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(Some((!names.is_empty()).then_some(names)))
                }
                Some(other) => Err(say!("{key} が正しくありません: {other}", key, other)),
            }
        };
        let mut fonts = list("fonts")?;
        match args.get("font") {
            None => {}
            Some(Value::Null) => fonts = Some(None),
            Some(Value::String(s)) if s.trim().is_empty() || s.trim() == theme::DEFAULT_FONT => {
                fonts = Some(None)
            }
            Some(Value::String(s)) => fonts = Some(Some(vec![find(s)?])),
            Some(other) => return Err(say!("font が正しくありません: {other}", other)),
        }
        let mono_fonts = list("mono_fonts")?;
        let show_app_name = bool_arg(args, "show_app_name")?;
        let app_name = match args.get("app_name") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::String(s)) => Some(Some(s.trim().to_owned()).filter(|s| !s.is_empty())),
            Some(other) => return Err(say!("app_name が正しくありません: {other}", other)),
        };
        let mut colors = Vec::new();
        for (key, slot) in [
            ("accent", Slot::Accent),
            ("light_background", Slot::Light),
            ("dark_background", Slot::Dark),
        ] {
            match args.get(key) {
                None => {}
                Some(Value::Null) => colors.push((slot, None)),
                Some(Value::String(s)) => colors.push((
                    slot,
                    Some(
                        theme::Color::parse(s.trim())
                            .ok_or_else(|| say!("{key} は #rrggbb の色です: {s}", key, s))?,
                    ),
                )),
                Some(other) => return Err(say!("{key} が正しくありません: {other}", key, other)),
            }
        }
        let core = |e: malakt_core::Error| e.to_string();
        if let Some(mode) = mode {
            theme::set(mode, window, cx).map_err(core)?;
        }
        if let Some(scene) = scene {
            theme::set_scene(scene, cx)?;
        }
        if let Some(clear) = clear {
            theme::set_clear(clear, cx).map_err(core)?;
        }
        if let Some(blur) = blur {
            theme::set_blur(blur, cx)?;
        }
        if let Some(on) = cards {
            theme::set_cards(on, cx).map_err(core)?;
        }
        if let Some(on) = floating {
            theme::set_floating(on, cx).map_err(core)?;
        }
        if let Some(on) = overlay {
            theme::set_overlay(on, cx).map_err(core)?;
        }
        if let Some(density) = density {
            theme::set_density(density, cx).map_err(core)?;
        }
        if let Some(zoom) = text_size {
            theme::set_text_zoom(zoom, cx).map_err(core)?;
        }
        if let Some(feel) = feel {
            theme::set_feel(feel, cx).map_err(core)?;
        }
        if let Some(format) = due_format {
            theme::set_due_format(format, cx).map_err(core)?;
        }
        if let Some(kind) = chat_time {
            theme::set_chat_time(kind, cx).map_err(core)?;
        }
        if let Some(fonts) = fonts {
            theme::set_fonts(&fonts.unwrap_or_default(), cx).map_err(core)?;
        }
        if let Some(fonts) = mono_fonts {
            theme::set_mono_fonts(fonts.as_deref(), cx).map_err(core)?;
        }
        for (slot, color) in colors {
            theme::set_color(slot, color, cx).map_err(core)?;
        }
        if let Some(show) = show_app_name {
            crate::app_look::set_hidden(!show, cx)?;
        }
        if let Some(name) = app_name {
            crate::app_look::set_name(name.as_deref(), cx)?;
        }
        if let Some(error) = theme::take_failure(cx) {
            self.after_look_change(window, cx);
            return Err(error);
        }
        self.after_look_change(window, cx);
        Ok(self.customization_json(cx))
    }
}

impl Session {
    pub fn run_setting_tool(
        &mut self,
        name: &str,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        malakt_words::built_in(|| self.run_setting_tool_built_in(name, args, cx))
    }

    fn run_setting_tool_built_in(
        &mut self,
        name: &str,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        match name {
            "get_ai_settings" => {}
            "react_to_message" => {
                let emoji = args
                    .get("emoji")
                    .and_then(Value::as_str)
                    .ok_or(say!("emoji が必要です"))?;
                return self.bot_react(emoji, cx);
            }
            "read_context_pool" => {
                return malakt_ai::compact::read_pool(self.pool_turns(), &self.pool_rules, args)
            }
            "compact_context" => {
                let point = malakt_ai::compact::squeeze_point(self.pool_turns());
                if point == 0 {
                    return Err(say!("詰める前のやり取りがありません").into());
                }
                self.squeezed = point;
                return Ok(format!(
                    "ここより前の {point} 件のやり取りを、話題ごとの見出しと番号だけにしました。次の送信から使います。元の全文はコンテキストプールにあります。"
                ));
            }
            "set_ai_settings" => self.ai_set_settings(args, cx)?,
            malakt_ai::permit::AUTO_RULES => {
                crate::db::shared(cx).update(cx, |db, cx| {
                    let changed = Autonomy::change_saved(&mut db.store, args);
                    cx.notify();
                    changed
                })?;
            }
            "check_github" => {
                if !self.watch.enabled {
                    return Err(tell(malakt_ai::watched::OFF).into());
                }
                if !self.check_github(cx) {
                    return Err(tell(malakt_ai::watched::BUSY).into());
                }
                return Ok(json!({"started": true}).to_string());
            }
            other => return Err(say!("{other} というツールはありません", other)),
        }
        let mut settings = self.settings_json(cx);
        let catcher = crate::catch::shared(cx).read(cx);
        settings["catch_os"] = json!(catcher.os);
        settings["catch_browser"] = json!(catcher.browser);
        settings["catch_os_state"] = json!(catcher
            .state
            .label()
            .or((catcher.state == crate::catch::State::Unsupported)
                .then_some(say!("この OS では受け取れない"))));
        Ok(settings.to_string())
    }

    fn settings_json(&self, cx: &App) -> Value {
        let shared = crate::ai::shared(cx);
        let app = if self.worker { shared.read(cx) } else { self };
        json!({
            "provider": self.provider.as_str(),
            "providers": self.providers().iter().map(|p| json!({"id": p.as_str(), "name": p.label()})).collect::<Vec<_>>(),
            "model": self.model(),
            "listed_models": self.listed.iter().map(|m| m.to_string()).collect::<Vec<_>>(),
            "effort": self.effort.as_str(),
            "efforts": self.effort_choices().iter().map(|e| e.as_str()).collect::<Vec<_>>(),
            "routing_model": if self.coordinator_set() { self.coordinator_model() } else { String::new() },
            "arrange": app.arrange,
            "track": app.track,
            "browser_links": app.browser_links,
            "slack_browser": app.slack_browser,
            "watch_enabled": app.watch.enabled,
            "watch_minutes": app.watch.minutes,
            "watch_instruction": app.watch.instruction,
            "auto_run": self.auto_run,
            "auto_rules": Autonomy::load(&crate::db::shared(cx).read(cx).store).unwrap_or_default(),
        })
    }

    pub(crate) fn put_settings(&mut self, patch: &SettingsPatch, cx: &mut Context<Self>) {
        for (switch, on) in &patch.switches {
            match *switch {
                settings::ARRANGE => self.set_arrange(*on, cx),
                settings::TRACK => self.set_track(*on, cx),
                settings::BROWSER_LINKS => self.set_browser_links(*on, cx),
                settings::SLACK_BROWSER => self.set_slack_browser(*on, cx),
                _ => {}
            }
        }
        let watch = patch.watch(&self.watch);
        if watch != self.watch {
            self.set_watch(watch, cx);
        }
    }

    pub(crate) fn holds_settings(&self, patch: &SettingsPatch) -> bool {
        let kept = |(switch, on): &(Switch, bool)| {
            let now = match *switch {
                settings::ARRANGE => self.arrange,
                settings::TRACK => self.track,
                settings::BROWSER_LINKS => self.browser_links,
                settings::SLACK_BROWSER => self.slack_browser,
                settings::AUTO_RUN => self.auto_run,
                _ => return true,
            };
            now == *on
        };
        patch.switches.iter().all(kept) && patch.watch(&self.watch) == self.watch
    }

    fn in_app_settings(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        if !self.worker {
            change(self, cx);
            return;
        }
        let error = crate::ai::shared(cx).update(cx, |app, cx| {
            app.error = None;
            change(app, cx);
            self.coordinators = app.coordinators.clone();
            self.browser_links = app.browser_links;
            self.slack_browser = app.slack_browser;
            app.error.clone()
        });
        self.error = error.or(self.error.take());
    }

    fn ai_set_settings(&mut self, args: &Value, cx: &mut Context<Self>) -> Result<(), String> {
        let provider = str_arg(args, "provider")
            .map(|p| {
                let wanted = p.trim().to_lowercase().replace([' ', '-'], "_");
                self.providers()
                    .into_iter()
                    .find(|x| {
                        x.as_str().replace('-', "_") == wanted
                            || x.label().to_lowercase() == p.trim().to_lowercase()
                    })
                    .ok_or_else(|| {
                        let all = self.providers();
                        let all: Vec<_> = all.iter().map(|x| x.as_str()).collect();
                        say!(
                            "provider は {choices} のどれかです: {p}",
                            choices = all.join(" / "),
                            p
                        )
                    })
            })
            .transpose()?;
        let model = str_arg(args, "model").map(str::trim);
        if model == Some("") {
            return Err(say!("model が空です").into());
        }
        let effort = str_arg(args, "effort")
            .map(|e| {
                let to = self.choice_of(provider.unwrap_or(self.provider), model);
                let offered = self.efforts_of(&to, cx);
                offered
                    .iter()
                    .find(|x| x.as_str() == e.trim())
                    .copied()
                    .or((e.trim() == malakt_ai::Effort::Default.as_str())
                        .then_some(malakt_ai::Effort::Default))
                    .ok_or_else(|| {
                        let all: Vec<_> = offered.iter().map(|x| x.as_str()).collect();
                        say!(
                            "effort は {choices} のどれかです: {e}",
                            choices = all.join(" / "),
                            e
                        )
                    })
            })
            .transpose()?;
        let routing = str_arg(args, "routing_model").map(str::trim);
        let patch = SettingsPatch::from_args(args)?;
        let ai_shell = shell_arg(args, "ai_shell", cx)?;
        let acp_shell = shell_arg(args, "acp_shell", cx)?;
        let agent_shell = shell_arg(args, "agent_shell", cx)?;
        let usage_shell = shell_arg(args, "usage_shell", cx)?;
        self.error = None;
        let terms = crate::term::shared(cx);
        if let Some(id) = ai_shell {
            terms.update(cx, |t, cx| t.set_ai_profile(id.as_deref(), cx));
        }
        if let Some(id) = acp_shell {
            terms.update(cx, |t, cx| t.set_acp_profile(id.as_deref(), cx));
        }
        if let Some(id) = usage_shell {
            terms.update(cx, |t, cx| t.set_usage_profile(id.as_deref(), cx));
        }
        if let Some(provider) = provider {
            self.set_provider(provider, cx);
        }
        if let Some(id) = agent_shell {
            self.set_agent_profile(id.as_deref(), cx);
        }
        if let Some(model) = model {
            self.set_model(model, cx);
        }
        if let Some(effort) = effort {
            self.set_effort(effort, cx);
        }
        let provider = self.provider;
        self.in_app_settings(cx, |app, cx| {
            if let Some(routing) = routing {
                app.keep_coordinator(provider, (!routing.is_empty()).then_some(routing), cx);
            }
            app.put_settings(&patch, cx);
        });
        if let Some(on) = patch.on(settings::AUTO_RUN) {
            self.set_auto_run(on, cx);
        }
        let catcher = crate::catch::shared(cx);
        for cmd in [
            patch
                .on(settings::CATCH_OS)
                .map(|on| crate::catch::Cmd::SetOs { on }),
            patch
                .on(settings::CATCH_BROWSER)
                .map(|on| crate::catch::Cmd::SetBrowser { on }),
        ]
        .into_iter()
        .flatten()
        {
            catcher.update(cx, |c, cx| c.act(cmd, cx));
        }
        if let Some(error) = catcher.read(cx).error.clone() {
            return Err(error.to_string());
        }
        match self.error.take() {
            Some(error) => Err(error.to_string()),
            None => Ok(()),
        }
    }
}

fn text_or_none(args: &Value, key: &str) -> Result<Option<Option<String>>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(text)) => {
            let text = text.trim();
            Ok(Some((!text.is_empty()).then(|| text.to_owned())))
        }
        Some(other) => Err(say!("{key} が正しくありません: {other}", key, other)),
    }
}

fn shell_arg(args: &Value, key: &str, cx: &App) -> Result<Option<Option<String>>, String> {
    let wanted = text_or_none(args, key)?;
    let profiles = crate::term::shared(cx).read(cx).profiles();
    if let Some(Some(id)) = &wanted {
        if !profiles.is_empty() && !profiles.iter().any(|p| &p.id == id) {
            let all: Vec<_> = profiles.iter().map(|p| p.id.as_str()).collect();
            return Err(say!(
                "{key} は {choices} のどれかです: {id}",
                key,
                choices = all.join(" / "),
                id
            ));
        }
    }
    Ok(wanted)
}

fn add_app_options(out: &mut Value, cx: &App) {
    let rules = &crate::downloads::shared(cx).read(cx).rules;
    out["tabs_beside"] = json!(crate::term::shared(cx).read(cx).tabs_beside);
    out["download_folder"] = json!(rules.folder);
    out["download_ask"] = json!(rules.ask);
    out["download_subfolder"] = json!(rules.subfolder);
    out["language"] = json!(crate::language::chosen(cx).unwrap_or_else(|| "system".into()));
}

#[cfg(test)]
mod tests {
    use super::{
        confirmation_text, definitions, is_app_tool, key_of, needs_confirmation, parse_in, summary,
        Choice, Density, DueFormat, Feel, Scene, DENSITIES, DUE_FORMATS, FEELS, MODES, SCENES,
        SORTS,
    };
    use malakt_ai::view_args::COLUMNS;
    use malakt_core::{columns::Column, view::Sort};
    use serde_json::json;

    #[test]
    fn every_app_tool_is_defined_once_with_a_closed_schema_and_a_summary() {
        let tools = definitions();
        let mut all: Vec<_> = tools.iter().map(|t| t.name.clone()).collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), tools.len());
        let core: Vec<_> = malakt_ai::tools::definitions()
            .iter()
            .map(|t| t.name.clone())
            .collect();
        for tool in &tools {
            assert!(!core.contains(&tool.name), "{}", tool.name);
            assert!(is_app_tool(&tool.name), "{}", tool.name);
            assert_eq!(tool.schema["additionalProperties"], false, "{}", tool.name);
            assert!(summary(&tool.name, &json!({})).is_some(), "{}", tool.name);
        }
    }

    #[test]
    fn app_enums_match_the_code() {
        let tools = definitions();
        let schema = |tool: &str| {
            tools
                .iter()
                .find(|t| t.name == tool)
                .map(|t| t.schema["properties"].clone())
                .unwrap()
        };
        let list = |v: &serde_json::Value| -> Vec<String> {
            v["enum"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_str().unwrap().to_owned())
                .collect()
        };
        let owned =
            |names: Vec<&str>| -> Vec<String> { names.into_iter().map(String::from).collect() };
        let view = schema("set_list_view");
        assert_eq!(list(&view["sort"]), owned(super::names(&SORTS)));
        let columns = schema("set_columns");
        let column = &columns["columns"]["items"]["properties"]["column"];
        assert_eq!(list(column), owned(super::names(&COLUMNS)));
        assert_eq!(
            list(&columns["order"]["items"]),
            owned(super::names(&COLUMNS))
        );
        let look = schema("set_appearance");
        assert_eq!(list(&look["mode"]), owned(super::names(&MODES)));
        assert_eq!(list(&look["density"]), owned(super::names(&DENSITIES)));
        assert_eq!(list(&look["feel"]), owned(super::names(&FEELS)));
        assert_eq!(list(&look["due_format"]), owned(super::names(&DUE_FORMATS)));
        let on_top = schema("set_on_top");
        assert_eq!(
            list(&on_top["window"]),
            owned(crate::on_top::Kind::ALL.iter().map(|k| k.key()).collect())
        );
        let clear = &look["clear"];
        assert_eq!(clear["maximum"], json!(crate::theme::MAX_CLEAR));
    }

    #[test]
    fn only_destructive_app_tools_ask_first() {
        assert!(needs_confirmation("delete_theme", &json!({"name": "a"})));
        assert!(needs_confirmation(
            "import_data",
            &json!({"path": "/x.zip"})
        ));
        assert!(needs_confirmation(
            "set_ai_settings",
            &json!({"auto_run": true})
        ));
        assert!(!needs_confirmation(
            "set_ai_settings",
            &json!({"auto_run": false})
        ));
        assert!(!needs_confirmation(
            "set_ai_settings",
            &json!({"model": "m"})
        ));
        assert!(!needs_confirmation("apply_theme", &json!({"name": "標準"})));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("out.zip");
        let args = json!({"path": file.display().to_string()});
        assert!(!needs_confirmation("export_data", &args));
        std::fs::write(&file, b"x").unwrap();
        assert!(needs_confirmation("export_data", &args));
        assert!(confirmation_text("export_data", &args).contains("out.zip"));
    }

    #[test]
    fn names_map_both_ways() {
        for (key, sort) in SORTS {
            assert_eq!(key_of(&SORTS, sort), key);
            assert_eq!(parse_in(&SORTS, key, "sort").unwrap(), sort);
        }
        assert!(parse_in(&SORTS, "random", "sort")
            .unwrap_err()
            .contains("due / priority"));
        assert_eq!(Sort::ALL.len(), SORTS.len());
        assert_eq!(Column::ALL.len(), COLUMNS.len());
        assert_eq!(Density::ALL.len(), DENSITIES.len());
        assert_eq!(Feel::ALL.len(), FEELS.len());
        assert_eq!(DueFormat::ALL.len(), DUE_FORMATS.len());
        for (key, format) in DUE_FORMATS {
            assert_eq!(key, format.key());
        }
        assert_eq!(Choice::ALL.len(), MODES.len());
        assert_eq!(Scene::BUNDLED.len(), SCENES.len());
    }

    #[test]
    fn every_row_of_the_settings_screen_has_a_tool_or_is_left_to_the_user() {
        let mut tools = definitions();
        tools.extend(malakt_ai::tools::definitions());
        let catalog = malakt_screens::settings_catalog();
        let rows = catalog
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|page| page["sections"].as_array().unwrap())
            .flat_map(|section| section["rows"].as_array().unwrap());
        for row in rows {
            let id = row["id"].as_str().unwrap();
            let Some(changes) = changed_by(id) else {
                panic!("{id}: 設定の行を足したら、変えるツールをここに書く");
            };
            for (name, arg) in changes {
                let tool = tools.iter().find(|t| t.name == *name);
                let tool = tool.unwrap_or_else(|| panic!("{id}: {name}"));
                assert!(
                    arg.is_empty() || !tool.schema["properties"][*arg].is_null(),
                    "{id}: {name} {arg}"
                );
            }
        }
    }

    fn changed_by(row: &str) -> Option<&'static [(&'static str, &'static str)]> {
        const USER_ONLY: &[(&str, &str)] = &[];
        Some(match row {
            "Language" => &[("set_app_options", "language")],
            "Themes" => &[("apply_theme", "name"), ("save_theme", "name")],
            "Layouts" => &[("apply_layout", "name")],
            "Scene" => &[("set_appearance", "scene")],
            "Clear" => &[("set_appearance", "clear")],
            "Blur" => &[("set_appearance", "blur")],
            "Font" => &[("set_appearance", "fonts")],
            "MonoFont" => &[("set_appearance", "mono_fonts")],
            "Accent" => &[("set_appearance", "accent")],
            "Light" => &[("set_appearance", "light_background")],
            "Dark" => &[("set_appearance", "dark_background")],
            "TextZoom" => &[("set_appearance", "text_size")],
            "Density" => &[("set_appearance", "density")],
            "Feel" => &[("set_appearance", "feel")],
            "ChatTime" => &[("set_appearance", "chat_time")],
            "Cards" => &[("set_appearance", "cards")],
            "Float" => &[("set_appearance", "floating")],
            "SettingsArrange" => &[("set_app_options", "settings_layout")],
            "AppNameShown" => &[("set_appearance", "show_app_name")],
            "AppName" => &[("set_appearance", "app_name")],
            "AppIcon" => &[("set_app_icon", "icon")],
            "Autostart" => &[("set_app_options", "autostart")],
            "Version" => &[("update_now", "")],
            "AutoUpdate" => &[("set_app_options", "auto_update")],
            "EarlyUpdate" => &[("set_app_options", "early_update")],
            "SmartUpdate" => &[("set_app_options", "smart_update")],
            "NewWindow" | "Pomodoro" | "Timer" => &[("open_window", "kind")],
            "Download0" => &[("set_app_options", "download_folder")],
            "Download1" => &[("set_app_options", "download_ask")],
            "Download2" => &[("set_app_options", "download_subfolder")],
            "TabsBeside" => &[("set_app_options", "tabs_beside")],
            "Export" => &[("export_data", "path")],
            "Import" => &[("import_data", "path")],
            "TaskStatus" => &[("set_task_preferences", "status")],
            "TaskPriority" => &[("set_task_preferences", "priority")],
            "TaskAssignee" => &[("set_task_preferences", "assignee")],
            "TaskDue" => &[("set_task_preferences", "due")],
            "TaskWorkspace" => &[("set_task_preferences", "workspace_id")],
            "TaskRemember" => &[("set_task_preferences", "remember_quick")],
            "TaskAllDone" => &[("set_task_preferences", "all_done_completes")],
            "DueFormat" => &[("set_appearance", "due_format")],
            "TimeBasis" => &[("set_time_basis", "basis")],
            "StatsPeriod" => &[("set_task_preferences", "stats_period")],
            "StatsWeek" => &[("set_task_preferences", "stats_week")],
            "WorkspaceFirst" => &[("set_task_preferences", "workspace_first")],
            "WorkspaceAiIcon" => &[("set_task_preferences", "workspace_ai_icon")],
            "WorkspaceSettings" => &[("update_workspace_settings", "id")],
            "AiBots" => &[("create_ai_bot", ""), ("update_ai_bot", "")],
            "AiService" => &[("set_ai_settings", "provider")],
            "AiModel" => &[("set_ai_settings", "model")],
            "AiEffort" => &[("set_ai_settings", "effort")],
            "AiCoordinator" => &[("set_ai_settings", "routing_model")],
            "AiShell" => &[("set_ai_settings", "ai_shell")],
            "AiAcpShell" => &[("set_ai_settings", "acp_shell")],
            "AiAgentShell" => &[("set_ai_settings", "agent_shell")],
            "AiUsageShell" => &[("set_ai_settings", "usage_shell")],
            "AiAutoRun" => &[("set_ai_settings", "auto_run")],
            "AiAutonomy" => &[("set_auto_rules", "level")],
            "AiArrange" => &[("set_ai_settings", "arrange")],
            "AiTrack" => &[("set_ai_settings", "track")],
            "AiBrowserLinks" => &[("set_ai_settings", "browser_links")],
            "AiSlackBrowser" => &[("set_ai_settings", "slack_browser")],
            "AiRules" => &[("create_ai_skill", ""), ("update_ai_skill", "")],
            "AiRoutines" => &[("create_routine", ""), ("update_routine", "")],
            "AiSchedules" => &[("create_schedule", ""), ("update_schedule", "")],
            "AiWatch" => &[("set_ai_settings", "watch_enabled")],
            "AiWatchMinutes" => &[("set_ai_settings", "watch_minutes")],
            "AiWatchInstruction" => &[("set_ai_settings", "watch_instruction")],
            "AiCatchOs" => &[("set_ai_settings", "catch_os")],
            "AiCatchBrowser" => &[("set_ai_settings", "catch_browser")],
            "AiCatchRules" => &[("create_catch_rule", ""), ("update_catch_rule", "")],
            "NoticeKeep" => &[("set_notice_keep", "keep")],
            "AlertTimed" => &[("set_due_alerts", "timed_minutes")],
            "AlertDate" => &[("set_due_alerts", "date_days")],
            "AlertHour" => &[("set_due_alerts", "hour")],
            "Reminders" => &[("set_app_options", "reminders")],
            "DoneOn" => &[("set_done_notices", "enabled")],
            "DoneWhen" => &[("set_done_notices", "when")],
            "DoneRoles" => &[("set_done_notices", "roles")],
            "DonePeople" => &[("set_done_notices", "muted_people")],
            "DoneWorkspaces" => &[("set_done_notices", "muted_workspaces")],
            "People" => &[("create_person", ""), ("update_person", "")],
            "LockOn" => &[("lock", "action")],
            "AutoLock" => &[("lock", "auto_lock_minutes")],
            "LockNow" => &[("lock", "action")],
            "LockedNotices" => &[("lock", "locked_notices")],
            "LockBot" => &[("lock", "lock_screen_bot")],
            "PaneKeys" => &[("set_app_options", "pane_keys")],
            "Plugins" => &[("set_plugin_enabled", "enabled")],
            "PluginFolders" => &[("plugin_folder", "path")],
            "ButtonSize" | "BrowserData" | "AiCustom" | "AiServer" | "AiChatGpt" | "AiKey"
            | "AiAccount" | "AiCatchRecent" | "Devices" | "Calendar" | "RemindersApp"
            | "CalDav" | "PhoneAccess" | "Pcs" | "McpKeys" | "McpKeyless" | "McpHttp" | "Keys" => {
                USER_ONLY
            }
            _ => return None,
        })
    }
}
