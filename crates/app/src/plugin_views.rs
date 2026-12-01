//! プラグインが足す画面: 設定の項目、タスクの詳細の読むだけの欄、一覧（表）の列。
//!
//! - 設定の値はプラグインごとに設定 `plugins.values.<ID>`（JSON）に置き、変えた項目だけを書く。
//!   コマンド・欄・列・ツールを呼ぶたびに `settings` で渡す
//! - 欄と列は、データベースが変わるたび（[`Views::gen`]）と、開いているタスクや一覧が変わるたびに、
//!   別のスレッドで WASM を動かして作り直す。作り直している間は前の中身を出したままにする。
//!   描くたびに動くので、書き込みの権限があっても読むツールだけを許す

use std::collections::{BTreeMap, HashMap};

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::{Id, Store};
use malakt_plugins::{Found, SettingKind};
use serde_json::{json, Value};

use crate::plugins::{get, State};
use crate::press::button;
use crate::render::{app_icon, col, row};
use crate::state::{MainView, Nav, SubModal};

/// プラグインの列の幅（拡大率を掛ける前の値）。
pub const COLUMN_WIDTH: f32 = 110.;

/// プラグイン `id` の設定の値を置く設定のキー。
pub fn values_key(id: &str) -> String {
    format!("plugins.values.{id}")
}

/// 保存した設定の値（項目の ID → 値）。保存していなければ空。
pub fn saved_values(store: &Store, id: &str) -> Result<Value, String> {
    match store.setting(&values_key(id)).map_err(|e| e.to_string())? {
        None => Ok(json!({})),
        Some(text) => serde_json::from_str::<Value>(&text)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| format!("プラグイン {id} の設定の値を読めませんでした")),
    }
}

/// プラグインに渡す設定の値。保存していない項目は最初の値。
pub fn values(store: &Store, plugin: &Found) -> Result<Value, String> {
    Ok(plugin
        .manifest
        .values(&saved_values(store, &plugin.manifest.id)?))
}

