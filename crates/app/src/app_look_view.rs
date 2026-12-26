use gpui_kit::base::{Disableable, TestSupportExt};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_words::say;

use crate::app_look::{self, AppLook};
use crate::feel::{self, Lit, Sunk};
use crate::press::{button, Unpressed};
use crate::render::{app_icon, chip, col, px, row, Setting, SettingKey, CONTROL_WIDTH};
use crate::state::{CustomizeSection as Section, MainView, SubModal};

const PICKER_ICONS: usize = 160;
const TILE: f32 = 34.;

pub(crate) fn settings(list: impl Fn(&[&str]) -> String, cx: &App) -> Vec<Setting> {
    let mut all = vec![Setting::new(
        Section::App,
        SettingKey::AppNameShown,
        say!("アプリ名"),
        None,
        list(&[
            say!("アプリ名"),
            say!("名前"),
            say!("ヘッダー"),
            say!("タイトル"),
            say!("表示"; "show"),
            say!("非表示"),
        ]),
    )];
    if !app_look::current(cx).hidden {
        all.push(Setting::new(
            Section::App,
            SettingKey::AppName,
            say!("表示名"),
            None,
            list(&[
                say!("アプリ名"),
                say!("名前"),
                say!("ヘッダー"),
                say!("タイトル"),
            ]),
        ));
    }
    all.push(Setting::new(
        Section::App,
        SettingKey::AppIcon,
        say!("アイコン"),
        None,
        list(&[
            say!("アイコン"),
            say!("タスクバー"),
            "Dock",
            say!("ロゴ"),
            say!("画像"),
        ]),
    ));
    all
}

fn reset(id: &'static str, shown: bool) -> Unpressed {
    button(id)
        .icon(app_icon("rotate-ccw"))
        .ghost()
        .small()
        .tooltip(say!("標準に戻す"))
        .when(!shown, |b| b.invisible().disabled(true))
}

