//! ヘッダーのプロファイルのボタンと、その下に開くパネル（プロファイルの一覧・追加・切り替え）。
//!
//! - 行を押すと、そのプロファイルを別のウィンドウ（別のプロセス）で開く。開いていれば前に出す
//! - 「プロファイルを追加」を押すと、その場に名前の欄が出る。Enter（かほかの場所を押す）で足して開く。
//!   Esc で取り消し
//! - 行に乗せると出るボタンで、名前の変更・アイコンの変更・削除（はい／いいえの確認）
//!
//! どれも今のプロファイルの bot や実行には触らない（[`crate::profiles`]）。

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Icon, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::feel::{self, Lit};
use crate::press::button;
use crate::profiles::{self, Profile, Profiles};
use crate::render::{app_icon, col, px, row};
use crate::state::{MainView, Modal};

/// パネルの幅。
const PANEL_WIDTH: f32 = 280.;

/// その場で書いている名前。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Naming {
    /// 新しいプロファイルの名前
    Add,
    /// そのプロファイルの名前を変えている
    Rename(String),
}

/// 開いているパネル。
pub struct ProfileMenu {
    /// 開いたとき（と変えたあと）に読んだ一覧。
    pub list: Vec<Profile>,
    pub naming: Option<Naming>,
    pub error: Option<String>,
    /// ボタンの場所。ボタンを押したときは、パネルの外を押したことにしない。
    anchor: Rc<Cell<Bounds<Pixels>>>,
}

/// プロファイルの色。選んでいなければ `None`（文字の色のまま）。
fn tint(profile: &Profile) -> Option<Hsla> {
    profile.color.as_ref()?;
    let (r, g, b) = profiles::color_rgb(profile.color.as_deref());
    Some(rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)).into())
}

/// プロファイルのアイコン（選んだ色の線画）。
pub fn glyph(profile: &Profile, cx: &App) -> Icon {
    let icon = app_icon(profile.icon.as_deref().unwrap_or(profiles::DEFAULT_ICON));
    match tint(profile) {
        Some(color) => icon.text_color(color),
        None => icon.text_color(cx.theme().foreground),
    }
}

