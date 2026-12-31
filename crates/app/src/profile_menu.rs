use crate::sync_mark::SyncMark;
use malakt_words::say;
use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Icon, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::feel::{self, Lit};
use crate::press::button;
use crate::profiles::{self, Profile, Profiles};
use crate::remote::feed::Signal;
use crate::render::{app_icon, col, px, row};
use crate::scroll::Menus;
use crate::state::{MainView, Modal};

const PANEL_WIDTH: f32 = 280.;
const ROW_HEIGHT: f32 = 34.;
const LIST_ROOM: f32 = 200.;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Naming {
    Add,
    Rename(String),
}

pub struct ProfileMenu {
    pub list: Vec<Profile>,
    pub naming: Option<Naming>,
    pub error: Option<String>,
    anchor: Rc<Cell<Bounds<Pixels>>>,
}

fn tint(profile: &Profile) -> Option<Hsla> {
    profile.color.as_ref()?;
    let (r, g, b) = profiles::color_rgb(profile.color.as_deref());
    Some(rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)).into())
}

pub fn glyph(profile: &Profile, cx: &App) -> Icon {
    let icon = app_icon(profile.icon.as_deref().unwrap_or(profiles::DEFAULT_ICON));
    match tint(profile) {
        Some(color) => icon.text_color(color),
        None => icon.text_color(cx.theme().foreground),
    }
}

impl MainView {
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

    pub fn toggle_profile_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_profile_name(window, cx);
        if self.profile_menu.take().is_none() {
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

    pub fn open_profile_sync(&mut self, id: &str, cx: &mut Context<Self>) {
        let profiles = Self::profiles(cx);
        let asked = if id == profiles.current {
            cx.defer(crate::sync_window::open_anywhere);
            Ok(())
        } else {
            self.hand_unlock(&profiles, id, cx)
                .and_then(|()| profiles::ask_sync(&profiles, id))
        };
        match asked {
            Ok(()) => {
                self.profile_menu = None;
                cx.notify();
            }
            Err(error) => self.profile_failed(error, cx),
        }
    }

    fn profile_context(
        view: &Entity<Self>,
        id: &str,
        removable: bool,
        menu: PopupMenu,
    ) -> PopupMenu {
        let item =
            |label: &'static str,
             icon: &'static str,
             act: fn(&mut Self, String, &mut Window, &mut Context<Self>)| {
                let (view, id) = (view.clone(), id.to_owned());
                PopupMenuItem::new(label)
                    .icon(app_icon(icon))
                    .on_click(move |_, window, cx| {
                        view.update(cx, |this, cx| act(this, id.clone(), window, cx))
                    })
            };
        let menu = menu
            .item(item(
                malakt_words::tell(crate::sync_window::TITLE),
                "refresh-cw",
                |this, id, _, cx| this.open_profile_sync(&id, cx),
            ))
            .separator()
            .item(item(
                say!("名前を変更"),
                "pencil",
                Self::start_rename_profile,
            ))
            .item(item(
                say!("アイコンを変更"),
                "palette",
                Self::start_profile_look,
            ));
        if !removable {
            return menu;
        }
        menu.separator()
            .item(item(say!("削除"), "trash", Self::start_remove_profile))
    }

    fn start_profile_look(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.kept_profile_name(window, cx) {
            return;
        }
        self.profile_menu = None;
        self.modal = Modal::ProfileIcon(id);
        cx.notify();
    }

    fn start_remove_profile(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.kept_profile_name(window, cx) {
            return;
        }
        self.profile_menu = None;
        self.ask_remove_profile(id, cx)
    }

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

    fn hand_unlock(&self, profiles: &Profiles, id: &str, cx: &App) -> Result<(), String> {
        if !self.lock_enabled(cx) || !self.unlocked(cx) {
            return Ok(());
        }
        profiles::hand_unlock(&profiles.base, id)
    }

    pub fn open_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        let profiles = Self::profiles(cx);
        if id == profiles.current {
            self.profile_menu = None;
            cx.notify();
            return;
        }
        let launched = self
            .hand_unlock(&profiles, id, cx)
            .and_then(|()| (profiles.launch)(&profiles.base, id));
        match launched {
            Ok(()) => {
                self.profile_menu = None;
                cx.notify();
            }
            Err(error) => self.profile_failed(error, cx),
        }
    }

    fn name_profile(&mut self, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        if !self.kept_profile_name(window, cx) {
            return;
        }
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

    pub fn start_add_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name_profile(Naming::Add, window, cx);
    }

    pub fn start_rename_profile(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name_profile(Naming::Rename(id), window, cx);
    }