impl MainView {
    pub(crate) fn app_look_control(&self, key: SettingKey, cx: &mut Context<Self>) -> AnyElement {
        let look = app_look::current(cx).clone();
        match key {
            SettingKey::AppNameShown => row()
                .gap_1()
                .children(
                    [(say!("表示"; "show"), false), (say!("非表示"), true)]
                        .into_iter()
                        .enumerate()
                        .map(|(ix, (label, hidden))| {
                            chip(("app-name-shown", ix), label, look.hidden == hidden, cx)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.set_app_name_hidden(hidden, cx)
                                }))
                                .test_support()
                        }),
                )
                .child(reset("app-name-shown-reset", false).placeholder())
                .into_any_element(),
            SettingKey::AppName => {
                row()
                    .gap_1()
                    .child(
                        div().w(CONTROL_WIDTH).min_w_0().child(
                            Input::new(&self.inputs.app_name)
                                .id("app-name")
                                .aria_label(say!("表示名")),
                        ),
                    )
                    .child(reset("app-name-reset", look.name.is_some()).on_click(
                        cx.listener(|this, _, window, cx| this.reset_app_name(window, cx)),
                    ))
                    .into_any_element()
            }
            SettingKey::AppIcon => {
                let theme = cx.theme().clone();
                let label = match look.icon.as_deref() {
                    None => say!("標準"),
                    Some(icon) if malakt_core::icon::is_custom(icon) => say!("画像"),
                    Some(_) => "",
                };
                row()
                    .gap_1()
                    .child(
                        row()
                            .id("app-icon-open")
                            .w(CONTROL_WIDTH)
                            .min_w_0()
                            .h_8()
                            .px_2()
                            .gap_2()
                            .rounded(feel::md())
                            .border_1()
                            .border_color(theme.input)
                            .cursor_pointer()
                            .text_sm()
                            .lit(theme.accent, cx)
                            .sunk(theme.primary.opacity(0.4), cx)
                            .child(app_look::icon_element(
                                look.icon.as_deref(),
                                look.color.as_deref(),
                                px(22.),
                                cx,
                            ))
                            .child(div().flex_1().truncate().child(label))
                            .child(
                                app_icon("chevron-right")
                                    .small()
                                    .text_color(theme.muted_foreground),
                            )
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.open_app_icon_picker(cx)
                            }))
                            .test_support(),
                    )
                    .child(
                        reset("app-icon-reset", look.changed_icon()).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.set_app_icon(None, None, cx);
                            },
                        )),
                    )
                    .into_any_element()
            }
            _ => unreachable!("app_look_view の設定ではありません"),
        }
    }

    pub fn set_app_name_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        if let Err(error) = app_look::set_hidden(hidden, cx) {
            self.error = Some(say!("アプリ名の表示を保存できませんでした。{error}", error).into());
        }
        self.size_rows(cx);
        cx.notify();
    }

    pub fn save_app_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.inputs.app_name.read(cx).value().trim().to_owned();
        if typed == self.app_name_seen {
            return;
        }
        let name = (!typed.is_empty()).then_some(typed.as_str());
        match app_look::set_name(name, cx) {
            Ok(()) => self.sync_app_name(true, window, cx),
            Err(error) => {
                self.error = Some(say!("表示名を保存できませんでした。{error}", error).into());
            }
        }
        cx.notify();
    }

    pub fn reset_app_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = app_look::set_name(None, cx) {
            self.error = Some(say!("表示名を保存できませんでした。{error}", error).into());
        }
        self.sync_app_name(true, window, cx);
        cx.notify();
    }

    pub(crate) fn sync_app_name(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = app_look::current(cx).name.clone().unwrap_or_default();
        let input = self.inputs.app_name.clone();
        let typing = input.read(cx).focus_handle(cx).is_focused(window);
        let edited = input.read(cx).value().trim() != self.app_name_seen;
        if !force && typing && edited {
            return;
        }
        if input.read(cx).value() != now.as_str() {
            input.update(cx, |input, cx| input.set_value(now.clone(), window, cx));
        }
        self.app_name_seen = now;
    }

    pub fn open_app_icon_picker(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.sub_modal = Some(SubModal::AppIcon);
        cx.notify();
    }

    pub fn set_app_icon(
        &mut self,
        icon: Option<&str>,
        color: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        match app_look::set_icon(icon, color, cx) {
            Ok(()) => {
                self.error = None;
                cx.notify();
                true
            }
            Err(error) => {
                self.error = Some(say!("アイコンを変えられませんでした。{error}", error).into());
                cx.notify();
                false
            }
        }
    }

    pub fn add_app_icon_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(say!("アイコンにする").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match chosen.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) => return,
                Ok(Err(error)) => {
                    if let Err(gone) = this.update(cx, |this, cx| {
                        this.error = Some(say!("画像を選べませんでした。{error}", error).into());
                        cx.notify();
                    }) {
                        eprintln!(
                            "{}",
                            say!("画像を選べませんでした: {error} ({gone})", error, gone)
                        );
                    }
                    return;
                }
                Err(_) => return,
            };
            let Some(path) = paths.first().cloned() else {
                return;
            };
            if let Err(gone) = this.update(cx, |this, cx| this.add_app_icon_file(&path, cx)) {
                eprintln!(
                    "{}",
                    say!("画像を追加する画面が閉じていました: {gone}", gone)
                );
            }
        })
        .detach();
    }

    pub fn add_app_icon_file(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        match app_look::add_image_file(path, cx) {
            Ok(icon) => {
                self.set_app_icon(Some(&icon), None, cx);
            }
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
            }
        }
    }

    pub(crate) fn app_icon_picker(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let look: AppLook = app_look::current(cx).clone();
        let cell = |id: ElementId, selected: bool, cx: &mut Context<Self>| {
            div()
                .id(id)
                .aria_selected(selected)
                .size(px(52.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(feel::md())
                .cursor_pointer()
                .border_1()
                .border_color(if selected {
                    theme.foreground
                } else {
                    theme.transparent
                })
                .lit(theme.secondary_hover, cx)
        };
        let mut colors = row().gap_1().flex_wrap();
        let all =
            std::iter::once(None).chain(malakt_core::WORKSPACE_COLORS.iter().copied().map(Some));
        for (ix, key) in all.enumerate() {
            let glyph = look
                .icon
                .clone()
                .filter(|icon| !malakt_core::icon::is_custom(icon))
                .unwrap_or_else(|| crate::state::DEFAULT_WORKSPACE_ICON.to_owned());
            let selected = look
                .icon
                .as_deref()
                .is_some_and(|icon| !malakt_core::icon::is_custom(icon))
                && look.color.as_deref() == key;
            colors = colors.child(
                div()
                    .id(("app-icon-color", ix))
                    .size(px(40.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(feel::md())
                    .cursor_pointer()
                    .border_1()
                    .border_color(if selected {
                        theme.foreground
                    } else {
                        theme.transparent
                    })
                    .lit(theme.secondary_hover, cx)
                    .child(
                        div()
                            .size(px(24.))
                            .rounded_full()
                            .bg(app_look::tile_color(key)),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_app_icon(Some(&glyph), key, cx);
                    }))
                    .test_support(),
            );
        }
        let query = self.inputs.icon_search.read(cx).value().to_string();
        let found: Vec<&'static str> = crate::icons::search(
            &query,
            None,
            &crate::state::WORKSPACE_ICONS,
            PICKER_ICONS * 2,
        )
        .into_iter()
        .filter(|name| !name.starts_with("emoji-"))
        .take(PICKER_ICONS)
        .collect();
        let (custom, custom_error) = if query.trim().is_empty() {
            match self.db.read(cx).store.custom_icons() {
                Ok(names) => (names, None),
                Err(error) => (
                    Vec::new(),
                    Some(say!("追加した画像を読めませんでした。{error}", error)),
                ),
            }
        } else {
            (Vec::new(), None)
        };
        let none_found = found.is_empty() && custom.is_empty();
        let mut icons = row().gap_1().flex_wrap();
        if query.trim().is_empty() {
            icons = icons.child(
                cell("app-icon-standard".into(), !look.changed_icon(), cx)
                    .child(app_look::icon_element(None, None, px(TILE), cx))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.set_app_icon(None, None, cx);
                    }))
                    .test_support(),
            );
        }
        for (ix, name) in custom.into_iter().enumerate() {
            let selected = look.icon.as_deref() == Some(name.as_str());
            icons = icons.child(
                cell(("app-icon-image", ix).into(), selected, cx)
                    .child(app_look::icon_element(Some(&name), None, px(TILE), cx))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_app_icon(Some(&name), None, cx);
                    }))
                    .test_support(),
            );
        }
        for (ix, name) in found.into_iter().enumerate() {
            let selected = look.icon.as_deref() == Some(name);
            let color = look.color.clone().filter(|_| {
                look.icon
                    .as_deref()
                    .is_some_and(|i| !malakt_core::icon::is_custom(i))
            });
            icons = icons.child(
                cell(("app-icon", ix).into(), selected, cx)
                    .child(app_look::icon_element(
                        Some(name),
                        color.as_deref(),
                        px(TILE),
                        cx,
                    ))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_app_icon(Some(name), color.as_deref(), cx);
                    }))
                    .test_support(),
            );
        }
        let drop_tint =
            |style: StyleRefinement, _: &ExternalPaths, _: &mut Window, cx: &mut App| {
                style.bg(cx.theme().accent.opacity(0.4))
            };
        col()
            .gap_3()
            .rounded(feel::md())
            .drag_over::<ExternalPaths>(drop_tint)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(path) = paths.paths().first() {
                    this.add_app_icon_file(path, cx);
                }
            }))
            .child(colors)
            .child(
                row()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            Input::new(&self.inputs.icon_search)
                                .id("icon-search")
                                .aria_label(say!("アイコンを検索"))
                                .prefix(app_icon("search").small())
                                .cleanable(true),
                        ),
                    )
                    .child(feel::gloss(
                        button("app-icon-add-image")
                            .icon(app_icon("image-plus"))
                            .ghost()
                            .tooltip(say!("画像を追加"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_app_icon_image(window, cx)
                            })),
                    )),
            )
            .child(
                div()
                    .id("icon-list")
                    .h(px(320.))
                    .overflow_y_scrollbar()
                    .child(icons)
                    .when(none_found, |d| {
                        d.child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(say!("見つかりません。")),
                        )
                    }),
            )
            .when_some(custom_error, |d, error| {
                d.child(div().text_sm().text_color(theme.danger).child(error))
            })
            .when_some(self.error.clone(), |d, error| {
                d.child(div().text_sm().text_color(theme.danger).child(error))
            })
    }
}