impl MainView {
    /// 名前の欄の、Enter と欄を離れたときの動き。`new` で 1 度だけ呼ぶ。
    pub(crate) fn subscribe_profile_name(
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.save_profile_name(window, cx),
                InputEvent::Blur
                    if this
                        .profile_menu
                        .as_ref()
                        .is_some_and(|m| m.naming.is_some()) =>
                {
                    this.save_profile_name(window, cx);
                }
                _ => {}
            },
        )
    }

    fn profiles(cx: &App) -> Profiles {
        profiles::global(cx).clone()
    }

    /// パネルを開く・閉じる。
    pub fn toggle_profile_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profile_menu.take().is_none() {
            // Esc で閉じられるように、キーを画面で受ける
            self.focus.focus(window, cx);
            let (list, error) = Self::profiles(cx).list();
            self.profile_menu = Some(ProfileMenu {
                list,
                naming: None,
                error,
                anchor: Rc::new(Cell::new(Bounds::default())),
            });
        }
        cx.notify();
    }

    /// 一覧を読み直す。
    fn reload_profiles(&mut self, cx: &mut Context<Self>) {
        let (list, error) = Self::profiles(cx).list();
        if let Some(menu) = &mut self.profile_menu {
            menu.list = list;
            if error.is_some() {
                menu.error = error;
            }
        }
        refresh(cx);
        cx.notify();
    }

    fn profile_failed(&mut self, error: String, cx: &mut Context<Self>) {
        match &mut self.profile_menu {
            Some(menu) => menu.error = Some(error),
            None => self.error = Some(error.into()),
        }
        cx.notify();
    }

    /// プロファイルを開く（別のウィンドウ）。今のプロファイルなら、パネルを閉じるだけ。
    pub fn open_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        let profiles = Self::profiles(cx);
        if id == profiles.current {
            self.profile_menu = None;
            cx.notify();
            return;
        }
        match (profiles.launch)(&profiles.base, id) {
            Ok(()) => {
                self.profile_menu = None;
                cx.notify();
            }
            Err(error) => self.profile_failed(error, cx),
        }
    }

    /// その場に名前の欄を出す。
    fn name_profile(&mut self, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.profile_menu else {
            return;
        };
        let current = match &naming {
            Naming::Add => String::new(),
            Naming::Rename(id) => menu
                .list
                .iter()
                .find(|p| &p.id == id)
                .map(|p| p.name.clone())
                .unwrap_or_default(),
        };
        menu.naming = Some(naming);
        menu.error = None;
        let input = self.inputs.profile_name.clone();
        input.update(cx, |s, cx| s.set_value(current, window, cx));
        // メニューから始めたときは、メニューが閉じてからフォーカスを移す
        cx.defer_in(window, move |this, window, cx| {
            if this
                .profile_menu
                .as_ref()
                .is_none_or(|m| m.naming.is_none())
            {
                return;
            }
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        });
        cx.notify();
    }

    /// 「プロファイルを追加」。名前を書く欄を出す。
    pub fn start_add_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name_profile(Naming::Add, window, cx);
    }

    /// 「名前を変更」。
    pub fn start_rename_profile(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name_profile(Naming::Rename(id), window, cx);
    }

    /// 書いた名前で、足して開く・名前を変える。Enter か、ほかの場所を押したとき。
    /// 新しいプロファイルで名前が空なら、取り消す。
    pub fn save_profile_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = self.profile_menu.as_mut().and_then(|m| m.naming.take()) else {
            return;
        };
        let name = self.inputs.profile_name.read(cx).value().trim().to_owned();
        self.leave_input(&self.inputs.profile_name.clone(), window, cx);
        let profiles = Self::profiles(cx);
        match naming {
            Naming::Add => {
                if name.is_empty() {
                    cx.notify();
                    return;
                }
                match profiles::add(&profiles.base, &name) {
                    Ok(profile) => {
                        self.reload_profiles(cx);
                        self.open_profile(&profile.id, cx);
                    }
                    Err(error) => self.profile_failed(error, cx),
                }
            }
            Naming::Rename(id) => {
                let before = self
                    .profile_menu
                    .as_ref()
                    .and_then(|m| m.list.iter().find(|p| p.id == id))
                    .map(|p| p.name.clone());
                // 名前を空にした・変えていないときは、今の名前のまま（デフォルトは空にすると名前なしに戻る）
                if before.as_deref() == Some(name.as_str()) || (name.is_empty() && !id.is_empty()) {
                    cx.notify();
                    return;
                }
                match profiles::rename(&profiles.base, &id, &name) {
                    Ok(()) => self.reload_profiles(cx),
                    Err(error) => self.profile_failed(error, cx),
                }
            }
        }
    }

    /// アイコンと色を変える。
    pub fn set_profile_look(
        &mut self,
        id: &str,
        icon: Option<&str>,
        color: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let profiles = Self::profiles(cx);
        match profiles::set_look(&profiles.base, id, icon, color) {
            Ok(()) => self.reload_profiles(cx),
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
            }
        }
    }

    /// 削除の確認を出す。
    pub fn ask_remove_profile(&mut self, id: String, cx: &mut Context<Self>) {
        self.modal = Modal::RemoveProfile(id);
        cx.notify();
    }

    /// 「はい」。データを消して、一覧から外す。
    pub fn confirm_remove_profile(&mut self, cx: &mut Context<Self>) {
        let Modal::RemoveProfile(id) = &self.modal else {
            return;
        };
        let id = id.clone();
        let profiles = Self::profiles(cx);
        if let Err(error) = profiles::remove(&profiles.base, &id) {
            self.error = Some(error.into());
            cx.notify();
            return;
        }
        // スタートアップに登録してあれば外す（もうないプロファイルを起動しない）
        if crate::autostart::available(cx) {
            if let Err(error) = crate::autostart::forget(&id) {
                self.error = Some(error.into());
            }
        }
        self.modal = Modal::None;
        self.reload_profiles(cx);
    }

    /// Esc。書きかけの名前を捨てる。なければパネルを閉じる。閉じたら `true`。
    pub(crate) fn dismiss_profile_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = &mut self.profile_menu else {
            return false;
        };
        if menu.naming.take().is_none() {
            self.profile_menu = None;
        }
        self.leave_input(&self.inputs.profile_name.clone(), window, cx);
        cx.notify();
        true
    }

    /// ヘッダーのボタン。押すとパネルが開く。
    pub(crate) fn profile_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let profile = profiles::global(cx).profile.clone();
        let open = self.profile_menu.is_some();
        let anchor = self.profile_menu.as_ref().map(|m| m.anchor.clone());
        let theme = cx.theme().clone();
        let trigger = feel::gloss(
            button("profile-menu")
                .icon(glyph(&profile, cx))
                .ghost()
                .small()
                .when(open, |b| b.selected(true))
                .tooltip(if profile.is_default() && profile.name.is_empty() {
                    "プロファイル".to_owned()
                } else {
                    format!("プロファイル: {}", profile.label())
                })
                .on_click(cx.listener(|this, _, window, cx| this.toggle_profile_menu(window, cx))),
        );
        div()
            .relative()
            .child(trigger)
            .when_some(anchor, |d, anchor| {
                d.child(
                    canvas(move |bounds, _, _| anchor.set(bounds), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .child(
                    div().absolute().top_full().right_0().child(
                        deferred(
                            anchored()
                                .anchor(Anchor::TopRight)
                                .snap_to_window_with_margin(px(8.))
                                .child(div().pt_1().child(self.profile_panel(&theme, cx))),
                        )
                        .with_priority(2),
                    ),
                )
            })
    }

    /// プロファイルの一覧のパネル。
    fn profile_panel(
        &self,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(menu) = &self.profile_menu else {
            return div().into_any_element();
        };
        let current = profiles::global(cx).current.clone();
        let anchor = menu.anchor.clone();
        let mut rows = col().gap_0p5();
        for (ix, profile) in menu.list.iter().enumerate() {
            let renaming = menu.naming == Some(Naming::Rename(profile.id.clone()));
            rows = rows.child(self.profile_row(ix, profile, &current, renaming, theme, cx));
        }
        let adding = menu.naming == Some(Naming::Add);
        let add = if adding {
            self.profile_name_field(app_icon("plus").text_color(theme.muted_foreground), theme)
        } else {
            row()
                .id("profile-add")
                .h_8()
                .px_2()
                .gap_2()
                .rounded(feel::md())
                .cursor_pointer()
                .text_sm()
                .lit(theme.secondary_hover, cx)
                .child(app_icon("plus").text_color(theme.muted_foreground))
                .child("プロファイルを追加")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.start_add_profile(window, cx)
                }))
                .test_support()
                .into_any_element()
        };
        col()
            .id("profile-panel")
            .occlude()
            .w(px(PANEL_WIDTH))
            .p_1()
            .gap_1()
            .rounded(feel::lg())
            .border_1()
            .border_color(feel::rim(cx))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_lg()
            .on_mouse_down_out(
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    // ボタンを押したときは、ボタンのほうで閉じる
                    if anchor.get().contains(&event.position) {
                        return;
                    }
                    if this
                        .profile_menu
                        .as_ref()
                        .is_some_and(|m| m.naming.is_some())
                    {
                        this.save_profile_name(window, cx);
                    }
                    this.profile_menu = None;
                    cx.notify();
                }),
            )
            .child(rows)
            .child(div().h(px(1.)).mx_1().bg(theme.border))
            .child(add)
            .when_some(menu.error.clone(), |d, error| {
                d.child(
                    div()
                        .id("profile-error")
                        .px_2()
                        .py_1()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(error)
                        .test_support(),
                )
            })
            .test_support()
            .into_any_element()
    }

    /// その場の名前の欄。文字の大きさも位置も、読むときの行と同じ。
    fn profile_name_field(&self, icon: Icon, theme: &gpui_kit::component::Theme) -> AnyElement {
        row()
            .id("profile-naming")
            .h_8()
            .px_2()
            .gap_2()
            .rounded(feel::md())
            .text_sm()
            .bg(theme.accent)
            .text_color(theme.accent_foreground)
            .child(icon)
            .child(
                div().flex_1().min_w_0().mx(px(-8.)).child(
                    Input::new(&self.inputs.profile_name)
                        .id("profile-name-input")
                        .aria_label("プロファイルの名前")
                        .text_sm()
                        .bg(theme.background)
                        .border_color(theme.ring)
                        .px_2(),
                ),
            )
            .test_support()
            .into_any_element()
    }

    fn profile_row(
        &self,
        ix: usize,
        profile: &Profile,
        current: &str,
        renaming: bool,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if renaming {
            return self.profile_name_field(glyph(profile, cx), theme);
        }
        let here = profile.id == current;
        let id = profile.id.clone();
        let group: SharedString = format!("profile-row-{ix}").into();
        // 行に乗せたときだけ出るボタン（名前の変更・アイコン・削除）
        let removable = !profile.is_default() && !here;
        let action = |name: &'static str, icon: &'static str, tip: &'static str| {
            button((name, ix))
                .icon(app_icon(icon))
                .ghost()
                .xsmall()
                .tooltip(tip)
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
        };
        let actions = row()
            .flex_none()
            .child(
                action("profile-rename", "pencil", "名前を変更").on_click(cx.listener({
                    let id = profile.id.clone();
                    move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_rename_profile(id.clone(), window, cx)
                    }
                })),
            )
            .child(
                action("profile-look", "palette", "アイコンを変更").on_click(cx.listener({
                    let id = profile.id.clone();
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.profile_menu = None;
                        this.modal = Modal::ProfileIcon(id.clone());
                        cx.notify();
                    }
                })),
            )
            .when(removable, |d| {
                d.child(
                    action("profile-remove", "trash", "削除").on_click(cx.listener({
                        let id = profile.id.clone();
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.profile_menu = None;
                            this.ask_remove_profile(id.clone(), cx)
                        }
                    })),
                )
            });
        row()
            .id(("profile-row", ix))
            .group(group)
            .h_8()
            .pl_2()
            .pr_1()
            .gap_2()
            .rounded(feel::md())
            .cursor_pointer()
            .text_sm()
            .when(here, |d| d.bg(theme.accent))
            .lit(theme.secondary_hover, cx)
            .child(glyph(profile, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(profile.label().to_owned()),
            )
            .when(here, |d| {
                d.child(app_icon("check").small().text_color(theme.muted_foreground))
            })
            .child(actions)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_profile(&id, cx)))
            .test_support()
            .into_any_element()
    }

    /// プロファイルのアイコンと色を選ぶダイアログの中身。
    pub(crate) fn profile_icon_body(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Option<(String, Div)> {
        let theme = cx.theme().clone();
        let (list, _) = profiles::global(cx).list();
        let profile = list.into_iter().find(|p| p.id == id)?;
        let mut colors = row().gap_1().flex_wrap();
        let all =
            std::iter::once(None).chain(malakt_core::WORKSPACE_COLORS.iter().copied().map(Some));
        for (ix, key) in all.enumerate() {
            let selected = profile.color.as_deref() == key;
            let (pid, icon) = (profile.id.clone(), profile.icon.clone());
            let shown = Profile {
                color: key.map(str::to_owned),
                ..Profile::default()
            };
            colors = colors.child(
                div()
                    .id(("profile-color", ix))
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
                            .bg(tint(&shown).unwrap_or(theme.foreground)),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_profile_look(&pid, icon.as_deref(), key, cx)
                    }))
                    .test_support(),
            );
        }
        let query = self.inputs.icon_search.read(cx).value().to_string();
        let found = crate::icons::search(&query, None, &crate::state::WORKSPACE_ICONS, 120);
        let chosen = profile
            .icon
            .clone()
            .unwrap_or_else(|| profiles::DEFAULT_ICON.to_owned());
        let mut icons = row().gap_1().flex_wrap();
        for (ix, name) in found.into_iter().enumerate() {
            let (pid, color) = (profile.id.clone(), profile.color.clone());
            let shown = Profile {
                icon: Some(name.to_owned()),
                color: color.clone(),
                ..Profile::default()
            };
            icons = icons.child(
                div()
                    .id(("profile-icon", ix))
                    .size(px(52.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(feel::md())
                    .cursor_pointer()
                    .border_1()
                    .border_color(if chosen == name {
                        theme.foreground
                    } else {
                        theme.transparent
                    })
                    .lit(theme.secondary_hover, cx)
                    .child(glyph(&shown, cx).size(px(24.)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_profile_look(&pid, Some(name), color.as_deref(), cx)
                    }))
                    .test_support(),
            );
        }
        let body = col()
            .gap_3()
            .child(colors)
            .child(
                Input::new(&self.inputs.icon_search)
                    .id("icon-search")
                    .aria_label("アイコンを検索")
                    .prefix(app_icon("search").small())
                    .cleanable(true),
            )
            .child(
                div()
                    .id("profile-icon-list")
                    .h(px(320.))
                    .overflow_y_scrollbar()
                    .child(icons),
            )
            .when_some(self.error.clone(), |d, error| {
                d.child(div().text_sm().text_color(theme.danger).child(error))
            });
        Some((format!("「{}」のアイコン", profile.label()), body))
    }
}