/// 設定の項目 `key` を `value` にする。ほかの項目は、今保存されているまま。
pub fn set_value(store: &mut Store, plugin: &Found, key: &str, value: Value) -> Result<(), String> {
    let m = &plugin.manifest;
    let setting = m
        .settings
        .iter()
        .find(|s| s.id == key)
        .ok_or_else(|| format!("プラグイン「{}」に設定 {key} はありません", m.name))?;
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

/// 欄 1 つの今の中身。
#[derive(Default)]
struct FieldShown {
    /// 出しているタスク
    task: Option<Id>,
    /// 最後に作り始めたときのタスクと回
    started: Option<(Id, u64)>,
    running: bool,
    /// 作った中身。`Ok(None)` は欄を出さない
    value: Option<Result<Option<String>, String>>,
}

/// 列 1 つの今の中身。
#[derive(Default)]
struct ColumnShown {
    /// 最後に作り始めたときの回と一覧
    started: Option<(u64, usize)>,
    running: bool,
    values: HashMap<Id, String>,
    error: Option<String>,
}

/// 欄と列の中身。ウィンドウごとに持つ。
#[derive(Default)]
pub struct Views {
    /// データベースを読み直した回。増えたら欄と列を作り直す
    pub gen: u64,
    fields: BTreeMap<(String, String), FieldShown>,
    columns: BTreeMap<(String, String), ColumnShown>,
}

/// 開いている設定の画面。
pub struct SettingsEdit {
    pub plugin: String,
    /// 開いたとき（と、保存したとき）の文字の値。変えた項目だけを保存する
    opened: Value,
    texts: Vec<(String, Entity<InputState>)>,
    _subscriptions: Vec<Subscription>,
}

/// 一覧に出す列（プラグインの ID、列の ID、見出し、プラグインの名前）。
pub type ShownColumn = (String, String, String, String);

impl MainView {
    /// 有効なプラグインの列。
    pub(crate) fn plugin_columns(&self, cx: &App) -> Vec<ShownColumn> {
        if self.nav == Nav::Home {
            return Vec::new();
        }
        let plugins = get(cx);
        plugins
            .found
            .plugins
            .iter()
            .filter(|p| plugins.state(p) == State::On)
            .flat_map(|p| {
                p.manifest.columns.iter().map(|c| {
                    (
                        p.manifest.id.clone(),
                        c.id.clone(),
                        c.title.clone(),
                        p.manifest.name.clone(),
                    )
                })
            })
            .collect()
    }

    /// 欄と列の中身を、今のタスクと一覧に合わせる。描く前に呼ぶ。
    pub(crate) fn ensure_plugin_views(&mut self, table: bool, cx: &mut Context<Self>) {
        let plugins = get(cx);
        let task = self.detail.as_ref().map(|d| d.task.id.clone());
        let mut fields = Vec::new();
        if task.is_some() {
            for p in plugins
                .found
                .plugins
                .iter()
                .filter(|p| plugins.state(p) == State::On)
            {
                for f in &p.manifest.fields {
                    fields.push((p.manifest.id.clone(), f.id.clone()));
                }
            }
        }
        let columns: Vec<(String, String)> = if table {
            self.shown_plugin_columns(cx)
                .into_iter()
                .map(|(p, c, _, _)| (p, c))
                .collect()
        } else {
            Vec::new()
        };
        let gen = self.plugin_views.gen;
        self.plugin_views.fields.retain(|k, _| fields.contains(k));
        self.plugin_views.columns.retain(|k, _| columns.contains(k));
        if let Some(task) = task {
            for key in fields {
                let shown = self.plugin_views.fields.entry(key.clone()).or_default();
                if shown.task.as_ref() != Some(&task) {
                    // ほかのタスクの中身は出さない
                    shown.task = Some(task.clone());
                    shown.value = None;
                }
                let want = (task.clone(), gen);
                if !shown.running && shown.started.as_ref() != Some(&want) {
                    shown.started = Some(want);
                    shown.running = true;
                    self.start_plugin_field(key, task.clone(), cx);
                }
            }
        }
        let listed = std::rc::Rc::as_ptr(&self.visible) as usize;
        for key in columns {
            let shown = self.plugin_views.columns.entry(key.clone()).or_default();
            let want = (gen, listed);
            if !shown.running && shown.started != Some(want) {
                shown.started = Some(want);
                shown.running = true;
                let ids: Vec<Id> = self
                    .visible
                    .iter()
                    .map(|&ix| self.tasks[ix].id.clone())
                    .collect();
                self.start_plugin_column(key, ids, cx);
            }
        }
    }

    fn start_plugin_field(&mut self, key: (String, String), task: Id, cx: &mut Context<Self>) {
        let started = self.plugin_settings_of(&key.0, cx).and_then(|settings| {
            let input = json!({"field": key.1, "task_id": task, "settings": settings});
            self.launch_plugin(&key.0, malakt_plugins::EXPORT_FIELD, input, true, cx)
        });
        let ran = match started {
            Ok(ran) => ran,
            Err(error) => {
                if let Some(shown) = self.plugin_views.fields.get_mut(&key) {
                    shown.running = false;
                    shown.value = Some(Err(error));
                }
                return;
            }
        };
        cx.spawn(async move |this, cx| {
            let result = match ran.recv().await {
                Ok(result) => result.and_then(|text| malakt_plugins::field_markdown(&text)),
                Err(_) => Err("プラグインが途中で止まりました".into()),
            };
            // ウィンドウを閉じたあとなら、出す先がない
            let _ = this.update(cx, |this, cx| {
                if let Some(shown) = this.plugin_views.fields.get_mut(&key) {
                    shown.running = false;
                    // 待っている間にほかのタスクを開いていたら、捨てる
                    if shown.task.as_ref() == Some(&task) {
                        shown.value = Some(result);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_plugin_column(&mut self, key: (String, String), ids: Vec<Id>, cx: &mut Context<Self>) {
        let started = self.plugin_settings_of(&key.0, cx).and_then(|settings| {
            let input = json!({"column": key.1, "task_ids": ids, "settings": settings});
            self.launch_plugin(&key.0, malakt_plugins::EXPORT_COLUMN, input, true, cx)
        });
        let ran = match started {
            Ok(ran) => ran,
            Err(error) => {
                self.plugin_column_done(&key, Err(error), cx);
                return;
            }
        };
        cx.spawn(async move |this, cx| {
            let result = match ran.recv().await {
                Ok(result) => result.and_then(|text| malakt_plugins::column_values(&text)),
                Err(_) => Err("プラグインが途中で止まりました".into()),
            };
            // ウィンドウを閉じたあとなら、出す先がない
            let _ = this.update(cx, |this, cx| this.plugin_column_done(&key, result, cx));
        })
        .detach();
    }

    fn plugin_column_done(
        &mut self,
        key: &(String, String),
        result: Result<BTreeMap<String, String>, String>,
        cx: &mut Context<Self>,
    ) {
        let title = get(cx).plugin(&key.0).and_then(|p| {
            p.manifest
                .columns
                .iter()
                .find(|c| c.id == key.1)
                .map(|c| (p.manifest.name.clone(), c.title.clone()))
        });
        let Some(shown) = self.plugin_views.columns.get_mut(key) else {
            return;
        };
        shown.running = false;
        match result {
            Ok(values) => {
                shown.values = values.into_iter().collect();
                shown.error = None;
            }
            Err(error) => {
                // 同じ失敗は、作り直すたびに出し直さない
                if shown.error.as_ref() != Some(&error) {
                    let (name, title) = title.unwrap_or_default();
                    self.error = Some(
                        format!("プラグイン「{name}」の列「{title}」を作れませんでした: {error}")
                            .into(),
                    );
                }
                shown.error = Some(error);
            }
        }
        cx.notify();
    }

    /// 詳細に出す欄（見出しと、Markdown か失敗の理由）。
    pub fn plugin_fields(&self, cx: &App) -> Vec<(String, Result<String, String>)> {
        let task = self.detail.as_ref().map(|d| &d.task.id);
        let plugins = get(cx);
        let mut out = Vec::new();
        for ((plugin, field), shown) in &self.plugin_views.fields {
            if shown.task.as_ref() != task {
                continue;
            }
            let Some(p) = plugins.plugin(plugin) else {
                continue;
            };
            let Some(f) = p.manifest.fields.iter().find(|f| &f.id == field) else {
                continue;
            };
            match &shown.value {
                Some(Ok(Some(text))) => out.push((f.title.clone(), Ok(text.clone()))),
                Some(Err(error)) => out.push((
                    f.title.clone(),
                    Err(format!(
                        "プラグイン「{}」の欄を作れませんでした: {error}",
                        p.manifest.name
                    )),
                )),
                // 作っている途中か、出さない
                _ => {}
            }
        }
        out
    }

    /// 表の見出しに足す、プラグインの列。
    pub(crate) fn plugin_heads(&self, cx: &App) -> Vec<AnyElement> {
        let theme = cx.theme();
        self.shown_plugin_columns(cx)
            .into_iter()
            .enumerate()
            .map(|(ix, (plugin, column, title, name))| {
                let error = self
                    .plugin_views
                    .columns
                    .get(&(plugin, column))
                    .and_then(|c| c.error.clone());
                let tip: SharedString = match &error {
                    Some(error) => format!("プラグイン「{name}」: {error}").into(),
                    None => format!("プラグイン「{name}」").into(),
                };
                div()
                    .id(("plugin-col-head", ix))
                    .w(px(COLUMN_WIDTH))
                    .flex_none()
                    .min_w_0()
                    .truncate()
                    .when(error.is_some(), |d| d.text_color(theme.danger))
                    .child(title)
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }

    /// 表に出している `ix` 番目のプラグインの列の、タスク `task` のセルの文字。
    pub fn plugin_cell(&self, ix: usize, task: &str, cx: &App) -> Option<String> {
        let (plugin, column, _, _) = self.shown_plugin_columns(cx).into_iter().nth(ix)?;
        self.plugin_views
            .columns
            .get(&(plugin, column))
            .and_then(|c| c.values.get(task).cloned())
    }

    /// 表の 1 行に足す、プラグインの列のセル。
    pub(crate) fn plugin_cells(&self, task: &str, cx: &App) -> Vec<AnyElement> {
        (0..self.shown_plugin_columns(cx).len())
            .map(|ix| {
                let text = self.plugin_cell(ix, task, cx).unwrap_or_default();
                div()
                    .id(SharedString::from(format!("plugin-cell-{ix}-{task}")))
                    .w(px(COLUMN_WIDTH))
                    .flex_none()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .child(text)
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }

    /// 表の追加の行で、プラグインの列の幅だけ空ける。
    pub(crate) fn plugin_blanks(&self, cx: &App) -> Vec<Div> {
        self.shown_plugin_columns(cx)
            .into_iter()
            .map(|_| div().w(px(COLUMN_WIDTH)).flex_none())
            .collect()
    }

    // ---- 設定の画面 ----

    /// プラグインの設定の画面を開く。
    pub fn open_plugin_settings(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        crate::plugins::refresh(cx);
        let plugin = get(cx)
            .plugin(id)
            .ok_or_else(|| format!("プラグイン {id} が見つかりません"))?
            .clone();
        let opened = values(&self.db.read(cx).store, &plugin)?;
        let mut texts = Vec::new();
        let mut subscriptions = Vec::new();
        for setting in &plugin.manifest.settings {
            if setting.kind != SettingKind::Text {
                continue;
            }
            let value = opened[&setting.id].as_str().unwrap_or_default().to_owned();
            let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
            let key = setting.id.clone();
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_plugin_text(&key, cx);
                    }
                },
            ));
            texts.push((setting.id.clone(), input));
        }
        self.plugin_settings = Some(SettingsEdit {
            plugin: id.to_owned(),
            opened,
            texts,
            _subscriptions: subscriptions,
        });
        self.sub_modal = Some(SubModal::PluginSettings);
        cx.notify();
        Ok(())
    }

    /// 設定の項目を 1 つ保存する。
    pub fn set_plugin_setting(
        &mut self,
        id: &str,
        key: &str,
        value: Value,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let plugin = get(cx)
            .plugin(id)
            .ok_or_else(|| format!("プラグイン {id} が見つかりません"))?
            .clone();
        let saved = self.db.update(cx, |db, cx| {
            let saved = set_value(&mut db.store, &plugin, key, value);
            cx.notify();
            saved
        });
        if let Err(error) = &saved {
            self.error = Some(error.clone().into());
            cx.notify();
        }
        saved
    }

    /// 文字の項目を、変えていたら保存する。
    fn save_plugin_text(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(edit) = self.plugin_settings.as_ref() else {
            return;
        };
        let Some(input) = edit.texts.iter().find(|(k, _)| k == key).map(|(_, i)| i) else {
            return;
        };
        let text = input.read(cx).value().to_string();
        if edit.opened.get(key).and_then(Value::as_str) == Some(text.as_str()) {
            return;
        }
        let id = edit.plugin.clone();
        if self
            .set_plugin_setting(&id, key, json!(text.clone()), cx)
            .is_ok()
        {
            if let Some(edit) = self.plugin_settings.as_mut() {
                edit.opened[key] = json!(text);
            }
        }
    }

    /// 開いている設定の画面の、文字の項目 `key` の入力欄の中身。
    pub fn plugin_setting_text(&self, key: &str, cx: &App) -> Option<String> {
        let edit = self.plugin_settings.as_ref()?;
        let (_, input) = edit.texts.iter().find(|(k, _)| k == key)?;
        Some(input.read(cx).value().to_string())
    }

    /// 設定の画面を閉じる前に、書いた文字を保存する。
    pub(crate) fn flush_plugin_settings(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<String> = self
            .plugin_settings
            .as_ref()
            .map(|e| e.texts.iter().map(|(k, _)| k.clone()).collect())
            .unwrap_or_default();
        for key in keys {
            self.save_plugin_text(&key, cx);
        }
    }

    /// 設定の画面の中身。
    pub(crate) fn plugin_settings_dialog(&self, cx: &mut Context<Self>) -> (String, Div) {
        let theme = cx.theme().clone();
        let Some(edit) = self.plugin_settings.as_ref() else {
            return ("プラグイン".into(), col());
        };
        let Some(plugin) = get(cx).plugin(&edit.plugin).cloned() else {
            return (
                "プラグイン".into(),
                col().child(
                    div()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(format!("プラグイン {} が見つかりません", edit.plugin)),
                ),
            );
        };
        let now = values(&self.db.read(cx).store, &plugin);
        let now = match now {
            Ok(now) => now,
            Err(error) => {
                return (
                    plugin.manifest.name.clone(),
                    col().child(div().text_sm().text_color(theme.danger).child(error)),
                )
            }
        };
        let mut list = col().gap_2();
        for (ix, setting) in plugin.manifest.settings.iter().enumerate() {
            let key = setting.id.clone();
            let id = plugin.manifest.id.clone();
            let control: AnyElement = match setting.kind {
                SettingKind::Text => match edit.texts.iter().find(|(k, _)| *k == key) {
                    Some((_, input)) => div()
                        .w(px(240.))
                        .child(
                            Input::new(input)
                                .id(("plugin-setting-text", ix))
                                .aria_label(setting.title.clone())
                                .small(),
                        )
                        .into_any_element(),
                    None => div().into_any_element(),
                },
                SettingKind::Toggle => {
                    let on = now[&key].as_bool().unwrap_or(false);
                    crate::render::on_off(
                        on,
                        Switch::new(("plugin-setting-toggle", ix))
                            .checked(on)
                            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                // 失敗は画面のエラーに出している
                                let _ = this.set_plugin_setting(&id, &key, json!(*checked), cx);
                            })),
                        cx,
                    )
                    .into_any_element()
                }
                SettingKind::Select => {
                    let current = now[&key].as_str().unwrap_or_default().to_owned();
                    let options = setting.options.clone();
                    let view = cx.entity().downgrade();
                    let picked = current.clone();
                    button(("plugin-setting-select", ix))
                        .label(current)
                        .icon(app_icon("chevron-down"))
                        .outline()
                        .small()
                        .pop_menu(move |mut menu, _, _| {
                            for option in &options {
                                let (view, id, key, option) =
                                    (view.clone(), id.clone(), key.clone(), option.clone());
                                menu = menu.item(
                                    PopupMenuItem::new(option.clone())
                                        .checked(option == picked)
                                        .on_click(move |_, _, cx| {
                                            // 設定を閉じたあとなら、反映する先がない
                                            let _ = view.update(cx, |this, cx| {
                                                // 失敗は画面のエラーに出している
                                                let _ = this.set_plugin_setting(
                                                    &id,
                                                    &key,
                                                    json!(option),
                                                    cx,
                                                );
                                            });
                                        }),
                                );
                            }
                            menu
                        })
                        .into_any_element()
                }
            };
            list = list.child(
                row()
                    .id(("plugin-setting", ix))
                    .min_h(px(32.))
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .child(setting.title.clone()),
                    )
                    .child(control)
                    .test_support(),
            );
        }
        let body = col()
            .gap_3()
            .child(list)
            .when_some(self.error.clone(), |d, e| {
                d.child(div().text_sm().text_color(theme.danger).child(e))
            });
        (format!("{} の設定", plugin.manifest.name), body)
    }
}