    fn kept_profile_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let naming = |menu: &Option<ProfileMenu>| menu.as_ref().is_some_and(|m| m.naming.is_some());
        if !naming(&self.profile_menu) {
            return true;
        }
        self.save_profile_name(window, cx);
        self.profile_menu
            .as_ref()
            .is_some_and(|m| m.error.is_none())
    }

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

    pub fn ask_remove_profile(&mut self, id: String, cx: &mut Context<Self>) {
        self.modal = Modal::RemoveProfile(id);
        cx.notify();
    }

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
        if crate::autostart::available(cx) {
            if let Err(error) = crate::autostart::forget(&id) {
                self.error = Some(error.into());
            }
        }
        self.modal = Modal::None;
        self.reload_profiles(cx);
    }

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
                    say!("プロファイル").to_owned()
                } else {
                    say!("プロファイル: {name}", name = profile.label())
                })
                .on_click(cx.listener(|this, _, window, cx| this.toggle_profile_menu(window, cx))),
        );
        let profile = div()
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
            });
        row().children(self.feed_button(cx)).child(profile)
    }

    fn feed_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = crate::remote::shared(cx).read(cx).door.feed.clone()?;
        let mark = SyncMark::new("profile-feed-mark", shown.signal);
        let button = button("profile-feed").icon(gpui_kit::component::Icon::empty());
        let button = button
            .ghost()
            .small()
            .tooltip(shown.told(malakt_core::now_ms()))
            .on_click(move |_, _, cx| match shown.signal {
                Signal::Offline => cx.defer(crate::sync_window::open_anywhere),
                _ => crate::remote::shared(cx).update(cx, |remote, cx| remote.sync_feed(cx)),
            });
        Some(mark.over(feel::gloss(button)).into_any_element())
    }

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
                .child(say!("プロファイルを追加"))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.start_add_profile(window, cx)
                }))
                .test_support()
                .into_any_element()
        };
        let list_height = (self.viewport_height - px(LIST_ROOM)).max(px(ROW_HEIGHT));
        let scrolls = px(ROW_HEIGHT) * menu.list.len() as f32 > list_height;
        let rows = if scrolls {
            div()
                .id("profile-list")
                .h(list_height)
                .overflow_y_scrollbar()
                .child(rows.pr_3())
                .into_any_element()
        } else {
            rows.into_any_element()
        };
        let phones = crate::remote::shared(cx).read(cx).phones(cx).len();
        let sync = row()
            .id("profile-sync")
            .h_8()
            .px_2()
            .gap_2()
            .rounded(feel::md())
            .cursor_pointer()
            .text_sm()
            .lit(theme.secondary_hover, cx)
            .child(app_icon("refresh-cw").text_color(theme.muted_foreground))
            .child(
                div()
                    .flex_1()
                    .child(malakt_words::tell(crate::sync_window::TITLE)),
            )
            .when(phones > 0, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(say!("{phones} 台", phones)),
                )
            })
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                let id = profiles::global(cx).current.clone();
                this.open_profile_sync(&id, cx)
            }))
            .test_support();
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
            .child(sync)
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
                        .aria_label(say!("プロファイルの名前"))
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
        let removable = !profile.is_default() && !here;
        let (view, shown) = (cx.entity(), id.clone());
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
                action("profile-rename", "pencil", say!("名前を変更")).on_click(cx.listener({
                    let id = profile.id.clone();
                    move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_rename_profile(id.clone(), window, cx)
                    }
                })),
            )
            .child(
                action("profile-look", "palette", say!("アイコンを変更")).on_click(cx.listener({
                    let id = profile.id.clone();
                    move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_profile_look(id.clone(), window, cx)
                    }
                })),
            )
            .when(removable, |d| {
                d.child(
                    action("profile-remove", "trash", say!("削除")).on_click(cx.listener({
                        let id = profile.id.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.start_remove_profile(id.clone(), window, cx)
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
            .child(actions.when(here, |d| {
                d.child(
                    row()
                        .flex_none()
                        .size_5()
                        .justify_center()
                        .child(app_icon("check").small().text_color(theme.muted_foreground)),
                )
            }))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.open_profile(&id, cx)))
            .test_support()
            .right_menu(move |menu, _, _| Self::profile_context(&view, &shown, removable, menu))
            .into_any_element()
    }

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
                    .aria_label(say!("アイコンを検索"))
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
        Some((say!("「{name}」のアイコン", name = profile.label()), body))
    }
}

pub fn refresh(cx: &mut App) {
    let mut profiles = profiles::global(cx).clone();
    let before = profiles.profile.clone();
    profiles.profile = profiles.current_profile();
    profiles.seen.0 = profiles::list_mark(&profiles.base);
    let changed =
        (before.icon != profiles.profile.icon) || (before.color != profiles.profile.color);
    cx.set_global(profiles);
    if changed {
        cx.defer(crate::profile_icon::apply_all);
    }
    crate::remote::profile_changed(cx);
    cx.refresh_windows();
}

pub fn tick(cx: &mut App) {
    let profiles = profiles::global(cx).clone();
    if profiles::take_sync(&profiles.base, &profiles.current) {
        crate::sync_window::open_anywhere(cx);
    }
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
    let dir = malakt_core::home::dir_in(&profiles.base, &profiles.current);
    crate::outside_links::open_asked(&dir, cx);
}

pub(crate) fn come_to_front(cx: &mut App) {
    cx.activate(true);
    if let Some(window) = crate::recent_windows(cx).into_iter().next() {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }
    if let Some(window) = crate::ipc::remote_windows(cx).into_iter().next() {
        crate::ipc::window_op(window, crate::ipc::WinOp::Activate, cx);
        return;
    }
    if let Err(error) = crate::open_main_window_anywhere(None, cx) {
        crate::ai::shared(cx).update(cx, |s, cx| {
            s.set_error(
                Some(say!("ウィンドウを開けませんでした: {error}", error).into()),
                cx,
            )
        });
    }
}