/// 一覧を読み直して、今のプロファイルの名前と見た目を覚え直す。変わっていれば OS のアイコンも変える。
pub fn refresh(cx: &mut App) {
    let mut profiles = profiles::global(cx).clone();
    let before = profiles.profile.clone();
    profiles.profile = profiles.current_profile();
    profiles.seen.0 = profiles::list_mark(&profiles.base);
    let changed =
        (before.icon != profiles.profile.icon) || (before.color != profiles.profile.color);
    let profile = profiles.profile.clone();
    cx.set_global(profiles);
    if changed {
        // 画面を描き換えている途中（そのウィンドウを借りている間）はウィンドウに触れないので、あとで付ける
        cx.defer(move |cx| crate::profile_icon::apply_all(&profile, cx));
    }
    cx.refresh_windows();
}

/// 見張り（2 秒ごと）。ほかのプロセスが一覧を変えたら読み直し、前に出してほしいと頼まれたら前に出る。
/// ファイルの時刻を見るだけで、何も書かない。
pub fn tick(cx: &mut App) {
    let profiles = profiles::global(cx).clone();
    let list = profiles::list_mark(&profiles.base);
    if list != profiles.seen.0 {
        refresh(cx);
    }
    let front = profiles::front_mark(&profiles.base, &profiles.current);
    if front != profiles.seen.1 {
        let mut next = profiles::global(cx).clone();
        next.seen.1 = front;
        cx.set_global(next);
        come_to_front(cx);
    }
}

/// メインのウィンドウ（なければどれか）を前に出す。
fn come_to_front(cx: &mut App) {
    let window = crate::session::main_window(cx).or_else(|| cx.windows().first().copied());
    cx.activate(true);
    if let Some(window) = window {
        // もう閉じたウィンドウなら、出すものがない
        let _ = window.update(cx, |_, window, _| window.activate_window());
    }
}
