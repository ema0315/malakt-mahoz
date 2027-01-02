use crate::remote::feed::Signal;
use crate::sync_mark::SyncMark;
use malakt_core::act::Act;
use malakt_core::prefs::Arrange;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use crate::fonts::MonoFont;
use crate::press::{button, Unpressed};
use gpui_kit::base::{Disableable, ElementExt as _, TestSupportExt};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::color_picker::ColorPicker;
use gpui_kit::component::input::{Input, Textarea, TextareaState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::bulk::{BulkOp, ListMode};
use malakt_core::view::{self, AssigneeFilter, DueTone, ListRow, Priority as Prio, Sort, Tab};
use malakt_core::{Comment, DueRule, Role as Raci, Status, Task as Todo, WORKSPACE_COLORS};
use malakt_words::{mark, say};

use crate::ai::ShellPlace;
use crate::ai_view::{docked_width, PaneMode, TASKS_MIN};
use crate::feel::{self, Grip, Lit, Sunk, TabLook};
use crate::scroll::Menus;
use crate::shadow::{Elevate, Elevation};
use crate::state::{
    AiEditor, Column, CommentMode, Compose, Detail, DropTarget, Editing, MainView, Modal, Nav,
    SubModal, When, RAIL_WIDTH,
};
use crate::ws_drag::{Spot as WsSpot, Zone as WsZone};
use crate::{Dismiss, LockNow, NewWindow, PanePrefix, ToggleAi};
use malakt_core::{Id, Person};

pub(crate) const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

const ICONS_SHOWN: usize = 400;
const PERSON_ROW_HEIGHT: Pixels = gpui_kit::px(34. * crate::UI_SCALE);
const TILE_ICON_SIZE: Pixels = px(18.);
const CARD_ICON_SIZE: Pixels = px(32.);
const PICKER_ICON_SIZE: Pixels = px(36.);
pub(crate) const HEADER_HEIGHT: Pixels = px(46.);
const LIST_MIN: f32 = 320.;
const LIST_ROOM: f32 = 400.;
const LAST_COMMENT_TIP_LINES: usize = 12;
const LAST_COMMENT_TIME_FROM: f32 = 160.;
const ROW_HEIGHT: Pixels = px(60.);
const CARD_HEIGHT: Pixels = px(96.);
const LIST_INDENT: Pixels = px(24.);
const FOLDER_HEIGHT: Pixels = px(44.);

fn task_height(table: bool, density: crate::theme::Rows) -> Pixels {
    if table {
        ROW_HEIGHT * density.rows()
    } else {
        CARD_HEIGHT * density.cards()
    }
}

fn due_height(narrow: bool, density: crate::theme::Rows) -> Pixels {
    task_height(true, density) * if narrow { 1. } else { 0.72 }
}

pub(crate) fn row_sizes(
    rows: &[ListRow],
    table: bool,
    density: crate::theme::Rows,
) -> (std::rc::Rc<Vec<Size<Pixels>>>, Pixels) {
    let task = task_height(table, density);
    let mut total = px(0.);
    let sizes = rows
        .iter()
        .map(|row| {
            let height = match row {
                ListRow::Task { .. } => task,
                ListRow::Folder { .. } => FOLDER_HEIGHT * density.rows(),
            };
            total += height;
            size(px(0.), height)
        })
        .collect();
    (std::rc::Rc::new(sizes), total)
}

const MORE_ROOM: f32 = 32.;
const NOTICES_BAR_GUTTER: f32 = 16.;

fn row_more(id: impl Into<ElementId>, active: bool, group: &SharedString, cx: &App) -> Unpressed {
    let ink = cx.theme().foreground;
    let group = group.clone();
    button(id)
        .icon(app_icon("ellipsis"))
        .map_button(|button| {
            button.custom(
                ButtonCustomVariant::new(cx)
                    .color(gpui_kit::transparent_black())
                    .foreground(ink)
                    .hover(ink.opacity(0.08))
                    .active(ink.opacity(0.16)),
            )
        })
        .small()
        .when(!active, |b| {
            b.opacity(0.).group_hover(group, |s| s.opacity(1.))
        })
}

fn with_more(link: Stateful<Div>, more: impl IntoElement) -> impl IntoElement {
    link.relative()
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(4.))
                .flex()
                .items_center()
                .child(more),
        )
        .test_support()
}

pub(crate) trait Framed {
    fn framed(self, cx: &App) -> Self;
    fn danger_framed(self, cx: &App) -> Self;
}

impl Framed for Unpressed {
    fn framed(self, cx: &App) -> Self {
        self.map_button(|button| button.framed(cx))
    }

    fn danger_framed(self, cx: &App) -> Self {
        self.map_button(|button| button.danger_framed(cx))
    }
}

impl Framed for Button {
    fn framed(self, cx: &App) -> Self {
        let theme = cx.theme();
        let (hover, active) = feel::button(theme.accent, theme.primary.opacity(0.4), cx);
        self.custom(
            ButtonCustomVariant::new(cx)
                .color(theme.background)
                .foreground(theme.foreground)
                .hover(hover)
                .active(active),
        )
        .bg(theme.background)
        .border_1()
        .border_color(theme.border)
        .elevate(Elevation::Low, cx)
    }

    fn danger_framed(self, cx: &App) -> Self {
        let theme = cx.theme();
        self.custom(
            ButtonCustomVariant::new(cx)
                .color(theme.background)
                .foreground(theme.danger)
                .hover(theme.danger)
                .active(theme.danger_active)
                .pointed_foreground(theme.danger_foreground)
                .pointed_border(theme.danger),
        )
        .bg(theme.background)
        .border_1()
        .border_color(theme.danger.opacity(0.4))
        .elevate(Elevation::Low, cx)
    }
}

fn status_look<B: Framed + ButtonVariants>(button: B, status: Status, cx: &App) -> B {
    if status == Status::Completed {
        button.success()
    } else {
        button.framed(cx)
    }
}

pub(crate) fn window_controls(
    height: Pixels,
    floating: bool,
    window: &Window,
    cx: &App,
) -> Option<Div> {
    if cfg!(target_os = "macos") {
        return None;
    }
    #[cfg(target_os = "linux")]
    if !matches!(window.window_decorations(), Decorations::Client { .. }) {
        return None;
    }
    let theme = cx.theme().clone();
    let supported = window.window_controls();
    let max = if window.is_maximized() {
        IconName::WindowRestore
    } else {
        IconName::WindowMaximize
    };
    let buttons = [
        (
            "window-minimize",
            IconName::WindowMinimize,
            WindowControlArea::Min,
            supported.minimize,
        ),
        (
            "window-maximize",
            max,
            WindowControlArea::Max,
            supported.maximize,
        ),
        (
            "window-close",
            IconName::WindowClose,
            WindowControlArea::Close,
            true,
        ),
    ];
    let mut controls = row().flex_none().ml_1();
    for (id, icon, area, shown) in buttons {
        if !shown {
            continue;
        }
        let close = area == WindowControlArea::Close;
        let (hover_bg, hover_fg, active_bg) = if close {
            (
                theme.danger.opacity(0.2),
                theme.danger,
                theme.danger.opacity(0.35),
            )
        } else {
            (
                theme.secondary_hover,
                theme.foreground,
                theme.secondary_active,
            )
        };
        controls = controls.child(
            div()
                .id(id)
                .w(rems(2.5))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .map(|d| {
                    if floating {
                        d.h_6().rounded(feel::md())
                    } else {
                        d.h(height)
                    }
                })
                .text_color(theme.foreground)
                .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
                .active(move |s| s.bg(active_bg).text_color(hover_fg))
                .when(cfg!(target_os = "windows"), |d| d.window_control_area(area))
                .when(!cfg!(target_os = "windows"), |d| {
                    d.on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        match area {
                            WindowControlArea::Min => window.minimize_window(),
                            WindowControlArea::Max => window.zoom_window(),
                            _ => crate::close_window(window, cx),
                        }
                    })
                })
                .child(Icon::new(icon).small())
                .when(close, |d| d.relative().child(crate::close_guard::mark()))
                .test_support(),
        );
    }
    Some(controls)
}

pub(crate) fn window_menu(
    menu: PopupMenu,
    main: Option<WeakEntity<MainView>>,
    panes: Option<WeakEntity<MainView>>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let unlocked = crate::db::shared(cx).read(cx).unlocked;
    let host = panes.and_then(|p| p.upgrade()).filter(|_| unlocked);
    let split = host.clone().filter(|p| p.read(cx).layout.panes().len() > 1);
    let supported = window.window_controls();
    let (max_icon, max_label) = if window.is_maximized() {
        (IconName::WindowRestore, say!("元のサイズに戻す"))
    } else {
        (IconName::WindowMaximize, say!("最大化"))
    };
    let (full_icon, full_label) = if window.is_fullscreen() {
        ("minimize-2", say!("全画面を終了"))
    } else {
        ("maximize-2", say!("全画面"))
    };
    let (top_icon, top_label) = if crate::on_top::is_on(window, cx) {
        ("pin-off", say!("最前面の表示を解除"))
    } else {
        ("pin", say!("常に最前面に表示"))
    };
    let menu = menu.item(
        PopupMenuItem::new(say!("ロックする"))
            .icon(app_icon("lock"))
            .action(Box::new(LockNow))
            .disabled(!unlocked),
    );
    let menu = if unlocked {
        menu.submenu_with_icon(
            Some(app_icon("app-window")),
            say!("新しいウィンドウ"),
            window,
            cx,
            |menu, _, _| {
                menu.item(
                    PopupMenuItem::new(say!("タスク"))
                        .icon(app_icon("list-todo"))
                        .action(Box::new(NewWindow)),
                )
                .item(
                    PopupMenuItem::new(say!("ポモドーロ"))
                        .icon(app_icon("timer"))
                        .action(Box::new(crate::pomodoro::OpenPomodoro)),
                )
                .item(
                    PopupMenuItem::new(say!("タイマー"))
                        .icon(app_icon("alarm-clock"))
                        .action(Box::new(crate::timer::OpenTimer)),
                )
            },
        )
    } else {
        menu
    };
    menu.when(unlocked, |menu| {
        menu.item(
            PopupMenuItem::new(say!("設定"))
                .icon(app_icon("settings"))
                .action(Box::new(crate::shortcuts::OpenSettings))
                .on_click(move |_, _, cx| crate::open_settings_in(main.as_ref(), None, cx)),
        )
    })
    .item(
        PopupMenuItem::new(say!("キー操作"))
            .icon(app_icon("keyboard"))
            .action(Box::new(crate::shortcuts::ShowKeys))
            .on_click(|_, window, cx| crate::keys_help::open_from_menu(window, cx)),
    )
    .when_some(host, |menu, host| {
        menu.item(
            PopupMenuItem::new(say!("中身を変える…"))
                .icon(app_icon("panels-top-left"))
                .on_click(move |_, window, cx| {
                    host.update(cx, |view, cx| {
                        let focus = view.layout.focus();
                        view.pick_pane_content(focus, window, cx)
                    })
                }),
        )
    })
    .separator()
    .when(supported.minimize, |menu| {
        menu.item(
            PopupMenuItem::new(say!("最小化"))
                .icon(Icon::new(IconName::WindowMinimize))
                .on_click(|_, window, _| window.minimize_window()),
        )
    })
    .when(supported.maximize, |menu| {
        menu.item(
            PopupMenuItem::new(max_label)
                .icon(Icon::new(max_icon))
                .on_click(|_, window, _| window.zoom_window()),
        )
    })
    .item(
        PopupMenuItem::new(full_label)
            .icon(app_icon(full_icon))
            .action(Box::new(crate::shortcuts::ToggleFullscreen))
            .on_click(|_, window, _| window.toggle_fullscreen()),
    )
    .item(
        PopupMenuItem::new(top_label)
            .icon(app_icon(top_icon))
            .on_click(|_, window, cx| crate::on_top::toggle(window, cx)),
    )
    .when_some(split, |menu, panes| {
        menu.item(
            PopupMenuItem::new(say!("幅を均等にする"))
                .icon(app_icon("columns-3"))
                .on_click(move |_, _, cx| {
                    panes.update(cx, |view, cx| {
                        view.layout.even_all();
                        cx.notify();
                    })
                }),
        )
    })
    .separator()
    .when(!crate::closing_ends_app(window, cx), |menu| {
        menu.item(
            PopupMenuItem::new(say!("ウィンドウを閉じる"))
                .icon(Icon::new(IconName::WindowClose))
                .on_click(|_, window, cx| crate::close_window(window, cx)),
        )
    })
    .item(
        PopupMenuItem::new(say!("終了"))
            .icon(app_icon("power"))
            .action(Box::new(crate::Quit))
            .on_click(|_, _, cx| crate::end_app_soon(cx)),
    )
}

pub(crate) fn page_fill(theme: &gpui_kit::component::Theme, cx: &App) -> Hsla {
    match crate::theme::backdrop(cx) {
        Some(backdrop) => theme.background.opacity(backdrop.alpha * 0.45),
        None => theme.background,
    }
}

fn glass(color: Hsla, cx: &App) -> Hsla {
    match crate::theme::backdrop(cx) {
        Some(backdrop) => color.opacity(backdrop.alpha),
        None => color,
    }
}

const APPEARANCE_WIDTH: Pixels = px(1280.);
const WS_SETTINGS_WIDTH: Pixels = px(680.);
const APPEARANCE_HEIGHT: Pixels = px(700.);
const PREVIEW_WIDTH: Pixels = px(300.);
const PREVIEW_FRAME_HEIGHT: Pixels = px(236.);
const PREVIEW_INSET: Pixels = px(12.);
const SETTINGS_PREVIEW_WIDTH: Pixels = px(1080.);
const SETTINGS_COMPACT_WIDTH: Pixels = px(760.);
pub(crate) const NARROW: Pixels = px(448.);
const THEME_CHOICES: [(crate::theme::Choice, &str); 3] = [
    (crate::theme::Choice::Light, "sun"),
    (crate::theme::Choice::Dark, "moon"),
    (crate::theme::Choice::System, "monitor"),
];
const SETTINGS_CONTENT_WIDTH: Pixels = px(860.);
const SETTINGS_SIDE_WIDTH: Pixels = px(154.);
pub(crate) const CONTROL_WIDTH: Pixels = px(220.);
const PRESET_WIDTH: Pixels = px(124.);

fn alert_kind(timed: bool) -> (&'static [u32], fn(u32) -> String) {
    use malakt_core::alert;
    if timed {
        (&alert::TIMED_CHOICES, alert::timed_label)
    } else {
        (&alert::DATE_CHOICES, alert::date_label)
    }
}

pub(crate) struct SettingsLaid {
    query: String,
    pages: Vec<crate::state::SettingsPage>,
    items: Vec<Setting>,
    shown: Vec<crate::state::CustomizeSection>,
    compact: bool,
    arrange: Arrange,
    with_preview: bool,
}

pub(crate) fn settings_list_state(cx: &mut Context<MainView>) -> ListState {
    let state = ListState::new(0, ListAlignment::Top, px(240.));
    let view = cx.entity().downgrade();
    state.set_scroll_handler(move |_, _, cx| {
        if let Some(view) = view.upgrade() {
            view.update(cx, |this, cx| {
                if this.appearance_pinned {
                    this.appearance_pinned = false;
                    this.parts.redraw_part(PART_SETTINGS_NAV, cx);
                }
            });
        }
    });
    state
}

pub(crate) struct Setting {
    section: crate::state::CustomizeSection,
    key: SettingKey,
    name: &'static str,
    note: Option<&'static str>,
    words: String,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SettingKey {
    Themes,
    Layouts,
    Scene,
    Clear,
    Blur,
    Font,
    MonoFont,
    Color(crate::theme::Slot),
    TextZoom,
    Density,
    DueFormat,
    ChatTime,
    Language,
    Feel,
    Cards,
    Float,
    AppNameShown,
    AppName,
    AppIcon,
    Ai(crate::ai_settings::AiRow),
    LockOn,
    AutoLock,
    LockedNotices,
    LockBot,
    Reminders,
    Autostart,
    Version,
    AutoUpdate,
    EarlyUpdate,
    SmartUpdate,
    Export,
    Import,
    Download(crate::download_settings::DownloadRow),
    BrowserData,
    TabsBeside,
    AlertTimed,
    AlertDate,
    AlertHour,
    DoneOn,
    DoneWhen,
    DoneRoles,
    DonePeople,
    DoneWorkspaces,
    NoticeKeep,
    LockNow,
    McpKeyless,
    McpKeys,
    PhoneAccess,
    McpHttp,
    People,
    CalDav,
    Keys,
    PaneKeys,
    SettingsArrange,
    NewWindow,
    Pomodoro,
    Timer,
    Plugins,
    PluginFolders,
    TaskStatus,
    TaskPriority,
    TaskAssignee,
    TaskDue,
    TaskWorkspace,
    TaskRemember,
    TaskAllDone,
    TimeBasis,
    StatsPeriod,
    StatsWeek,
    WorkspaceFirst,
    WorkspaceAiIcon,
    WorkspaceSettings,
}

impl SettingKey {
    fn folds(self) -> bool {
        use crate::ai_settings::AiRow as Ai;
        use crate::download_settings::DownloadRow as Download;
        matches!(
            self,
            SettingKey::Ai(
                Ai::Custom
                    | Ai::Server
                    | Ai::UsageShell
                    | Ai::AgentShell
                    | Ai::ClaudeQuota
                    | Ai::Coordinator
                    | Ai::BrowserLinks
                    | Ai::Shell
                    | Ai::AcpShell
                    | Ai::WatchMinutes
                    | Ai::WatchInstruction
                    | Ai::CatchRecent
            ) | SettingKey::Download(Download::Ask | Download::Subfolder)
                | SettingKey::MonoFont
                | SettingKey::Color(crate::theme::Slot::Light | crate::theme::Slot::Dark)
                | SettingKey::Density
                | SettingKey::Feel
                | SettingKey::McpHttp
        )
    }

    fn listed(self) -> bool {
        use crate::ai_settings::AiRow as Ai;
        matches!(
            self,
            SettingKey::Ai(
                Ai::Bots
                    | Ai::Skills
                    | Ai::Routines
                    | Ai::Schedules
                    | Ai::CatchRules
                    | Ai::CatchRecent
                    | Ai::WatchInstruction
            ) | SettingKey::People
                | SettingKey::McpKeys
                | SettingKey::Plugins
        )
    }

    fn list_title(self) -> &'static str {
        match self {
            SettingKey::Ai(row) => row.name(),
            SettingKey::People => say!("担当者"),
            SettingKey::McpKeys => say!("アクセスキー"),
            _ => say!("プラグイン"),
        }
    }

    fn list_id(self) -> (&'static str, usize) {
        let ix = match self {
            SettingKey::Ai(row) => row as usize,
            SettingKey::People => crate::ai_settings::AiRow::ALL.len(),
            SettingKey::McpKeys => crate::ai_settings::AiRow::ALL.len() + 1,
            _ => crate::ai_settings::AiRow::ALL.len() + 2,
        };
        ("settings-list", ix)
    }

    fn nested(self) -> bool {
        matches!(
            self,
            SettingKey::Clear
                | SettingKey::Blur
                | SettingKey::AppName
                | SettingKey::AutoLock
                | SettingKey::LockNow
                | SettingKey::LockedNotices
                | SettingKey::LockBot
                | SettingKey::DoneWhen
                | SettingKey::DoneRoles
                | SettingKey::DonePeople
                | SettingKey::DoneWorkspaces
        )
    }
}

impl Setting {
    pub(crate) fn new(
        section: crate::state::CustomizeSection,
        key: SettingKey,
        name: &'static str,
        note: Option<&'static str>,
        words: String,
    ) -> Self {
        Setting {
            section,
            key,
            name,
            note,
            words: words.to_lowercase(),
        }
    }

    fn matches(&self, query: &str) -> bool {
        self.name.to_lowercase().contains(query)
            || self.note.is_some_and(|n| n.to_lowercase().contains(query))
            || self.section.label().to_lowercase().contains(query)
            || self.words.contains(query)
    }
}

pub(crate) const FLOAT_GAP: Pixels = px(8.);
pub(crate) const FLOAT_CORNER: Pixels = px(16.);
const CARD_LINE: Pixels = gpui_kit::px(1.);

pub(crate) fn floating_card(fill: Hsla, edges: [Pixels; 4], cx: &App) -> Div {
    let [top, right, bottom, left] = edges;
    div()
        .absolute()
        .top(top)
        .right(right)
        .bottom(bottom)
        .left(left)
        .rounded(FLOAT_CORNER)
        .overflow_hidden()
        .border_1()
        .border_color(feel::rim(cx))
        .bg(fill)
        .map(|d| match feel::panel_shadow(cx) {
            Some(shadow) => d.shadow(shadow),
            None => d.elevate(Elevation::Low, cx),
        })
}

pub(crate) fn card_inside(edges: [Pixels; 4]) -> Div {
    let [top, right, bottom, left] = edges;
    div()
        .absolute()
        .top(top + CARD_LINE)
        .right(right + CARD_LINE)
        .bottom(bottom + CARD_LINE)
        .left(left + CARD_LINE)
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(FLOAT_CORNER - CARD_LINE)
}

fn padding_in_card(pad: Pixels, edge: Pixels, floating: bool) -> Pixels {
    if floating {
        (pad - edge - CARD_LINE).max(Pixels::ZERO)
    } else {
        pad
    }
}

pub(crate) fn floating_clip(edges: [Pixels; 4], under_bar: bool, content: impl IntoElement) -> Div {
    let [top, right, bottom, left] = edges;
    let top = if under_bar { top } else { top + CARD_LINE };
    let (right, bottom, left) = (right + CARD_LINE, bottom + CARD_LINE, left + CARD_LINE);
    let corner = FLOAT_CORNER - CARD_LINE;
    div()
        .absolute()
        .top(top)
        .right(right)
        .bottom(bottom)
        .left(left)
        .overflow_hidden()
        .rounded_b(corner)
        .when(!under_bar, |d| d.rounded_t(corner))
        .child(
            div()
                .absolute()
                .top(-top)
                .right(-right)
                .bottom(-bottom)
                .left(-left)
                .child(content),
        )
}

fn page_bottom(cx: &App) -> Pixels {
    if crate::theme::floating(cx) {
        FLOAT_GAP + px(1.)
    } else {
        px(0.)
    }
}

pub(crate) fn lone_pane_frame(cx: &App) -> Div {
    div().size_full().when(crate::theme::floating(cx), |d| {
        d.pt(FLOAT_GAP / 2. + px(1.))
            .pl(FLOAT_GAP / 2. + px(1.))
            .pr(FLOAT_GAP + px(1.))
            .pb(FLOAT_GAP + px(1.))
    })
}

pub(crate) fn bot_pane_frame(cx: &App) -> Div {
    div().size_full().when(crate::theme::floating(cx), |d| {
        d.pl(FLOAT_GAP / 2. + px(1.))
            .pr(FLOAT_GAP + px(1.))
            .pb(FLOAT_GAP + px(1.))
    })
}

thread_local! {
    static BACKDROP_AT: std::cell::RefCell<Vec<(WindowId, Bounds<Pixels>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn backdrop_layer(cx: &App) -> Option<impl IntoElement> {
    let image = crate::theme::backdrop(cx)?.image.clone();
    Some(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let id = window.window_handle().window_id();
                BACKDROP_AT.with_borrow_mut(|at| {
                    at.retain(|(other, _)| *other != id);
                    at.push((id, bounds));
                });
                let fit = ObjectFit::Cover.get_bounds(bounds, image.size(0));
                if let Err(error) =
                    window.paint_image(bounds, fit, Corners::default(), image.clone(), 0, false)
                {
                    eprintln!("背景の画像を描けませんでした: {error}");
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
}

fn frosted_glass(corners: Corners<Pixels>, fills: Vec<Hsla>, cx: &App) -> Option<impl IntoElement> {
    let image = crate::theme::backdrop(cx)?.frosted.clone();
    Some(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let id = window.window_handle().window_id();
                let under = BACKDROP_AT
                    .with_borrow(|at| at.iter().find(|(other, _)| *other == id).map(|(_, b)| *b))
                    .unwrap_or_else(|| Bounds::new(Point::default(), window.viewport_size()));
                let fit = ObjectFit::Cover.get_bounds(under, image.size(0));
                if let Err(error) =
                    window.paint_image(bounds, fit, corners, image.clone(), 0, false)
                {
                    eprintln!("パネルの後ろの画像を描けませんでした: {error}");
                }
                for color in fills {
                    window.paint_quad(fill(bounds, color).corner_radii(corners));
                }
            },
        )
        .absolute()
        .inset_0(),
    )
}

fn scene_thumbnail(scene: &crate::theme::Scene, dark: bool) -> Option<Arc<Image>> {
    use std::sync::OnceLock;
    static MADE: OnceLock<[Option<Arc<Image>>; 6]> = OnceLock::new();
    let made = MADE.get_or_init(|| {
        use crate::theme::Scene;
        [
            (Scene::Sky, false),
            (Scene::Sky, true),
            (Scene::Forest, false),
            (Scene::Forest, true),
            (Scene::Dusk, false),
            (Scene::Dusk, true),
        ]
        .map(|(scene, dark)| {
            crate::theme::bundled(&scene, dark)
                .map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes.to_vec())))
        })
    });
    let at = match scene {
        crate::theme::Scene::Sky => 0,
        crate::theme::Scene::Forest => 2,
        crate::theme::Scene::Dusk => 4,
        _ => return None,
    };
    made[at + usize::from(dark)].clone()
}

pub(crate) fn field_name(label: &'static str, width: Pixels, cx: &App) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("field-{label}")))
        .w(width)
        .flex_none()
        .h_6()
        .flex()
        .items_center()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(label)
        .test_support()
}

pub(crate) fn row() -> Div {
    div().flex().flex_row().items_center()
}

pub(crate) fn col() -> Div {
    div().flex().flex_col()
}

fn settings_version(view: Entity<MainView>, cx: &App) -> Div {
    let theme = cx.theme().clone();
    col()
        .gap_2()
        .items_start()
        .child(
            crate::build_label::build_label("settings-version-label", "v", cx)
                .text_xs()
                .text_color(theme.muted_foreground),
        )
        .children(crate::update::ready_version(cx).map(|version| {
            col()
                .id("settings-update-card")
                .w_full()
                .gap_2()
                .p_3()
                .rounded(px(12.))
                .overflow_hidden()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(say!("新しいバージョン")),
                )
                .child(
                    div()
                        .id("settings-update-version")
                        .aria_label(version.clone())
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .map(|name| {
                            let released = malakt_update::commit_of(&version)
                                .is_none()
                                .then(|| (version.clone(), format!("v{version}")));
                            let early = crate::update::ready_tag(cx)
                                .map(|tag| (tag.clone(), tag.to_string()));
                            match released.or(early) {
                                Some((shown, tag)) => name.child(crate::build_label::release_link(
                                    "settings-update-release".into(),
                                    shown,
                                    format!("{}{tag}", crate::build_label::RELEASES),
                                    cx,
                                )),
                                None => name.child(malakt_update::title(&version)),
                            }
                        })
                        .test_support(),
                )
                .child(feel::gloss(
                    button("settings-update-now")
                        .icon(app_icon("refresh-cw"))
                        .label(say!("再起動して更新"))
                        .primary()
                        .small()
                        .on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| this.update_now(cx));
                        })
                        .w_full(),
                ))
                .test_support()
        }))
}

fn update_button(cx: &mut Context<MainView>) -> Option<AnyElement> {
    crate::update::menu_label(cx)?;
    if crate::update::ready_version(cx).is_some() {
        let restart = button("update-restart")
            .icon(app_icon("circle-arrow-up"))
            .primary()
            .small()
            .tooltip(say!("再起動して更新"))
            .on_click(cx.listener(|this, _, _, cx| this.update_now(cx)));
        return Some(feel::gloss(restart).into_any_element());
    }
    let (asked, failed) = {
        let progress = crate::update::shared(cx);
        let progress = progress.read(cx);
        (progress.asked, progress.failed)
    };
    let signal = if asked {
        Signal::Updating
    } else {
        Signal::Online
    };
    let check = button("update-check")
        .icon(gpui_kit::component::Icon::empty())
        .ghost()
        .small()
        .tooltip(say!("更新を確認する"))
        .on_click(|_, _, cx| crate::update::ask(cx));
    Some(
        SyncMark::new("update-check-mark", signal)
            .failed(failed)
            .over(feel::gloss(check))
            .into_any_element(),
    )
}

fn sidebar_version(rem: Pixels, cx: &App) -> impl IntoElement {
    crate::build_label::build_label("sidebar-version", "v", cx)
        .flex_none()
        .px(rem * 0.75)
        .py_1p5()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .id("sidebar-version-row")
        .test_support()
}

fn compact_version(cx: &mut Context<MainView>) -> AnyElement {
    let view = cx.entity();
    let ready = crate::update::ready_version(cx).is_some();
    let trigger = button("settings-version")
        .icon(app_icon(if ready { "refresh-cw" } else { "info" }))
        .tooltip(say!("バージョン"))
        .small();
    let trigger = if ready {
        trigger.primary()
    } else {
        trigger.ghost()
    };
    gpui_kit::component::popover::Popover::new("settings-version-menu")
        .anchor(Anchor::BottomLeft)
        .w(px(220.))
        .trigger(trigger.on_click(|_, _, _| {}))
        .content(move |_, _, cx| settings_version(view.clone(), cx))
        .into_any_element()
}

fn settings_sides<T: Styled>(list: T, compact: bool) -> T {
    if compact {
        list.pl_5().pr_4()
    } else {
        list.pl_6().pr_5()
    }
}

pub(crate) fn setting_card(cx: &App) -> Div {
    let theme = cx.theme();
    col()
        .px_4()
        .rounded(feel::lg())
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border.opacity(0.6))
}

fn note_mark(
    name: &'static str,
    note: &'static str,
    theme: &gpui_kit::component::Theme,
) -> AnyElement {
    div()
        .id(SharedString::from(format!("setting-note-{name}")))
        .flex_none()
        .child(app_icon("info").small().text_color(theme.muted_foreground))
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(note).build(window, cx)
        })
        .test_support()
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn setting_line(
    name: &'static str,
    note: Option<&'static str>,
    control: AnyElement,
    wide: bool,
    first: bool,
    narrow: bool,
    tight: bool,
    theme: &gpui_kit::component::Theme,
) -> AnyElement {
    let label = col()
        .when(narrow, |d| d.flex_auto().min_w_0())
        .when(!narrow, |d| d.flex_1().min_w(px(160.)))
        .gap_0p5()
        .map(|d| match note {
            Some(note) if tight => d.child(
                row()
                    .gap_1()
                    .child(div().min_w_0().text_sm().child(name))
                    .child(note_mark(name, note, theme)),
            ),
            _ => d
                .when(!name.is_empty(), |d| d.child(div().text_sm().child(name)))
                .when_some(note, |d, note| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(note),
                    )
                }),
        });
    let control = if narrow && !wide {
        col()
            .min_w_0()
            .max_w_full()
            .child(control)
            .into_any_element()
    } else {
        control
    };
    let label = (!name.is_empty() || note.is_some()).then_some(label);
    let line = if wide {
        col()
            .map(|d| {
                if tight {
                    d.py_2().gap_2()
                } else {
                    d.py_4().gap_3()
                }
            })
            .children(label)
            .child(control)
    } else {
        row()
            .flex_wrap()
            .justify_end()
            .map(|d| {
                if tight {
                    d.py_1p5().min_h(px(44.))
                } else {
                    d.py_4()
                }
            })
            .gap_x_4()
            .gap_y_2()
            .children(label)
            .child(control)
    };
    line.when(!first, |d| {
        d.border_t_1().border_color(theme.border.opacity(0.6))
    })
    .into_any_element()
}

pub(crate) fn on_off(on: bool, switch: impl IntoElement, cx: &App) -> AnyElement {
    let theme = cx.theme();
    row()
        .gap_2()
        .flex_none()
        .child(
            div()
                .text_sm()
                .text_color(if on {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .child(if on { say!("オン") } else { say!("オフ") }),
        )
        .child(switch)
        .into_any_element()
}

fn menu_choice(
    id: &'static str,
    shown: SharedString,
    theme: &gpui_kit::component::Theme,
) -> Unpressed {
    button(id)
        .outline()
        .w(CONTROL_WIDTH)
        .max_w_full()
        .h_8()
        .child(
            row()
                .min_w_0()
                .gap_2()
                .child(div().flex_1().min_w_0().truncate().child(shown))
                .child(
                    app_icon("chevron-down")
                        .small()
                        .text_color(theme.muted_foreground),
                ),
        )
}

fn percent_bar(percent: u8, width: Pixels, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .w(width)
        .h(px(6.))
        .flex_none()
        .rounded_full()
        .bg(theme.muted)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(f32::from(percent.min(100)) / 100.))
                .rounded_full()
                .bg(theme.primary),
        )
}

pub(crate) fn md_style() -> TextViewStyle {
    TextViewStyle::default().table_cell(StyleRefinement::default().px(px(12. * crate::UI_SCALE)))
}

pub(crate) fn selectable_text(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    cx: &App,
) -> gpui_kit::base::SelectableText {
    gpui_kit::base::SelectableText::new(id, text).selection_color(cx.theme().selection)
}

pub(crate) fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    cx: &App,
) -> Stateful<Div> {
    chip_frame(id, active, cx).child(label.into())
}

pub(crate) fn chip_frame(id: impl Into<ElementId>, active: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    div()
        .id(id)
        .aria_selected(active)
        .px_2()
        .py_0p5()
        .rounded(feel::md())
        .border_1()
        .text_sm()
        .cursor_pointer()
        .flex_none()
        .when(active, |d| {
            d.bg(theme.primary)
                .text_color(theme.primary_foreground)
                .border_color(theme.primary)
        })
        .when(!active, |d| {
            d.border_color(theme.border).lit(theme.secondary_hover, cx)
        })
}

pub(crate) fn remove_x(
    id: impl Into<ElementId>,
    tip: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    round_icon(id, "x", tip, on_click, cx)
}

pub(crate) fn round_icon(
    id: impl Into<ElementId>,
    icon: &'static str,
    tip: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let tip: SharedString = tip.into();
    let ink = theme.accent_foreground;
    div()
        .id(id)
        .flex_none()
        .size_6()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .lit(theme.accent, cx)
        .sunk(theme.primary.opacity(0.4), cx)
        .hover(move |s| s.text_color(ink))
        .child(app_icon(icon).size_3p5())
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
        })
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            on_click(event, window, cx);
        })
}

pub(crate) use malakt_core::view::file_icon;

fn status_color(status: Status, cx: &App) -> Hsla {
    let theme = cx.theme();
    match status {
        Status::NeedsAction => theme.foreground,
        Status::InProcess => theme.info,
        Status::Completed => theme.success,
        Status::Cancelled => theme.muted_foreground,
    }
}

pub(crate) fn status_icon(status: Status) -> &'static str {
    match status {
        Status::NeedsAction => "circle",
        Status::InProcess => "circle-dot",
        Status::Completed => "circle-check",
        Status::Cancelled => "circle-x",
    }
}

fn status_badge(status: Status, cx: &App) -> Div {
    let theme = cx.theme();
    row()
        .gap_1()
        .flex_none()
        .px_2()
        .py_0p5()
        .rounded_full()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .child(
            app_icon(status_icon(status))
                .xsmall()
                .text_color(status_color(status, cx)),
        )
        .child(status.label())
}

const BUBBLE_LIMIT: u32 = 99;

pub(crate) fn bubble_text(count: u32) -> Option<String> {
    match count {
        0 => None,
        n if n > BUBBLE_LIMIT => Some(format!("{BUBBLE_LIMIT}+")),
        n => Some(n.to_string()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Bubble {
    Bell,
    Nav,
}

impl Bubble {
    pub(crate) const fn height(self) -> f32 {
        match self {
            Bubble::Bell => 1.125,
            Bubble::Nav => 1.25,
        }
    }

    pub(crate) const fn text(self) -> f32 {
        match self {
            Bubble::Bell => 0.6875,
            Bubble::Nav => 0.75,
        }
    }

    pub(crate) const fn pad(self) -> f32 {
        match self {
            Bubble::Bell => 0.25,
            Bubble::Nav => 0.375,
        }
    }
}

fn place_section(place: malakt_core::notice::Place) -> crate::state::CustomizeSection {
    use crate::state::CustomizeSection;
    match place {
        malakt_core::notice::Place::Sync => CustomizeSection::Sync,
        malakt_core::notice::Place::Notices => CustomizeSection::Notices,
        malakt_core::notice::Place::Update => CustomizeSection::Update,
    }
}

pub(crate) fn count_bubble(
    id: impl Into<ElementId>,
    count: u32,
    size: Bubble,
    corner: Option<(Pixels, Pixels)>,
    cx: &App,
) -> Option<impl IntoElement> {
    let text = bubble_text(count)?;
    let theme = cx.theme();
    let height = rems(size.height());
    Some(
        div()
            .id(id)
            .role(gpui_kit::Role::Label)
            .aria_value(text.clone())
            .when_some(corner, |d, (top, right)| d.absolute().top(top).right(right))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(height)
            .min_w(height)
            .px(rems(size.pad()))
            .rounded_full()
            .bg(theme.danger)
            .text_color(theme.danger_foreground)
            .text_size(rems(size.text()))
            .line_height(height)
            .font_weight(FontWeight::BOLD)
            .whitespace_nowrap()
            .child(text)
            .test_support(),
    )
}

fn value_shown(shown: Div) -> impl IntoElement {
    row()
        .id("value")
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .child(shown.min_w_0().truncate())
        .test_support()
}

fn status_items(
    mut menu: PopupMenu,
    view: &WeakEntity<MainView>,
    task: &Id,
    current: Status,
) -> PopupMenu {
    for status in Status::ALL {
        let (view, task) = (view.clone(), task.clone());
        menu = menu.item(
            PopupMenuItem::new(status.label())
                .checked(status == current)
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.set_status(&task, status, cx));
                }),
        );
    }
    let (view, task) = (view.clone(), task.clone());
    menu.separator()
        .item(
            PopupMenuItem::new(say!("コメントを付けて変更…")).on_click(move |_, window, cx| {
                let _ = view.update(cx, |this, cx| this.ask_status(&task, window, cx));
            }),
        )
}

fn person_items(
    mut menu: PopupMenu,
    view: &WeakEntity<MainView>,
    others: &[(Id, SharedString)],
) -> PopupMenu {
    for (id, name) in others {
        let (view, id) = (view.clone(), id.clone());
        menu = menu.item(PopupMenuItem::new(name.clone()).on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| this.register_assignee(&id, cx));
        }));
    }
    if !others.is_empty() {
        menu = menu.separator();
    }
    let view = view.clone();
    menu.item(
        PopupMenuItem::new(say!("新規担当として登録")).on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| this.add_assignee_person(window, cx));
        }),
    )
}

fn person_workspace_items(
    menu: PopupMenu,
    view: &WeakEntity<MainView>,
    person: &Id,
    current: &[Id],
    roots: &[(Id, SharedString)],
) -> PopupMenu {
    let mut menu = menu.item({
        let (view, person) = (view.clone(), person.clone());
        PopupMenuItem::new(say!("すべてのワークスペース"))
            .checked(current.is_empty())
            .on_click(move |_, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.set_person_workspaces(&person, Vec::new(), cx)
                });
            })
    });
    if !roots.is_empty() {
        menu = menu.separator();
    }
    for (id, name) in roots {
        let (view, person, id) = (view.clone(), person.clone(), id.clone());
        menu = menu.item(
            PopupMenuItem::new(name.clone())
                .checked(current.contains(&id))
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.toggle_person_workspace(&person, &id, cx)
                    });
                }),
        );
    }
    menu
}

fn priority_label(priority: Prio, cx: &App) -> Div {
    let theme = cx.theme();
    let (icon, color) = match priority {
        Prio::High => ("signal-high", rgb(0xb04e1c).into()),
        Prio::Mid => ("signal-medium", rgb(0x80660d).into()),
        Prio::Low => ("signal-low", theme.muted_foreground),
        Prio::None => {
            return row()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("—");
        }
    };
    row()
        .gap_1p5()
        .text_sm()
        .when(priority == Prio::Low, |d| d.text_color(color))
        .child(app_icon(icon).small().text_color(color))
        .child(priority.label())
}

const COMMENT_FACE: Pixels = px(24.);
const MENTION_FACE: Pixels = px(18.);
const COMMENT_BUBBLE: Pixels = px(14.);
const COMMENT_LANE_BASIS: Pixels = px(360.);
const COMMENT_LANE_ROOM: f32 = 0.25;

pub(crate) fn avatar(name: &str, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .size_6()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(theme.secondary)
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .child(name.chars().next().map(String::from).unwrap_or_default())
}

fn clear_filter(
    id: impl Into<SharedString>,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let id: SharedString = id.into();
    div()
        .flex_none()
        .child(feel::gloss_when(
            active,
            button(id.clone())
                .icon(app_icon("x"))
                .ghost()
                .small()
                .disabled(!active)
                .tooltip(say!("解除"))
                .on_click(on_click),
        ))
        .with_animation(
            SharedString::from(format!("{id}-{active}")),
            Animation::new(std::time::Duration::from_millis(180)).with_easing(ease_out_quint()),
            |el, delta| el.opacity(0.3 + 0.7 * delta),
        )
}

fn field_label(text: &'static str, cx: &App) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

pub(crate) fn workspace_color(color: Option<&str>) -> Option<Hsla> {
    let tint = malakt_core::palette::tint(color?)?;
    crate::theme::Color::parse(tint).map(crate::theme::hsla_of)
}

pub fn workspace_icon(
    icon: Option<&str>,
    color: Option<&str>,
    size: Pixels,
    cx: &App,
) -> AnyElement {
    let custom = icon
        .filter(|icon| malakt_core::icon::is_custom(icon))
        .and_then(|icon| crate::icons::custom_image(icon, cx));
    if let Some(image) = custom {
        return img(image)
            .size(size)
            .flex_none()
            .object_fit(ObjectFit::Contain)
            .into_any_element();
    }
    let icon = Icon::default()
        .path(crate::state::workspace_icon_path(icon))
        .size(size)
        .flex_none();
    match workspace_color(color) {
        Some(color) => icon.text_color(color).into_any_element(),
        None => icon.into_any_element(),
    }
}

const NAV_ICON_SIZE: Pixels = px(14.);
const MAX_CRUMBS: usize = 4;
const CRUMB_CHROME: f32 = 2.;

fn crumb_min(name: &str, cap: f32) -> f32 {
    let em: f32 = name
        .chars()
        .map(|c| if c.is_ascii() { 0.7 } else { 1. })
        .sum();
    (em * 0.875).min(cap)
}
const RAIL_ICON_SIZE: Pixels = px(18.);
const BOT_ICON_SIZE: Pixels = px(24.);
const RAIL_BUTTON: f32 = 36.;

pub(crate) fn app_icon(name: &str) -> Icon {
    Icon::default().path(crate::state::icon_path(name))
}

fn appear(ms: u64) -> Animation {
    Animation::new(std::time::Duration::from_millis(ms)).with_easing(ease_out_quint())
}

const DIALOG_OPEN: std::time::Duration = std::time::Duration::from_millis(200);
const DIALOG_CLOSE: std::time::Duration = std::time::Duration::from_millis(150);
const SUB_OPEN: std::time::Duration = std::time::Duration::from_millis(140);
const DIALOG_SHAKE: std::time::Duration = std::time::Duration::from_millis(300);

fn shake_offset(t: f32) -> Pixels {
    px(10.) * ((t * std::f32::consts::TAU * 3.).sin() * (1. - t))
}

const PANEL_MOTION_MS: u64 = 200;

fn panel_shift(panel: Div, t: f32) -> Div {
    let rest = if crate::theme::floating_now() {
        FLOAT_GAP
    } else {
        px(0.)
    };
    panel.right(rest + px(-48.) * (1. - t)).opacity(t)
}

pub(crate) fn section_title(text: &'static str) -> Div {
    div().font_weight(FontWeight::BOLD).child(text)
}

pub(crate) fn card(cx: &App) -> Div {
    let theme = cx.theme();
    col()
        .p_4()
        .gap_2()
        .rounded(feel::lg())
        .border_1()
        .border_color(theme.border)
        .bg(glass(theme.popover, cx))
        .elevate(Elevation::Low, cx)
}

impl MainView {
    fn when_property(&self, task: &Todo, which: When, cx: &mut Context<Self>) -> Div {
        let (value, name) = match which {
            When::Start => (task.start.as_deref(), "start"),
            When::Due => (task.due.as_deref(), "due"),
        };
        let shown = match value {
            Some(value) => div().text_sm().child(view::format_date(value, &self.today)),
            None => div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(say!("未設定")),
        };
        self.date_trigger(
            SharedString::from(format!("{name}-value")),
            crate::date_pick::DateTarget::Task {
                id: task.id.clone(),
                which,
                list: false,
            },
            shown,
            cx,
        )
    }

    fn task_alert_menu(
        &self,
        task_id: &str,
        due: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use malakt_core::alert;
        let due = due?;
        let timed = malakt_core::time_of(due).is_some();
        let standard = self.due_alert_standard(cx);
        let own = self.task_alerts(task_id, cx);
        let (choices, label) = alert_kind(timed);
        let (own, base) = if timed {
            (own.timed, standard.timed)
        } else {
            (own.date, standard.date)
        };
        let shown = match &own {
            Some(values) => alert::summary(values, label),
            None => say!("標準（{when}）", when = alert::summary(&base, label)),
        };
        let muted = cx.theme().muted_foreground;
        let view = cx.entity().downgrade();
        let task_id = task_id.to_owned();
        let chosen = own.clone().unwrap_or_else(|| base.clone());
        let standard_label = say!(
            "標準に合わせる（{when}）",
            when = alert::summary(&base, label)
        );
        let menu = button("task-alerts")
            .outline()
            .small()
            .child(
                row()
                    .min_w_0()
                    .gap_2()
                    .child(div().min_w_0().truncate().child(shown))
                    .child(app_icon("chevron-down").small().text_color(muted)),
            )
            .pop_menu(move |mut menu, _, _| {
                let reset_view = view.clone();
                let reset_task = task_id.clone();
                menu = menu
                    .item(
                        PopupMenuItem::new(standard_label.clone())
                            .checked(own.is_none())
                            .on_click(move |_, _, cx| {
                                let _ = reset_view.update(cx, |this, cx| {
                                    this.reset_task_alerts(&reset_task, timed, cx);
                                });
                            }),
                    )
                    .separator();
                for value in choices.iter().copied() {
                    let view = view.clone();
                    let task_id = task_id.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label(value))
                            .checked(chosen.contains(&value))
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.toggle_task_alert(&task_id, timed, value, cx);
                                });
                            }),
                    );
                }
                menu
            });
        Some(div().flex().child(menu).into_any_element())
    }

    fn due_label(&self, task: &Todo, cx: &App) -> Div {
        let theme = cx.theme();
        let (text, tone) = view::due_look(task, &view::now(), crate::theme::due_format(cx));
        div()
            .when_some(
                match tone {
                    DueTone::Normal => None,
                    DueTone::Muted => Some(theme.muted_foreground),
                    DueTone::Near => Some(theme.primary),
                    DueTone::Late => Some(theme.danger),
                },
                |d, color| d.text_color(color),
            )
            .child(text)
    }

    fn nav_link(
        &self,
        id: impl Into<ElementId>,
        icon: impl IntoElement,
        label: impl Into<SharedString>,
        active: bool,
        cx: &App,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        row()
            .id(id)
            .aria_selected(active)
            .flex_1()
            .min_w_0()
            .gap_2()
            .px_3()
            .py_2()
            .rounded(feel::md())
            .text_sm()
            .cursor_pointer()
            .when(active, |d| {
                feel::selected(d, theme.accent, cx).text_color(theme.accent_foreground)
            })
            .when(!active, |d| d.lit(theme.accent.opacity(0.6), cx))
            .active(|s| s.bg(theme.accent).opacity(0.8))
            .child(icon)
            .child(div().flex_1().truncate().child(label.into()))
    }

    fn sub_nav_link(
        &self,
        id: impl Into<ElementId>,
        label: &'static str,
        active: bool,
        cx: &App,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        row()
            .id(id)
            .aria_selected(active)
            .flex_1()
            .min_w_0()
            .px_3()
            .py_1()
            .rounded(feel::md())
            .text_sm()
            .cursor_pointer()
            .text_color(if active {
                theme.foreground
            } else {
                theme.muted_foreground
            })
            .when(active, |d| d.bg(theme.accent.opacity(0.5)))
            .when(!active, |d| d.lit(theme.accent.opacity(0.6), cx))
            .active(|s| s.bg(theme.accent).opacity(0.8))
            .child(div().flex_1().truncate().child(label))
    }

    fn nav_item(
        &self,
        id: impl Into<ElementId>,
        icon: impl IntoElement,
        label: impl Into<SharedString>,
        nav: Nav,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.nav_link(id, icon, label, self.nav_shown(&nav, cx), cx)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go(nav.clone(), cx)))
            .test_support()
            .into_any_element()
    }

    fn drop_zone(
        &self,
        el: Stateful<Div>,
        target: DropTarget,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let over = self.drop_over() == Some(&target);
        el.relative()
            .when(self.dragged_task().is_some(), |d| {
                d.rounded(feel::md())
                    .when(over, |d| d.bg(theme.primary.opacity(0.25)))
            })
            .child(
                self.drops
                    .mark(cx.entity().downgrade(), Some(target), false),
            )
    }

    fn task_drag_listener(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.task_drag.as_ref()?;
        let view = cx.entity().downgrade();
        Some(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let moved = view.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let _ = moved.update(cx, |this, cx| {
                            if event.pressed_button == Some(MouseButton::Left) {
                                this.drag_task_at(event.position, window, cx);
                            } else {
                                this.finish_task_drag(cx);
                            }
                        });
                    });
                    let released = view.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                            return;
                        }
                        let _ = released.update(cx, |this, cx| this.finish_task_drag(cx));
                    });
                },
            )
            .absolute()
            .size_0(),
        )
    }

    fn ws_drag_listener(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.ws_drag.as_ref()?;
        let view = cx.entity().downgrade();
        Some(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let moved = view.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let _ = moved.update(cx, |this, cx| {
                            if event.pressed_button == Some(MouseButton::Left) {
                                this.drag_ws_at(event.position, window, cx);
                            } else {
                                this.finish_ws_drag(cx);
                            }
                        });
                    });
                    let released = view.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                            return;
                        }
                        let _ = released.update(cx, |this, cx| this.finish_ws_drag(cx));
                    });
                },
            )
            .absolute()
            .size_0(),
        )
    }

    fn toggle_sidebar(&mut self, wide: bool, cx: &mut Context<Self>) {
        if wide {
            self.sidebar_hidden = !self.sidebar_hidden;
            self.sidebar_turns += 1;
        } else {
            self.sidebar_open = !self.sidebar_open;
        }
        cx.notify();
    }

    fn workspace_menu(
        &self,
        id: Id,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu) -> PopupMenu + Clone + 'static {
        let view = cx.entity().downgrade();
        let plugin_commands = crate::plugins::get(cx).commands(malakt_plugins::Place::Workspace);
        move |menu: PopupMenu| {
            let item =
                |label: &'static str,
                 icon: &'static str,
                 run: fn(&mut MainView, Id, &mut Window, &mut Context<MainView>)| {
                    let view = view.clone();
                    let id = id.clone();
                    PopupMenuItem::new(label)
                        .icon(app_icon(icon))
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| run(this, id.clone(), window, cx));
                        })
                };
            menu.item(item(
                say!("アイコンを変更"),
                "image",
                |this, id, window, cx| {
                    this.inputs.icon_search.update(cx, |state, cx| {
                        state.set_value("", window, cx);
                        state.focus(window, cx);
                    });
                    this.icon_category = None;
                    this.modal = Modal::WorkspaceIcon(id);
                    cx.notify();
                },
            ))
            .item(item(
                say!("名前を変更"),
                "pen",
                |this, id, window, cx| this.rename_workspace(id, window, cx),
            ))
            .item(item(
                say!("サブワークスペースを追加"),
                "plus",
                |this, id, window, cx| this.add_workspace(Some(id), window, cx),
            ))
            .item(item(say!("設定"), "settings", |this, id, window, cx| {
                this.open_workspace_settings(&id, window, cx)
            }))
            .item(item(
                say!("スキル"; "page"),
                "scroll-text",
                |this, id, window, cx| this.open_workspace_skills(&id, window, cx),
            ))
            .item(item(
                say!("ルーティン"; "page"),
                "calendar-clock",
                |this, id, window, cx| this.open_workspace_routines(&id, window, cx),
            ))
            .item(item(
                say!("定時タスク"; "page"),
                "alarm-clock",
                |this, id, window, cx| this.open_workspace_schedules(&id, window, cx),
            ))
            .separator()
            .item(item(
                say!("AI bot に添える"),
                "paperclip",
                |this, id, window, cx| this.attach_workspace_to_chat(&id, window, cx),
            ))
            .item(item(say!("コピー"), "copy", |this, id, _, cx| {
                this.copy_workspace_link(&id, cx)
            }))
            .map(|menu| {
                crate::plugins::menu_items(
                    menu,
                    &plugin_commands,
                    &view,
                    &crate::plugins::Target::Workspace(id.clone()),
                )
            })
            .separator()
            .item(item(say!("削除"), "trash", |this, id, _, cx| {
                this.modal = Modal::DeleteWorkspace(id);
                cx.notify();
            }))
        }
    }

    fn bot_menu(
        &self,
        id: Id,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu) -> PopupMenu + Clone + 'static {
        let view = cx.entity().downgrade();
        let single = self.bots.len() <= 1;
        let main = self.main_bot.as_ref() == Some(&id);
        move |menu: PopupMenu| {
            let item =
                |label: &'static str,
                 run: fn(&mut MainView, Id, &mut Window, &mut Context<MainView>)| {
                    let view = view.clone();
                    let id = id.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| run(this, id.clone(), window, cx));
                    })
                };
            let menu = menu
                .item(item(say!("ペインで開く"), |this, id, window, cx| {
                    this.open_bot_pane(&id, window, cx);
                }))
                .item(item(say!("名前を変更"), |this, id, window, cx| {
                    this.rename_bot(id, window, cx)
                }))
                .item(item(say!("設定"), |this, id, window, cx| {
                    this.edit_bot(&id, window, cx)
                }))
                .item(
                    item(say!("メイン"), |this, id, _, cx| {
                        this.set_main_bot(&id, cx)
                    })
                    .checked(main),
                );
            if single {
                return menu;
            }
            menu.separator().item(item(say!("削除"), |this, id, _, cx| {
                this.delete_bot(&id, cx)
            }))
        }
    }

    fn bot_rows(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let shown = self.shown_bot(cx);
        let working = self.working_bots(cx);
        let mut list = col()
            .ml_5()
            .pl_2()
            .border_l_1()
            .border_color(theme.sidebar_border)
            .gap_0p5();
        for (ix, bot) in self.bots.iter().enumerate() {
            let id = bot.id.clone();
            let active = shown.as_ref() == Some(&id);
            let busy = working.contains(&id);
            let group = SharedString::from(format!("bot-row-{ix}"));
            let menu = self.bot_menu(id.clone(), cx);
            let face = crate::bot_look::with_main(
                "bot-row-main",
                crate::bot_look::avatar(("bot-row-face", ix), bot, BOT_ICON_SIZE, busy, cx),
                BOT_ICON_SIZE,
                self.main_bot.as_ref() == Some(&id),
                cx,
            );
            let more = row_more(("bot-more", ix), active, &group, cx).pop_menu({
                let menu = menu.clone();
                move |m, _, _| menu(m)
            });
            let naming = self.bot_naming.as_ref() == Some(&id);
            let line = row()
                .id(("bot-row", ix))
                .group(group)
                .child(div().w_4().flex_none())
                .child(if naming {
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .px_3()
                        .py(px(5.2))
                        .rounded(feel::md())
                        .text_sm()
                        .bg(theme.accent)
                        .text_color(theme.accent_foreground)
                        .on_mouse_down_out(
                            cx.listener(|this, _, window, cx| this.save_bot_name(window, cx)),
                        )
                        .child(face)
                        .child(
                            div().flex_1().min_w_0().mx(px(-8.)).child(
                                Input::new(&self.inputs.bot_name)
                                    .id("bot-name-input")
                                    .aria_label(say!("bot の名前"))
                                    .text_sm()
                                    .bg(theme.background)
                                    .border_color(theme.ring)
                                    .px_2(),
                            ),
                        )
                        .into_any_element()
                } else {
                    with_more(
                        self.nav_link(("bot", ix), face, bot.name.clone(), active, cx)
                            .pr(px(MORE_ROOM))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.open_bot_chat(&id, window, cx)
                            })),
                        more,
                    )
                    .into_any_element()
                })
                .right_menu(move |m, _, _| menu(m));
            list = list.child(line);
        }
        list
    }

    fn render_sidebar(&self, wide: bool, rem: Pixels, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let mut tree = col()
            .ml_5()
            .pl_2()
            .border_l_1()
            .border_color(theme.sidebar_border)
            .gap_0p5();
        self.ws_rows.begin();
        let ws_over = self
            .ws_drag
            .as_ref()
            .filter(|d| d.moved)
            .and_then(|d| d.over.clone());
        let ws_dragged = self
            .ws_drag
            .as_ref()
            .filter(|d| d.moved)
            .map(|d| d.id.clone());
        for (ix, node) in self.tree.iter().enumerate() {
            let ws = &self.workspaces[node.index];
            let id = ws.id.clone();
            let collapsed = self.collapsed.contains(&ws.id);
            let line = match &ws_over {
                Some(WsSpot::Row(over, zone)) if *over == ws.id => match zone {
                    WsZone::Before => Some((true, node.depth)),
                    WsZone::After => Some((
                        false,
                        node.depth
                            + usize::from(crate::ws_drag::expanded(
                                &self.workspaces,
                                &self.collapsed,
                                &ws.id,
                            )),
                    )),
                    WsZone::Into => None,
                },
                _ => None,
            };
            let nest = ws_over == Some(WsSpot::Row(ws.id.clone(), WsZone::Into));
            let lifted = ws_dragged.as_ref() == Some(&ws.id);
            let caret = if !node.has_children {
                div().w_4().flex_none().into_any_element()
            } else {
                let id = id.clone();
                div()
                    .id(("caret", ix))
                    .w(px(22.))
                    .ml(px(-8.))
                    .self_stretch()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(feel::md())
                    .cursor_pointer()
                    .text_color(theme.muted_foreground)
                    .lit(theme.muted, cx)
                    .sunk(theme.primary.opacity(0.4), cx)
                    .child(
                        app_icon(if collapsed {
                            "chevron-right"
                        } else {
                            "chevron-down"
                        })
                        .xsmall(),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.toggle_collapsed(&id, cx);
                    }))
                    .test_support()
                    .into_any_element()
            };
            let group = SharedString::from(format!("ws-row-{ix}"));
            let active = self.nav == Nav::Workspace(id.clone());
            let naming = self
                .workspace_naming
                .as_ref()
                .is_some_and(|naming| naming.id == id);
            let menu = self.workspace_menu(id.clone(), cx);
            let more = row_more(("ws-more", ix), active, &group, cx).pop_menu({
                let menu = menu.clone();
                move |m, _, _| menu(m)
            });
            let landed = self
                .ws_landed
                .as_ref()
                .filter(|(landed, _)| self.motion && *landed == ws.id)
                .map(|(_, turn)| *turn);
            let drag_id = id.clone();
            let row_el = self
                .drop_zone(
                    row().id(("ws-row", ix)).group(group),
                    DropTarget::Workspace(Some(ws.id.clone())),
                    cx,
                )
                .pl(px(12.) * node.depth as f32)
                .child(self.ws_rows.mark(ws.id.clone()))
                .when(lifted, |d| d.opacity(0.4))
                .when(nest, |d| {
                    d.rounded(feel::md()).bg(theme.primary.opacity(0.25)).child(
                        div()
                            .id(("ws-nest", ix))
                            .absolute()
                            .inset_0()
                            .rounded(feel::md())
                            .border_1()
                            .border_color(theme.primary)
                            .test_support(),
                    )
                })
                .when_some(line, |d, (above, depth)| {
                    let bar = div()
                        .id(("ws-line", ix))
                        .absolute()
                        .left(px(12.) * depth as f32)
                        .right_0()
                        .h(px(2.))
                        .rounded_full()
                        .bg(theme.primary)
                        .when(above, |d| d.top(px(-2.)))
                        .when(!above, |d| d.bottom(px(-2.)))
                        .test_support();
                    d.child(if self.motion {
                        bar.with_animation(
                            ("ws-line-in", ix * 2 + usize::from(above)),
                            appear(140),
                            |d, t| d.opacity(t),
                        )
                        .into_any_element()
                    } else {
                        bar.into_any_element()
                    })
                })
                .child(caret)
                .child(if naming {
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .px_3()
                        .py(px(3.2))
                        .rounded(feel::md())
                        .text_sm()
                        .bg(theme.accent)
                        .text_color(theme.accent_foreground)
                        .on_mouse_down_out(
                            cx.listener(|this, _, window, cx| this.save_workspace_name(window, cx)),
                        )
                        .child(workspace_icon(
                            ws.icon.as_deref(),
                            ws.color.as_deref(),
                            NAV_ICON_SIZE,
                            cx,
                        ))
                        .child(
                            div().flex_1().min_w_0().mx(px(-8.)).child(
                                Input::new(&self.inputs.workspace_name)
                                    .id("workspace-name-input")
                                    .aria_label(say!("ワークスペース名"))
                                    .text_sm()
                                    .bg(theme.background)
                                    .border_color(theme.ring)
                                    .px_2(),
                            ),
                        )
                        .into_any_element()
                } else {
                    let nav = Nav::Workspace(id);
                    let synced = self.synced_workspaces.get(&ws.id).cloned();
                    let link = self
                        .nav_link(
                            ("ws", ix),
                            workspace_icon(
                                ws.icon.as_deref(),
                                ws.color.as_deref(),
                                NAV_ICON_SIZE,
                                cx,
                            ),
                            ws.name.clone(),
                            self.nav_shown(&nav, cx),
                            cx,
                        )
                        .pr(px(MORE_ROOM))
                        .when_some(synced, |d, label| {
                            d.child(
                                div()
                                    .id(("ws-synced", ix))
                                    .flex_none()
                                    .child(
                                        app_icon("refresh-cw")
                                            .size_3p5()
                                            .text_color(theme.muted_foreground),
                                    )
                                    .tooltip(move |window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(say!(
                                            "同期: {label}",
                                            label
                                        ))
                                        .build(window, cx)
                                    })
                                    .test_support(),
                            )
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                this.start_ws_drag(&drag_id, event.position, cx)
                            }),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            if this.dragging_ws() {
                                return;
                            }
                            this.focus.focus(window, cx);
                            this.go(nav.clone(), cx)
                        }));
                    with_more(link, more).into_any_element()
                })
                .right_menu(move |m, _, _| menu(m));
            tree = tree.child(match landed {
                Some(turn) => row_el
                    .with_animation(
                        ("ws-landed", turn),
                        Animation::new(std::time::Duration::from_millis(700))
                            .with_easing(ease_out_quint()),
                        {
                            let glow = theme.primary;
                            move |d, t| d.rounded(feel::md()).bg(glow.opacity(0.3 * (1. - t)))
                        },
                    )
                    .into_any_element(),
                None => row_el.into_any_element(),
            });
        }
        let end_line = ws_over == Some(WsSpot::End);
        let ws_end = div()
            .id("ws-end")
            .relative()
            .flex_1()
            .min_h(px(40.))
            .ml_5()
            .pl_2()
            .child(self.ws_rows.mark_end())
            .when(end_line, |d| {
                d.child(
                    div()
                        .id("ws-line-end")
                        .absolute()
                        .top(px(2.))
                        .left_2()
                        .right_0()
                        .h(px(2.))
                        .rounded_full()
                        .bg(theme.primary)
                        .test_support(),
                )
            });

        let unread = self.unread_notices;
        let view = cx.entity().downgrade();
        let floating = crate::theme::floating(cx);
        let half = FLOAT_GAP / 2.;
        let edges = [half, half, FLOAT_GAP, FLOAT_GAP];
        let nav = col()
            .id("sidebar-nav")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p(rem * 0.75)
            .gap_1()
            .child(row().child(self.nav_item(
                "nav-home",
                app_icon("house").size(NAV_ICON_SIZE).flex_none(),
                say!("ホーム"),
                Nav::Home,
                cx,
            )))
            .child(
                row().child(
                    self.nav_link(
                        "nav-notices",
                        app_icon("bell").size(NAV_ICON_SIZE).flex_none(),
                        say!("通知"),
                        self.modal == Modal::Notices,
                        cx,
                    )
                    .children(count_bubble(
                        "nav-notices-count",
                        unread,
                        Bubble::Nav,
                        None,
                        cx,
                    ))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.open_notices(cx);
                    }))
                    .test_support(),
                ),
            )
            .child(
                row().child(
                    self.nav_link(
                        "nav-artifacts",
                        app_icon(crate::artifact_chip::ICON)
                            .size(NAV_ICON_SIZE)
                            .flex_none(),
                        say!("アーティファクト"; "page"),
                        matches!(self.modal, Modal::Artifacts | Modal::ArtifactEdit),
                        cx,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_artifacts(window, cx)
                    }))
                    .test_support(),
                ),
            )
            .child(row().child(self.nav_item(
                "nav-all",
                app_icon("list-todo").size(NAV_ICON_SIZE).flex_none(),
                say!("すべてのタスク"),
                Nav::All,
                cx,
            )))
            .child(
                self.drop_zone(row().id("drop-unfiled"), DropTarget::Workspace(None), cx)
                    .child(self.nav_item(
                        "nav-unfiled",
                        app_icon("inbox").size(NAV_ICON_SIZE).flex_none(),
                        say!("未所属"),
                        Nav::Unfiled,
                        cx,
                    )),
            )
            .child(
                row()
                    .mt_3()
                    .px_3()
                    .gap_2()
                    .text_color(theme.muted_foreground)
                    .child(app_icon("layers").xsmall().flex_none())
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .child(say!("ワークスペース"; "page")),
                    )
                    .child(feel::gloss(
                        button("add-workspace")
                            .icon(app_icon("plus"))
                            .ghost()
                            .small()
                            .tooltip(say!("ワークスペースを追加"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_workspace(None, window, cx)
                            })),
                    )),
            )
            .when(!self.workspaces.is_empty(), |d| d.child(tree))
            .child(
                row()
                    .mt_3()
                    .px_3()
                    .gap_2()
                    .text_color(theme.muted_foreground)
                    .child(
                        row()
                            .id("bots-fold")
                            .min_h(px(20.))
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .cursor_pointer()
                            .child(
                                app_icon(if self.bots_folded {
                                    "chevron-right"
                                } else {
                                    "bot"
                                })
                                .xsmall()
                                .flex_none(),
                            )
                            .child(div().flex_1().text_xs().child("bots"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.bots_folded = !this.bots_folded;
                                cx.notify();
                            }))
                            .test_support(),
                    )
                    .child(feel::gloss(
                        button("add-bot")
                            .icon(app_icon("plus"))
                            .ghost()
                            .small()
                            .tooltip(say!("bot を追加"))
                            .on_click(cx.listener(|this, _, window, cx| this.add_bot(window, cx))),
                    )),
            )
            .when(!self.bots_folded, |d| d.child(self.bot_rows(cx)))
            .child(ws_end);
        let version = sidebar_version(rem, cx);
        let inner = col()
            .id("sidebar")
            .size_full()
            .relative()
            .text_color(theme.sidebar_foreground)
            .border_r_1()
            .border_color(theme.transparent)
            .map(|d| {
                if floating {
                    d.child(floating_card(glass(theme.sidebar, cx), edges, cx))
                        .child(card_inside(edges).child(nav).child(version))
                } else {
                    d.bg(glass(theme.sidebar, cx))
                        .border_color(theme.sidebar_border)
                        .child(nav)
                        .child(version)
                }
            })
            .test_support()
            .right_menu(move |menu, _, _| {
                let view = view.clone();
                menu.item(PopupMenuItem::new(say!("ワークスペースを追加")).on_click(
                    move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| this.add_workspace(None, window, cx));
                    },
                ))
            });
        let outer = div()
            .relative()
            .w(px(self.sidebar_width))
            .flex_none()
            .h_full()
            .child(inner);
        if !wide {
            return outer;
        }
        let resizing = self.sidebar_resizing;
        outer.child(
            div()
                .id("sidebar-resize")
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(-3.))
                .w(px(6.))
                .cursor_col_resize()
                .when(resizing, |d| d.bg(theme.ring))
                .lit(theme.ring, cx)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if event.click_count >= 2 {
                            this.reset_sidebar_width(cx);
                        } else {
                            this.sidebar_resizing = true;
                            cx.notify();
                        }
                    }),
                )
                .test_support(),
        )
    }

    fn render_rail(&self, rem: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let floating = crate::theme::floating(cx);
        let half = FLOAT_GAP / 2.;
        let inset = if floating {
            (RAIL_WIDTH - RAIL_BUTTON - 4.) / 2. + 4.
        } else {
            (RAIL_WIDTH - RAIL_BUTTON) / 2.
        };
        let edges = [half, half, FLOAT_GAP, FLOAT_GAP];
        let pad = rem * 0.75;
        let shown = self.shown_nav(cx);
        let mut nav = col()
            .id("rail-nav")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .pt(padding_in_card(pad, edges[0], floating))
            .pb(padding_in_card(pad, edges[2], floating))
            .pl(padding_in_card(px(inset), edges[3], floating))
            .gap_1()
            .child(self.rail_item(
                "rail-home",
                app_icon("house").size(RAIL_ICON_SIZE).into_any_element(),
                say!("ホーム"),
                Nav::Home,
                cx,
            ))
            .child({
                let unread = self.unread_notices;
                self.rail_link(
                    "rail-notices",
                    app_icon("bell").size(RAIL_ICON_SIZE).into_any_element(),
                    say!("通知"),
                    self.modal == Modal::Notices,
                    cx,
                )
                .children(count_bubble(
                    "rail-notices-count",
                    unread,
                    Bubble::Bell,
                    Some((px(1.), px(-2.))),
                    cx,
                ))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.open_notices(cx);
                }))
                .test_support()
            })
            .child(
                self.rail_link(
                    "rail-artifacts",
                    app_icon(crate::artifact_chip::ICON)
                        .size(RAIL_ICON_SIZE)
                        .into_any_element(),
                    say!("アーティファクト"; "page"),
                    matches!(self.modal, Modal::Artifacts | Modal::ArtifactEdit),
                    cx,
                )
                .on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.open_artifacts(window, cx)),
                )
                .test_support(),
            )
            .child(
                self.rail_item(
                    "rail-all",
                    app_icon("list-todo")
                        .size(RAIL_ICON_SIZE)
                        .into_any_element(),
                    say!("すべてのタスク"),
                    Nav::All,
                    cx,
                ),
            )
            .child(
                self.drop_zone(
                    div().id("rail-drop-unfiled"),
                    DropTarget::Workspace(None),
                    cx,
                )
                .child(self.rail_item(
                    "rail-unfiled",
                    app_icon("inbox").size(RAIL_ICON_SIZE).into_any_element(),
                    say!("未所属"),
                    Nav::Unfiled,
                    cx,
                )),
            )
            .child(
                div()
                    .my_1()
                    .w(px(RAIL_BUTTON))
                    .h(gpui_kit::px(1.))
                    .bg(theme.sidebar_border),
            )
            .child(
                div()
                    .w(px(RAIL_BUTTON))
                    .flex()
                    .justify_center()
                    .child(feel::gloss(
                        button("rail-add-workspace")
                            .icon(app_icon("plus"))
                            .ghost()
                            .small()
                            .tooltip(say!("ワークスペースを追加"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_workspace(None, window, cx)
                            })),
                    )),
            );
        for (ix, node) in self.tree.iter().enumerate() {
            let ws = &self.workspaces[node.index];
            let nav_to = Nav::Workspace(ws.id.clone());
            let active = shown == nav_to;
            let size = if node.depth == 0 {
                RAIL_ICON_SIZE
            } else {
                NAV_ICON_SIZE
            };
            let menu = self.workspace_menu(ws.id.clone(), cx);
            nav = nav.child(
                self.drop_zone(
                    div().id(("rail-drop-ws", ix)),
                    DropTarget::Workspace(Some(ws.id.clone())),
                    cx,
                )
                .child(
                    self.rail_link(
                        ("rail-ws", ix),
                        workspace_icon(ws.icon.as_deref(), ws.color.as_deref(), size, cx),
                        ws.name.clone(),
                        active,
                        cx,
                    )
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.go(nav_to.clone(), cx)),
                    )
                    .test_support(),
                )
                .right_menu(move |m, _, _| menu(m)),
            );
        }
        nav = nav
            .child(
                div()
                    .my_1()
                    .w(px(RAIL_BUTTON))
                    .h(gpui_kit::px(1.))
                    .bg(theme.sidebar_border),
            )
            .child(
                div()
                    .w(px(RAIL_BUTTON))
                    .flex()
                    .justify_center()
                    .child(feel::gloss(
                        button("rail-add-bot")
                            .icon(app_icon("plus"))
                            .ghost()
                            .small()
                            .tooltip(say!("bot を追加"))
                            .on_click(cx.listener(|this, _, window, cx| this.add_bot(window, cx))),
                    )),
            );
        let shown_bot = self.shown_bot(cx);
        let working = self.working_bots(cx);
        for (ix, bot) in self.bots.iter().enumerate() {
            let id = bot.id.clone();
            let active = shown_bot.as_ref() == Some(&id);
            let busy = working.contains(&id);
            let menu = self.bot_menu(id.clone(), cx);
            nav = nav.child(
                div()
                    .id(("rail-bot-row", ix))
                    .child(
                        self.rail_link(
                            ("rail-bot", ix),
                            crate::bot_look::with_main(
                                "rail-bot-main",
                                crate::bot_look::avatar(
                                    ("rail-bot-face", ix),
                                    bot,
                                    BOT_ICON_SIZE,
                                    busy,
                                    cx,
                                ),
                                BOT_ICON_SIZE,
                                self.main_bot.as_ref() == Some(&id),
                                cx,
                            ),
                            bot.name.clone(),
                            active,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.open_bot_chat(&id, window, cx)
                        }))
                        .test_support(),
                    )
                    .right_menu(move |m, _, _| menu(m)),
            );
        }
        let view = cx.entity().downgrade();
        col()
            .id("rail")
            .size_full()
            .relative()
            .text_color(theme.sidebar_foreground)
            .border_r_1()
            .border_color(theme.transparent)
            .map(|d| {
                if floating {
                    d.child(floating_card(glass(theme.sidebar, cx), edges, cx))
                        .child(card_inside(edges).child(nav))
                } else {
                    d.bg(glass(theme.sidebar, cx))
                        .border_color(theme.sidebar_border)
                        .child(nav)
                }
            })
            .test_support()
            .right_menu(move |menu, _, _| {
                let view = view.clone();
                menu.item(PopupMenuItem::new(say!("ワークスペースを追加")).on_click(
                    move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| this.add_workspace(None, window, cx));
                    },
                ))
            })
            .into_any_element()
    }

    fn rail_link(
        &self,
        id: impl Into<ElementId>,
        icon: AnyElement,
        label: impl Into<SharedString>,
        active: bool,
        cx: &App,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let label: SharedString = label.into();
        div()
            .id(id)
            .aria_selected(active)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(RAIL_BUTTON))
            .rounded(feel::md())
            .cursor_pointer()
            .when(active, |d| {
                feel::selected(d, theme.accent, cx).text_color(theme.accent_foreground)
            })
            .when(!active, |d| d.lit(theme.accent.opacity(0.6), cx))
            .active(|s| s.bg(theme.accent).opacity(0.8))
            .aria_label(label.clone())
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx)
            })
            .child(icon)
    }

    fn rail_item(
        &self,
        id: impl Into<ElementId>,
        icon: AnyElement,
        label: &'static str,
        nav: Nav,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.rail_link(id, icon, label, self.nav_shown(&nav, cx), cx)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go(nav.clone(), cx)))
            .test_support()
            .into_any_element()
    }

    fn render_side(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let rail = self.sidebar_hidden;
        let (from, to) = if rail {
            (self.sidebar_width, RAIL_WIDTH)
        } else {
            (RAIL_WIDTH, self.sidebar_width)
        };
        let side = div().flex_none().h_full().w(px(to)).child(self.parts.place(
            PART_SIDE,
            draw_side,
            crate::part::full(),
            cx,
        ));
        if !self.motion || self.sidebar_turns == 0 {
            return side.into_any_element();
        }
        side.with_animation(
            ("sidebar-turn", self.sidebar_turns),
            appear(220),
            move |d, t| {
                let d = d.w(px(from + (to - from) * t));
                if t < 1. {
                    d.overflow_hidden()
                } else {
                    d
                }
            },
        )
        .into_any_element()
    }

    pub(crate) fn header_title(&self, cx: &App) -> (SharedString, Option<AnyElement>) {
        if self.artifacts_shown() {
            return (say!("アーティファクト"; "page").into(), None);
        }
        let bot = self.bot_pane.as_ref().and_then(|pane| {
            let id = pane.read(cx).pane_bot(cx)?;
            self.db.read(cx).store.ai_bot(&id).ok()
        });
        if let Some(bot) = bot {
            let face = crate::bot_look::with_main(
                "header-bot-main",
                crate::bot_look::face("header-bot-face", &bot, TILE_ICON_SIZE, false, cx),
                TILE_ICON_SIZE,
                self.main_bot.as_ref() == Some(&bot.id),
                cx,
            );
            return (bot.name.into(), Some(face));
        }
        if self
            .bot_pane
            .as_ref()
            .is_some_and(|pane| pane.read(cx).is_term())
        {
            return (say!("ターミナル").into(), None);
        }
        if self.chats_pane.is_some() {
            return (say!("会話の一覧").into(), None);
        }
        if self.task_pane {
            if let Some(detail) = &self.detail {
                return (detail.task.title.clone().into(), None);
            }
        }
        match &self.nav {
            Nav::Home => (say!("ホーム").into(), None),
            Nav::All => (say!("すべてのタスク").into(), None),
            Nav::Unfiled => (say!("未所属のタスク").into(), None),
            Nav::Workspace(id) => {
                let ws = self.workspaces.iter().find(|w| &w.id == id);
                (
                    self.list_title(),
                    ws.map(|w| {
                        workspace_icon(w.icon.as_deref(), w.color.as_deref(), TILE_ICON_SIZE, cx)
                    }),
                )
            }
        }
    }

    fn choose_theme(
        &mut self,
        choice: crate::theme::Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = crate::theme::set(choice, window, cx) {
            self.error = Some(say!("配色の選択を保存できませんでした。{error}", error).into());
        }
        if let Some(error) = crate::theme::take_failure(cx) {
            self.error = Some(error.into());
        }
        cx.notify();
    }

    fn theme_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let current = crate::theme::choice(cx);
        let icon = THEME_CHOICES
            .into_iter()
            .find_map(|(choice, icon)| (choice == current).then_some(icon))
            .unwrap_or("monitor");
        button("theme-menu")
            .icon(app_icon(icon))
            .ghost()
            .small()
            .tooltip(say!("配色"))
            .pop_menu_at(gpui_kit::Anchor::TopRight, move |menu, _, _| {
                THEME_CHOICES
                    .into_iter()
                    .fold(menu, |menu, (choice, icon)| {
                        let view = view.clone();
                        menu.item(
                            PopupMenuItem::new(choice.label())
                                .icon(app_icon(icon))
                                .checked(choice == current)
                                .on_click(move |_, window, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.choose_theme(choice, window, cx)
                                    });
                                }),
                        )
                    })
            })
    }

    fn theme_toggle(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let current = crate::theme::choice(cx);
        let mut toggle = row().flex_none().gap_0p5();
        for (ix, (choice, icon)) in THEME_CHOICES.into_iter().enumerate() {
            let active = choice == current;
            toggle = toggle.child(
                div()
                    .rounded(feel::md())
                    .when(active, |d| d.bg(theme.secondary_hover))
                    .child(feel::gloss(
                        button(("theme", ix))
                            .icon(app_icon(icon))
                            .ghost()
                            .small()
                            .tooltip(choice.label())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose_theme(choice, window, cx)
                            })),
                    )),
            );
        }
        toggle
    }

    fn render_header(
        &self,
        unlocked: bool,
        wide: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let panes = match &self.hosted {
            Some(pane) => pane.read(cx).panes().map(|p| p.downgrade()),
            None => Some(view.clone()),
        };
        self.render_header_bar(unlocked, wide, window, cx)
            .debug_selector(|| "window-header".into())
            .right_menu(move |menu, window, cx| {
                window_menu(menu, Some(view.clone()), panes.clone(), window, cx)
            })
    }

    fn render_header_bar(
        &self,
        unlocked: bool,
        wide: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme().clone();
        let floating = crate::theme::floating(cx);
        let half = FLOAT_GAP / 2.;
        let bar = row()
            .flex_none()
            .h(HEADER_HEIGHT)
            .relative()
            .border_b_1()
            .border_color(theme.transparent)
            .when(!floating, |d| {
                d.border_color(theme.border)
                    .bg(glass(theme.background, cx))
                    .grip(cx)
            })
            .when(floating, |d| {
                d.pt(FLOAT_GAP).pb(half).px(FLOAT_GAP).child(
                    floating_card(
                        glass(theme.popover, cx),
                        [FLOAT_GAP, FLOAT_GAP, half, FLOAT_GAP],
                        cx,
                    )
                    .grip(cx),
                )
            })
            .when(cfg!(target_os = "windows"), |d| {
                d.window_control_area(WindowControlArea::Drag)
            })
            .when(!cfg!(target_os = "windows"), |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        if window.default_prevented() {
                            return;
                        }
                        if event.click_count == 2 {
                            if cfg!(target_os = "macos") {
                                window.titlebar_double_click();
                            } else {
                                window.zoom_window();
                            }
                            return;
                        }
                        this.header_pressed = true;
                        cx.notify();
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| this.header_pressed = false),
                )
                .on_mouse_move(cx.listener(
                    |this, event: &MouseMoveEvent, window, _| {
                        if !this.header_pressed {
                            return;
                        }
                        this.header_pressed = false;
                        if event.pressed_button == Some(MouseButton::Left) {
                            window.start_window_move();
                        }
                    },
                ))
            });
        if !unlocked {
            return bar
                .child(
                    div()
                        .flex_1()
                        .px_4()
                        .when(cfg!(target_os = "macos"), |d| d.pl(px(84.)))
                        .flex()
                        .children(crate::app_look::header_mark(cx)),
                )
                .child(
                    row()
                        .occlude()
                        .when(floating, |d| d.pr_2())
                        .children(crate::on_top::pin(
                            gpui_kit::component::Size::Small,
                            window,
                            cx,
                        ))
                        .children(window_controls(HEADER_HEIGHT, floating, window, cx)),
                );
        }
        let (title, icon) = match (&self.hosted, self.focused_child()) {
            (Some(pane), _) => (pane.read(cx).window_label(cx).unwrap_or_default(), None),
            (None, Some(child)) => child.read(cx).header_title(cx),
            (None, None) => self.header_title(cx),
        };
        let is_main = crate::session::main_window(cx) == Some(window.window_handle());
        let unread = self.unread_notices;
        let controls = window_controls(HEADER_HEIGHT, floating, window, cx);
        bar.child(
            row()
                .flex_1()
                .min_w_0()
                .gap_2()
                .pl_2()
                .when(cfg!(target_os = "macos"), |d| d.pl(px(84.)))
                .child(div().occlude().child(self.sidebar_button(
                    wide && crate::session::keeps_sidebar(window.window_handle(), cx),
                    cx,
                )))
                .when_some(
                    wide.then(|| crate::app_look::header_mark(cx)).flatten(),
                    |d, mark| {
                        d.child(mark)
                            .child(div().flex_none().w(gpui_kit::px(1.)).h_4().bg(theme.border))
                    },
                )
                .when(is_main, |d| {
                    d.child(
                        div()
                            .id("main-window-star")
                            .flex_none()
                            .child(crate::bot_look::main_star())
                            .tooltip(|window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(say!(
                                    "メインのウィンドウ"
                                ))
                                .build(window, cx)
                            })
                            .test_support(),
                    )
                })
                .when_some(icon, |d, icon| d.child(div().flex_none().child(icon)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::BOLD)
                        .truncate()
                        .child(title),
                ),
        )
        .child(
            row()
                .flex_none()
                .gap_1()
                .when(floating || controls.is_none(), |d| d.pr_2())
                .occlude()
                .child(if window.viewport_size().width < NARROW {
                    self.theme_menu(cx)
                } else {
                    self.theme_toggle(cx).into_any_element()
                })
                .child(feel::gloss(
                    button("open-tutorial")
                        .icon(app_icon("circle-question-mark"))
                        .tooltip(say!("チュートリアル"))
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.start_tutorial(cx))),
                ))
                .child(feel::gloss(
                    button("pane-split")
                        .icon(app_icon("columns-2"))
                        .tooltip(say!("右に分割（Ctrl+B → v）"))
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.split_right(window, cx))),
                ))
                .child(feel::gloss(
                    button("header-lock")
                        .icon(app_icon("lock"))
                        .ghost()
                        .small()
                        .tooltip(say!("ロック"))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(LockNow), cx)),
                ))
                .child(
                    div()
                        .relative()
                        .child(feel::gloss(
                            button("open-notices")
                                .icon(app_icon("bell"))
                                .ghost()
                                .small()
                                .tooltip(say!("通知"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_notices(cx);
                                })),
                        ))
                        .children(count_bubble(
                            "open-notices-count",
                            unread,
                            Bubble::Bell,
                            Some((px(-4.), px(-4.))),
                            cx,
                        )),
                )
                .child(self.profile_button(cx))
                .child(feel::gloss(
                    button("open-settings")
                        .icon(app_icon("settings"))
                        .ghost()
                        .small()
                        .tooltip(say!("設定"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_appearance(window, cx)),
                        ),
                ))
                .children(crate::on_top::pin(
                    gpui_kit::component::Size::Small,
                    window,
                    cx,
                ))
                .children(controls),
        )
    }

    fn render_home(&self, roomy: bool, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let due = self.due.clone();
        let count = due.len();
        let roots: Vec<_> = self
            .workspaces
            .iter()
            .filter(|w| w.parent_id.is_none())
            .cloned()
            .collect();
        let heading =
            |text: &'static str| div().text_lg().font_weight(FontWeight::BOLD).child(text);
        col()
            .id("home")
            .size_full()
            .overflow_y_scrollbar()
            .p_6()
            .gap_3()
            .child(heading(say!("ワークスペース"; "page")))
            .child(row().flex_wrap().items_stretch().gap_3().children(
                roots.into_iter().enumerate().map(|(ix, ws)| {
                    let id = ws.id.clone();
                    let open = self.open_counts.get(&ws.id).copied().unwrap_or(0);
                    row()
                        .id(("home-ws", ix))
                        .elevate(Elevation::Low, cx)
                        .flex_1()
                        .min_w(px(180.))
                        .max_w(px(320.))
                        .p_2()
                        .pr_3()
                        .gap_2p5()
                        .items_center()
                        .border_1()
                        .border_color(theme.border)
                        .rounded(feel::lg())
                        .bg(glass(theme.popover, cx))
                        .cursor_pointer()
                        .hover(|s| s.border_color(theme.primary))
                        .sunk(theme.accent, cx)
                        .child(
                            div()
                                .size(px(44.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(feel::md())
                                .bg(theme.muted)
                                .child(workspace_icon(
                                    ws.icon.as_deref(),
                                    ws.color.as_deref(),
                                    CARD_ICON_SIZE,
                                    cx,
                                )),
                        )
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .font_weight(FontWeight::BOLD)
                                        .truncate()
                                        .child(ws.name.clone()),
                                )
                                .when_some(ws.date.clone(), |d, date| {
                                    d.child(
                                        div()
                                            .text_sm()
                                            .text_color(theme.muted_foreground)
                                            .child(view::format_date(&date, &self.today)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id(("home-ws-count", ix))
                                .flex_none()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(open.to_string())
                                .test_support(),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.go(Nav::Workspace(id.clone()), cx)
                        }))
                        .test_support()
                }),
            ))
            .child(
                row()
                    .mt_6()
                    .flex_wrap()
                    .gap_x_3()
                    .gap_y_2()
                    .child(heading(say!("期限が近いタスク")))
                    .child(div().flex_1())
                    .child(
                        Checkbox::new("due-mine")
                            .py(px(4.))
                            .my(px(-4.))
                            .label(say!("自分の担当だけ"))
                            .checked(self.due_mine)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.due_mine = *checked;
                                this.reload(cx);
                            })),
                    ),
            )
            .child(if count == 0 {
                div()
                    .p_4()
                    .rounded(feel::lg())
                    .border_1()
                    .border_dashed()
                    .border_color(theme.border)
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(if self.due_mine {
                        say!("自分が担当の、期限が近いタスクはありません。")
                    } else {
                        say!("期限が近いタスクはありません。")
                    })
            } else {
                col()
                    .h(due_height(narrow, crate::theme::rows(cx)) * count.min(10) as f32 + px(2.))
                    .flex_none()
                    .border_1()
                    .border_color(theme.border)
                    .rounded(feel::lg())
                    .bg(glass(theme.popover, cx))
                    .overflow_hidden()
                    .relative()
                    .child(crate::scroll::area(
                        "due-list",
                        &self.due_scroll,
                        uniform_list(
                            "due-list",
                            count,
                            cx.processor(move |this, range: Range<usize>, _, cx| {
                                range
                                    .map(|ix| this.render_due_row(ix, &due[ix], roomy, narrow, cx))
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.due_scroll)
                        .size_full(),
                    ))
                    .vertical_scrollbar(&self.due_scroll)
            })
    }

    fn read_only_mark(
        &self,
        id: impl Into<ElementId>,
        task_id: &str,
        size: Pixels,
        cx: &App,
    ) -> Option<impl IntoElement> {
        self.read_only_tasks.contains(task_id).then(|| {
            div()
                .id(id)
                .flex_none()
                .text_color(cx.theme().muted_foreground)
                .child(app_icon("lock").size(size))
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(say!("読み取りのみ"))
                        .build(window, cx)
                })
                .test_support()
        })
    }

    fn render_due_row(
        &self,
        ix: usize,
        task: &Todo,
        roomy: bool,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let id = task.id.clone();
        let due = {
            let (view, format) = (cx.entity().downgrade(), crate::theme::due_format(cx));
            div()
                .id(("home-due", ix))
                .when(narrow, |d| d.max_w_full())
                .when(!narrow, |d| d.flex_none())
                .child(
                    self.due_label(task, cx)
                        .when(!narrow, |d| d.w(px(170.)))
                        .truncate()
                        .text_sm(),
                )
                .test_support()
                .right_menu(move |menu, _, _| crate::state::due_format_items(menu, &view, format))
        };
        let title = row()
            .min_w_0()
            .gap_1p5()
            .child(
                div()
                    .id(("due-title", ix))
                    .min_w_0()
                    .truncate()
                    .child(task.title.clone())
                    .test_support(),
            )
            .children(self.read_only_mark(("due-read-only", ix), &id, px(12.), cx));
        let (title, due) = if narrow {
            let both = col()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(title.w_full())
                .child(row().min_w_0().child(due));
            (both, None)
        } else {
            (title.flex_1(), Some(due))
        };
        row()
            .id(("due", ix))
            .w_full()
            .h(due_height(narrow, crate::theme::rows(cx)))
            .px_3()
            .gap_3()
            .when(ix + 1 < self.due.len(), |d| {
                d.border_b_1().border_color(theme.border)
            })
            .cursor_pointer()
            .lit(theme.list_hover, cx)
            .child(title)
            .when(roomy, |d| {
                d.child(
                    div()
                        .w(px(140.))
                        .truncate()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(self.workspace_name(task.workspace_id.as_deref())),
                )
            })
            .children(due)
            .child(
                status_badge(task.status, cx)
                    .w(px(if malakt_words::lang() == malakt_words::Lang::En {
                        100.
                    } else {
                        76.
                    }))
                    .flex_none(),
            )
            .when(roomy, |d| {
                d.child(
                    div()
                        .w(px(120.))
                        .truncate()
                        .text_sm()
                        .child(self.assignee_label(&task.assignee_ids)),
                )
            })
            .on_click(
                cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.open_panel(&id, window, cx)
                }),
            )
            .test_support()
            .into_any_element()
    }

    pub(crate) fn list_title(&self) -> SharedString {
        match &self.nav {
            Nav::Home => say!("ホーム").into(),
            Nav::All => say!("すべてのタスク").into(),
            Nav::Unfiled => say!("未所属のタスク").into(),
            Nav::Workspace(id) => self
                .workspaces
                .iter()
                .find(|w| &w.id == id)
                .map(|w| SharedString::from(w.name.clone()))
                .unwrap_or_default(),
        }
    }

    fn filter_select<T: Clone + 'static>(
        &self,
        id: &'static str,
        label: &'static str,
        options: Vec<(SharedString, bool, T)>,
        apply: fn(&mut MainView, T),
        cx: &mut Context<Self>,
    ) -> Div {
        let reset = options.first().map(|o| (!o.1, o.2.clone()));
        let button = self.option_menu(id, options, apply, cx);
        let control = row()
            .w_full()
            .gap_1()
            .child(div().flex_1().min_w_0().child(button));
        col()
            .flex_1()
            .min_w(px(110.))
            .gap_1()
            .child(field_label(label, cx))
            .child(match reset {
                Some((active, value)) => control.child(clear_filter(
                    SharedString::from(format!("{id}-clear")),
                    active,
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        apply(this, value.clone());
                        this.refilter();
                        cx.notify();
                    }),
                )),
                None => control,
            })
    }

    fn option_menu<T: Clone + 'static>(
        &self,
        id: &'static str,
        options: Vec<(SharedString, bool, T)>,
        apply: fn(&mut MainView, T),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = options
            .iter()
            .find(|o| o.1)
            .map(|o| o.0.clone())
            .unwrap_or_default();
        let view = cx.entity().downgrade();
        button(id)
            .framed(cx)
            .w_full()
            .child(
                row()
                    .w_full()
                    .gap_1()
                    .child(div().flex_1().min_w_0().truncate().child(current))
                    .child(app_icon("chevron-down").xsmall().flex_none()),
            )
            .pop_menu(move |mut menu, _, _| {
                for (label, checked, value) in options.iter().cloned() {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                apply(this, value.clone());
                                this.refilter();
                                cx.notify();
                            });
                        },
                    ));
                }
                menu
            })
    }

    fn render_list_controls(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let q = &self.query;
        let sort = Sort::ALL
            .into_iter()
            .map(|s| (SharedString::from(s.label()), q.sort == s, s))
            .collect();
        let narrowed =
            q.in_place(self.nav == Nav::All).active_count() - usize::from(!q.q.trim().is_empty());
        let label: SharedString = if narrowed == 0 {
            say!("絞り込み").into()
        } else {
            say!("絞り込み {n}", n = narrowed).into()
        };
        let open = self.list_filters_open;
        col()
            .flex_none()
            .border_b_1()
            .border_color(theme.border)
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .gap_3()
                    .p_3()
                    .child(
                        col().flex_1().min_w(px(180.)).gap_1().child(
                            row()
                                .w_full()
                                .gap_1()
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Input::new(&self.inputs.search)
                                            .id("task-search")
                                            .aria_label(say!("検索"))
                                            .prefix(app_icon("search").small()),
                                    ),
                                )
                                .child(clear_filter(
                                    "task-search-clear",
                                    !q.q.trim().is_empty(),
                                    cx.listener(|this, _: &ClickEvent, window, cx| {
                                        this.query.q.clear();
                                        this.inputs
                                            .search
                                            .update(cx, |s, cx| s.set_value("", window, cx));
                                        this.load_inner_texts(cx);
                                        this.refilter();
                                        cx.notify();
                                    }),
                                )),
                        ),
                    )
                    .child(
                        row()
                            .flex_none()
                            .gap_3()
                            .child(feel::gloss(
                                button("filters-toggle")
                                    .framed(cx)
                                    .map_button(|b| {
                                        use gpui_kit::component::Selectable as _;
                                        b.selected(open || narrowed > 0)
                                    })
                                    .child(
                                        row().gap_1().child(label).child(
                                            app_icon(if open {
                                                "chevron-up"
                                            } else {
                                                "chevron-down"
                                            })
                                            .xsmall(),
                                        ),
                                    )
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.list_filters_open = !this.list_filters_open;
                                        cx.notify();
                                    })),
                            ))
                            .child(div().w(px(170.)).child(self.option_menu(
                                "f-sort",
                                sort,
                                |this, v| this.query.sort = v,
                                cx,
                            ))),
                    ),
            )
            .when(open, |d| d.child(self.render_filters(cx)))
    }

    fn render_filters(&self, cx: &mut Context<Self>) -> Div {
        let q = &self.query;
        let mut status = vec![(say!("すべて").into(), q.status.is_none(), None)];
        for s in Status::ALL {
            status.push((s.label().into(), q.status == Some(s), Some(s)));
        }
        let mut assignee = vec![
            (
                SharedString::from(say!("すべて")),
                q.assignee == AssigneeFilter::All,
                AssigneeFilter::All,
            ),
            (
                say!("自分").into(),
                q.assignee == AssigneeFilter::Me,
                AssigneeFilter::Me,
            ),
            (
                say!("未割り当て").into(),
                q.assignee == AssigneeFilter::Unassigned,
                AssigneeFilter::Unassigned,
            ),
        ];
        for p in self.people_here() {
            let value = AssigneeFilter::Person(p.id.clone());
            assignee.push((p.name.clone().into(), q.assignee == value, value));
        }
        let mut my_role = vec![(
            SharedString::from(say!("すべて")),
            q.my_role.is_none(),
            None,
        )];
        for role in Raci::ALL {
            my_role.push((
                say!("{code}（{role}）", code = role.code(), role = role.label()).into(),
                q.my_role == Some(role),
                Some(role),
            ));
        }
        let mut priority = vec![(
            SharedString::from(say!("すべて")),
            q.priority.is_none(),
            None,
        )];
        for p in [Prio::High, Prio::Mid, Prio::Low, Prio::None] {
            priority.push((p.label().into(), q.priority == Some(p), Some(p)));
        }
        let mut category = vec![(
            SharedString::from(say!("すべて")),
            q.category.is_none(),
            None,
        )];
        for c in &self.categories {
            category.push((
                c.clone().into(),
                q.category.as_ref() == Some(c),
                Some(c.clone()),
            ));
        }
        let mut time = vec![(SharedString::from(say!("すべて")), q.time.is_none(), None)];
        for f in view::TimeFilter::ALL {
            time.push((f.label().into(), q.time == Some(f), Some(f)));
        }
        row()
            .w_full()
            .flex_wrap()
            .items_end()
            .gap_3()
            .px_3()
            .pb_3()
            .child(self.filter_select(
                "f-status",
                say!("状態"),
                status,
                |this, v| this.query.status = v,
                cx,
            ))
            .child(self.filter_select(
                "f-assignee",
                say!("担当"),
                assignee,
                |this, v| this.query.assignee = v,
                cx,
            ))
            .child(self.filter_select(
                "f-role",
                say!("自分の役"),
                my_role,
                |this, v| this.query.my_role = v,
                cx,
            ))
            .child(self.filter_select(
                "f-priority",
                say!("優先度"),
                priority,
                |this, v| this.query.priority = v,
                cx,
            ))
            .child(self.filter_select(
                "f-category",
                say!("ラベル"),
                category,
                |this, v| this.query.category = v,
                cx,
            ))
            .child(self.filter_select(
                "f-time",
                say!("予想工数"),
                time,
                |this, v| this.query.time = v,
                cx,
            ))
            .when(self.nav == Nav::All, |d| {
                let mut options = vec![(view::WorkspaceFilter::All, say!("すべて").to_owned())];
                options.extend(view::workspace_choices(&self.workspaces));
                let options = options
                    .into_iter()
                    .map(|(value, label)| (label.into(), q.workspace == value, value))
                    .collect();
                d.child(self.filter_select(
                    "f-workspace",
                    say!("ワークスペース"),
                    options,
                    |this, v| this.query.workspace = v,
                    cx,
                ))
            })
    }

    fn render_bulk_bar(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let count = self.selected.len();
        let mut bar = row()
            .gap_2()
            .flex_wrap()
            .p_2()
            .rounded(feel::md())
            .bg(theme.secondary)
            .child(div().text_sm().child(say!("{count} 件を選択中", count)))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(say!("状態")),
            );
        for (i, s) in Status::ALL.into_iter().enumerate() {
            bar = bar.child(
                chip(("bulk-status", i), s.label(), false, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.bulk_apply(&BulkOp::Status(s), cx);
                    }))
                    .test_support(),
            );
        }
        bar = bar.child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(say!("優先度")),
        );
        for (i, p) in Prio::ALL.into_iter().enumerate() {
            bar = bar.child(
                chip(("bulk-prio", i), p.label(), false, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.bulk_apply(&BulkOp::Priority(p.value()), cx);
                    }))
                    .test_support(),
            );
        }
        for (id, label, modal) in [
            ("bulk-due", say!("期限"), Modal::BulkDue),
            ("bulk-assignees", say!("担当"), Modal::BulkAssignees),
            ("bulk-categories", say!("ラベル"), Modal::BulkCategories),
        ] {
            bar = bar.child(feel::gloss(button(id).label(label).small().on_click(
                cx.listener(move |this, _, window, cx| this.open_bulk(modal.clone(), window, cx)),
            )));
        }
        bar.child(div().flex_1())
            .child(feel::gloss(
                button("bulk-move")
                    .label(say!("移動"))
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.modal = Modal::MoveTasks(this.selected_ids());
                        cx.notify();
                    })),
            ))
            .child(feel::gloss(
                button("bulk-delete")
                    .label(say!("削除"))
                    .danger_framed(cx)
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.modal = Modal::DeleteTasks(this.selected_ids());
                        cx.notify();
                    })),
            ))
            .child(feel::gloss(
                button("bulk-clear")
                    .label(say!("選択を解除"))
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selected.clear();
                        cx.notify();
                    })),
            ))
    }

    fn render_list(&self, table: bool, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let active = self.query.in_place(self.nav == Nav::All).active_count();
        let tab = |id: &'static str,
                   icon: &'static str,
                   label: &'static str,
                   count: usize,
                   tab: Tab,
                   this: &Self,
                   cx: &mut Context<Self>| {
            let on = this.query.tab == tab;
            row()
                .id(id)
                .gap_1p5()
                .px_3()
                .py_1p5()
                .rounded(feel::md())
                .text_sm()
                .cursor_pointer()
                .tab_look(on, cx)
                .when(on, |d| d.font_weight(FontWeight::BOLD))
                .active(|s| s.opacity(0.6))
                .child(feel::tab_icon(app_icon(icon).small(), on, cx))
                .child(label)
                .child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(theme.muted_foreground)
                        .child(count.to_string()),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.query.tab = tab;
                    this.query.status = None;
                    this.refilter();
                    cx.notify();
                }))
                .test_support()
        };
        let visible = self.rows.len();
        let workspace_id = self.current_workspace().map(str::to_owned);
        let list_target = match &self.nav {
            Nav::Workspace(id) => Some(DropTarget::Workspace(Some(id.clone()))),
            Nav::Unfiled => Some(DropTarget::Workspace(None)),
            _ => None,
        };

        let mut header = row().flex_none().gap_2().flex_wrap();
        let date = workspace_id.as_ref().and_then(|id| {
            self.workspaces
                .iter()
                .find(|w| &w.id == id)
                .and_then(|w| w.date.clone())
        });
        let crumbs = self.render_crumbs(cx);
        let has_crumbs = crumbs.is_some();
        header = header
            .children(crumbs.map(|c| {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .overflow_hidden()
                    .text_sm()
                    .child(c)
            }))
            .child(
                row()
                    .when(!has_crumbs, |d| d.flex_1())
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .gap_2()
                    .text_sm()
                    .when_some(date, |d, date| {
                        d.child(
                            div()
                                .text_color(theme.muted_foreground)
                                .child(say!("基準日")),
                        )
                        .child(view::format_date(&date, &self.today))
                    }),
            );
        if let Some(id) = workspace_id.clone() {
            let (c, d) = (id.clone(), id.clone());
            header = header
                .child(feel::gloss(
                    button("ws-settings")
                        .icon(app_icon("sliders-horizontal"))
                        .tooltip(say!("タスク追加時の初期値"))
                        .framed(cx)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_workspace_settings(&d, window, cx)
                        })),
                ))
                .child(feel::gloss(
                    button("ws-export")
                        .icon(app_icon("download"))
                        .tooltip(say!("エクスポート"))
                        .framed(cx)
                        .on_click(cx.listener(|this, _, window, cx| this.export(window, cx))),
                ))
                .child(feel::gloss(
                    button("ws-import")
                        .icon(app_icon("upload"))
                        .tooltip(say!("インポート"))
                        .framed(cx)
                        .on_click(cx.listener(|this, _, window, cx| this.import(window, cx))),
                ))
                .child(feel::gloss(
                    button("ws-delete")
                        .icon(app_icon("trash"))
                        .tooltip(say!("削除"))
                        .framed(cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.modal = Modal::DeleteWorkspace(c.clone());
                            cx.notify();
                        })),
                ));
        }
        header = header.child(self.stats_button(cx)).child(feel::gloss(
            button("new-task-open")
                .icon(app_icon("plus"))
                .label(say!("新しいタスク"))
                .primary()
                .elevate(Elevation::Low, cx)
                .on_click(cx.listener(|this, _, window, cx| this.add_task(window, cx))),
        ));

        let rows = if visible == 0 {
            col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_2()
                .py_8()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(view::empty_text(
                    &self.tasks,
                    &self.query.in_place(self.nav == Nav::All),
                ))
                .when(active > 0, |d| {
                    d.child(feel::gloss(
                        button("clear-filters")
                            .label(say!("絞り込みを解除"))
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.query.clear_filters();
                                this.inputs
                                    .search
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                this.refilter();
                                cx.notify();
                            })),
                    ))
                })
        } else {
            let (sizes, height) = self.row_sizes[usize::from(!table)].clone();
            col()
                .relative()
                .h(height)
                .min_h(height.min(task_height(table, self.row_density)))
                .child(crate::scroll::area(
                    "task-list",
                    &self.list_scroll,
                    gpui_kit::base::v_virtual_list(
                        cx.entity(),
                        "task-list",
                        sizes,
                        move |this, range: Range<usize>, _, cx| {
                            range
                                .map(|at| match this.rows[at] {
                                    ListRow::Task { index, depth } => {
                                        this.render_task_row(index, depth, table, cx)
                                    }
                                    ListRow::Folder {
                                        workspace,
                                        depth,
                                        count,
                                        open,
                                    } => this
                                        .render_folder_row(at, workspace, depth, count, open, cx),
                                })
                                .collect::<Vec<_>>()
                        },
                    )
                    .track_scroll(&self.list_scroll)
                    .flex_1(),
                ))
                .vertical_scrollbar(&self.list_scroll)
        };

        let card = col()
            .min_h_0()
            .border_1()
            .border_color(theme.border)
            .rounded(feel::lg())
            .bg(glass(theme.popover, cx))
            .elevate(Elevation::Low, cx)
            .overflow_hidden()
            .when(
                list_target.is_some()
                    && self.task_drop.as_ref().and_then(|d| d.over.as_ref())
                        == list_target.as_ref(),
                |d| d.border_color(theme.primary),
            )
            .child(
                row()
                    .flex_none()
                    .gap_1()
                    .p_2()
                    .bg(theme.muted.opacity(0.5))
                    .border_b_1()
                    .border_color(theme.border)
                    .child(tab(
                        "tab-open",
                        "circle-dot",
                        Tab::Open.label(),
                        self.counts.open,
                        Tab::Open,
                        self,
                        cx,
                    ))
                    .child(tab(
                        "tab-closed",
                        "circle-check",
                        Tab::Closed.label(),
                        self.counts.closed,
                        Tab::Closed,
                        self,
                        cx,
                    ))
                    .child(tab(
                        "tab-others",
                        "users",
                        Tab::Others.label(),
                        self.counts.others,
                        Tab::Others,
                        self,
                        cx,
                    )),
            )
            .child(self.render_list_controls(cx))
            .when(!self.selected.is_empty(), |d| {
                d.child(div().p_2().child(self.render_bulk_bar(cx)))
            })
            .when(table, |d| d.child(self.render_table_head(cx)))
            .child(rows)
            .child(self.render_quick_add_row(table, cx));

        let view = cx.entity().downgrade();
        div()
            .size_full()
            .relative()
            .when_some(list_target, |d, target| {
                d.child(self.drops.mark(view.clone(), Some(target), true))
            })
            .child(
                div()
                    .id("list-page")
                    .size_full()
                    .track_scroll(&self.page_scroll)
                    .overflow_y_scroll()
                    .child(
                        col()
                            .size_full()
                            .min_h(px(if table { 380. } else { 520. }))
                            .p_6()
                            .pb(px(72.))
                            .gap_3()
                            .child(header)
                            .child(card),
                    )
                    .right_menu(move |menu, _, cx| menu.item(paste_item(&view, cx))),
            )
            .vertical_scrollbar(&self.page_scroll)
            .child(
                div()
                    .absolute()
                    .right_6()
                    .bottom(px(16.))
                    .child(feel::gloss_round(
                        button("fab-new-task")
                            .icon(app_icon("plus"))
                            .primary()
                            .large()
                            .rounded(px(999.))
                            .elevate(Elevation::High, cx)
                            .tooltip(say!("新しいタスク"))
                            .on_click(cx.listener(|this, _, window, cx| this.add_task(window, cx))),
                    )),
            )
    }

    fn render_table_head(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let all = !self.visible.is_empty() && self.selected.len() == self.visible.len();
        row()
            .h_9()
            .px_3()
            .gap_3()
            .flex_none()
            .bg(theme.muted.opacity(0.4))
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .font_weight(FontWeight::BOLD)
            .text_color(theme.muted_foreground)
            .child(
                div().w_6().flex_none().child(
                    Checkbox::new("select-all")
                        .py(px(4.))
                        .my(px(-4.))
                        .accessibility_label(say!("表示中のタスクをすべて選択"))
                        .checked(all)
                        .indeterminate(!all && !self.selected.is_empty())
                        .on_click(cx.listener(|this, _: &bool, _, cx| this.toggle_select_all(cx))),
                ),
            )
            .child(div().flex_1().min_w_0().flex().child(self.column_menu(
                "col-title",
                say!("タイトル"),
                None,
                cx,
            )))
            .children(
                self.shown_columns()
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .map(|c| {
                        let column = c.column;
                        let over = self.column_drag.as_ref().is_some_and(|d| {
                            d.moved && d.over == Some(column) && d.column != column
                        });
                        let dragged = self
                            .column_drag
                            .as_ref()
                            .is_some_and(|d| d.moved && d.column == column);
                        let resizing = self.column_resize.is_some_and(|(r, _, _)| r == column);
                        div()
                            .id(("col-head", column as usize))
                            .relative()
                            .w(px(c.width))
                            .h_full()
                            .flex_none()
                            .flex()
                            .items_center()
                            .when(over, |d| d.bg(theme.accent))
                            .when(dragged, |d| d.opacity(0.5))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    this.column_drag = Some(crate::state::ColumnDrag {
                                        column,
                                        start_x: f32::from(event.position.x),
                                        moved: false,
                                        over: None,
                                    });
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                                if let Some(drag) = &mut this.column_drag {
                                    if drag.moved && drag.over != Some(column) {
                                        drag.over = Some(column);
                                        cx.notify();
                                    }
                                }
                            }))
                            .child(self.column_menu(
                                ("col-menu", column as usize),
                                column.label(),
                                Some(column),
                                cx,
                            ))
                            .child(
                                div()
                                    .id(("col-resize", column as usize))
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(px(-9.))
                                    .w(px(6.))
                                    .cursor_col_resize()
                                    .when(resizing, |d| d.bg(theme.ring))
                                    .lit(theme.ring, cx)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            if event.click_count >= 2 {
                                                this.reset_column_width(column, cx);
                                            } else {
                                                this.start_column_resize(
                                                    column,
                                                    f32::from(event.position.x),
                                                    cx,
                                                );
                                            }
                                        }),
                                    )
                                    .test_support(),
                            )
                            .test_support()
                    }),
            )
            .children(self.plugin_heads(cx))
    }

    fn column_menu(
        &self,
        id: impl Into<ElementId>,
        label: &'static str,
        column: Option<Column>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let current = self.column_sorted(column);
        let open = self
            .column_menu
            .as_ref()
            .filter(|open| open.column == column);
        let motion = self.motion && self.sort_turns > 0;
        let turns = self.sort_turns;
        div()
            .relative()
            .flex()
            .min_w_0()
            .child(
                row()
                    .id(id)
                    .min_w_0()
                    .ml(px(-6.))
                    .px(px(6.))
                    .py_0p5()
                    .gap_1()
                    .rounded(feel::md())
                    .cursor_pointer()
                    .when(open.is_some(), |d| d.bg(theme.accent))
                    .when(current.is_some(), |d| d.text_color(theme.foreground))
                    .lit(theme.accent, cx)
                    .sunk(theme.primary.opacity(0.4), cx)
                    .child(div().min_w_0().truncate().child(label))
                    .when_some(current, |d, descending| {
                        let arrow = div().relative().flex_none().child(
                            app_icon(if descending { "arrow-down" } else { "arrow-up" }).xsmall(),
                        );
                        if !motion {
                            return d.child(arrow);
                        }
                        let from = if descending { -5. } else { 5. };
                        d.child(arrow.with_animation(
                            ("sort-arrow", turns),
                            appear(200),
                            move |d, t| d.opacity(t).top(px(from * (1. - t))),
                        ))
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if this.column_drag.as_ref().is_some_and(|d| d.moved) {
                            return;
                        }
                        if event.standard_click() {
                            this.sort_by_column(column, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.toggle_column_menu(column, window, cx);
                        }),
                    )
                    .test_support(),
            )
            .when_some(open, |d, open| {
                d.child(
                    div().absolute().top_full().left(px(-6.)).child(
                        deferred(
                            anchored()
                                .snap_to_window_with_margin(px(8.))
                                .child(div().occlude().pt_1().child(open.menu.clone())),
                        )
                        .with_priority(1),
                    ),
                )
            })
    }

    fn column_cells(&self, mut cells: [Option<AnyElement>; Column::ALL.len()]) -> Vec<Div> {
        self.shown_columns()
            .map(|c| {
                div()
                    .w(px(c.width))
                    .flex_none()
                    .min_w_0()
                    .overflow_hidden()
                    .children(cells[c.column as usize].take())
            })
            .collect()
    }

    fn last_comment_cell(
        &self,
        task: &Todo,
        ix: usize,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(last) = &task.comments.last else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let line = view::one_line(&last.body);
        let by_bot = last.actor.bot_id().is_some();
        let author = if by_bot {
            self.actor_name(&last.actor).unwrap_or_default()
        } else {
            last.author_id
                .as_deref()
                .map_or("", |a| self.person_name(a))
                .to_owned()
        };
        let star = by_bot && last.actor.bot_id() == self.main_bot.as_deref();
        let mark = if by_bot {
            last.actor.badge()
        } else {
            last.actor.machine_name().or_else(|| last.actor.badge())
        };
        let rest = [
            mark.unwrap_or_default(),
            view::format_datetime(last.created_at),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("　");
        let head = match author.is_empty() {
            true => rest,
            false => format!("{author}　{rest}"),
        };
        let body = last.body.clone();
        let shown = row()
            .w_full()
            .min_w_0()
            .gap_2()
            .text_sm()
            .child(div().flex_1().min_w_0().truncate().child(line))
            .when(
                self.column_width(Column::LastComment) >= LAST_COMMENT_TIME_FROM,
                |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .mono_font(cx)
                            .text_color(theme.muted_foreground)
                            .child(view::format_relative(last.created_at, now)),
                    )
                },
            );
        div()
            .id(("last-comment-tip", ix))
            .w_full()
            .min_w_0()
            .child(
                self.comment_button(("last-comment", ix), &last.id, cx)
                    .w_full()
                    .child(value_shown(shown)),
            )
            .tooltip(move |window, cx| {
                let (head, body, author) = (head.clone(), body.clone(), author.clone());
                gpui_kit::component::tooltip::Tooltip::element(move |_, cx| {
                    let head = match head.strip_prefix(author.as_str()).filter(|_| star) {
                        Some(rest) => row()
                            .gap_0p5()
                            .child(author.clone())
                            .child(crate::bot_look::main_star().flex_none())
                            .child(rest.to_owned()),
                        None => row().child(head.clone()),
                    };
                    col()
                        .max_w(cx.theme().font_size * 28.)
                        .gap_1()
                        .child(head.text_xs().text_color(cx.theme().muted_foreground))
                        .child(
                            div()
                                .whitespace_normal()
                                .line_clamp(LAST_COMMENT_TIP_LINES)
                                .text_ellipsis()
                                .child(body.clone()),
                        )
                })
                .build(window, cx)
            })
            .into_any_element()
    }

    fn comment_count_cell(&self, task: &Todo, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(last) = task
            .comments
            .last
            .as_ref()
            .filter(|_| task.comments.count > 0)
        else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let shown = row()
            .gap_1()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(app_icon("message-square").small())
            .child(div().mono_font(cx).child(task.comments.count.to_string()));
        self.comment_button(("comment-count", ix), &last.id, cx)
            .tooltip(say!("最新のコメントを開く"))
            .child(value_shown(shown))
            .into_any_element()
    }

    fn comment_button(
        &self,
        id: impl Into<ElementId>,
        comment: &Id,
        cx: &mut Context<Self>,
    ) -> Button {
        let comment = comment.clone();
        button(id)
            .ghost()
            .small()
            .max_w_full()
            .justify_start()
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if this.dragging_task() {
                    return;
                }
                this.open_comment(&comment, window, cx)
            }))
    }

    fn assignee_room(&self, table: bool, cx: &App) -> Pixels {
        let rem = cx.theme().font_size;
        let pad = rem * 0.25;
        let height = task_height(table, self.row_density) - pad;
        if table {
            height
        } else {
            height - rem * 1.5 - rem * 0.25
        }
    }

    fn assignee_cell(&self, ids: &[Id], table: bool, cx: &App) -> Div {
        let theme = cx.theme();
        if ids.is_empty() {
            return div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(say!("未割り当て"));
        }
        let rem = theme.font_size;
        let line = rem * 1.5;
        let gap = rem * 0.25;
        let room = self.assignee_room(table, cx);
        let lines = ((room + gap) / (line + gap)).floor().max(1.);
        let names = ids
            .iter()
            .map(|id| SharedString::from(self.person_name(id).replace('\n', " ")))
            .collect();
        div()
            .min_w_0()
            .text_sm()
            .child(crate::people_fit::people_fit(names, lines as usize))
    }

    fn value_menu<T: Clone + 'static>(
        &self,
        id: impl Into<ElementId>,
        shown: Div,
        options: Vec<(SharedString, bool, T)>,
        apply: impl Fn(&mut MainView, T, &mut Context<MainView>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let id = id.into();
        let trigger = button(id.clone())
            .ghost()
            .small()
            .h_auto()
            .min_h_6()
            .max_w_full()
            .py_0p5()
            .justify_start()
            .child(value_shown(shown));
        self.cell_menu(
            id,
            trigger,
            move |mut menu, _, _| {
                for (label, checked, value) in options.iter().cloned() {
                    let view = view.clone();
                    let apply = apply.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| apply(this, value.clone(), cx));
                        },
                    ));
                }
                menu
            },
            cx,
        )
    }

    fn status_menu(
        &self,
        id: impl Into<ElementId>,
        task: &Id,
        current: Status,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let task = task.clone();
        let id = id.into();
        let trigger = button(id.clone())
            .ghost()
            .small()
            .justify_start()
            .child(value_shown(status_badge(current, cx)));
        self.cell_menu(
            id,
            trigger,
            move |menu, _, _| status_items(menu, &view, &task, current),
            cx,
        )
    }

    fn status_chip(
        &self,
        id: impl Into<ElementId>,
        task: &Id,
        current: Status,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let task = task.clone();
        let id = id.into();
        let shown = row()
            .gap_1p5()
            .text_sm()
            .child(
                app_icon(status_icon(current))
                    .small()
                    .text_color(status_color(current, cx)),
            )
            .child(current.label());
        let trigger = button(id.clone())
            .ghost()
            .small()
            .justify_start()
            .child(value_shown(shown));
        self.cell_menu(
            id,
            trigger,
            move |menu, _, _| status_items(menu, &view, &task, current),
            cx,
        )
    }

    fn title_status(&self, task: &Id, current: Status, cx: &mut Context<Self>) -> Div {
        let view = cx.entity().downgrade();
        let task = task.clone();
        let trigger = button("title-status")
            .ghost()
            .small()
            .tooltip(say!("状態"))
            .icon(app_icon(status_icon(current)).text_color(status_color(current, cx)));
        div().flex_none().pt_2().child(self.cell_menu(
            "title-status",
            trigger,
            move |menu, _, _| status_items(menu, &view, &task, current),
            cx,
        ))
    }

    fn priority_options(current: Prio) -> Vec<(SharedString, bool, u8)> {
        [Prio::High, Prio::Mid, Prio::Low, Prio::None]
            .into_iter()
            .map(|p| (p.label().into(), p == current, p.value()))
            .collect()
    }

    fn assignee_options(
        &self,
        workspace: Option<&str>,
        ids: &[Id],
    ) -> Vec<(SharedString, bool, Id)> {
        self.people
            .iter()
            .filter(|p| ids.contains(&p.id) || self.person_is_in(p, workspace))
            .map(|p| (p.name.clone().into(), ids.contains(&p.id), p.id.clone()))
            .collect()
    }

    fn render_crumbs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Nav::Workspace(id) = &self.nav else {
            return None;
        };
        let path = view::workspace_path(&self.workspaces, id);
        if path.len() < 2 {
            return None;
        }
        let theme = cx.theme().clone();
        let last = path.len() - 1;
        let mut bar = row().id("crumbs").min_w_0().gap_0p5();
        for (i, crumb) in view::crumbs(path.len(), MAX_CRUMBS).into_iter().enumerate() {
            if i > 0 {
                bar = bar.child(
                    div()
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .child(app_icon("chevron-right").small()),
                );
            }
            bar = bar.child(match crumb {
                view::Crumb::At(at) => self.render_crumb(path[at], at == last, cx),
                view::Crumb::More(hidden) => {
                    let view = cx.entity().downgrade();
                    let hidden: Vec<(Id, SharedString)> = hidden
                        .into_iter()
                        .map(|at| {
                            let w = &self.workspaces[path[at]];
                            (w.id.clone(), w.name.clone().into())
                        })
                        .collect();
                    button("crumb-more")
                        .icon(app_icon("ellipsis"))
                        .ghost()
                        .small()
                        .tooltip(say!("上の階層"))
                        .pop_menu(move |mut menu, _, _| {
                            for (id, name) in &hidden {
                                let (view, id) = (view.clone(), id.clone());
                                menu = menu.item(PopupMenuItem::new(name.clone()).on_click(
                                    move |_, _, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.go_here(Nav::Workspace(id.clone()), cx)
                                        });
                                    },
                                ));
                            }
                            menu
                        })
                        .into_any_element()
                }
            });
        }
        Some(bar.test_support().into_any_element())
    }

    fn render_crumb(&self, workspace: usize, current: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let ws = &self.workspaces[workspace];
        let name: SharedString = ws.name.clone().into();
        let tip = name.clone();
        let go = ws.id.clone();
        let el = row()
            .id(("crumb", workspace))
            .min_w(rems(
                crumb_min(&ws.name, if current { 8. } else { 4. }) + CRUMB_CHROME,
            ))
            .gap_1p5()
            .px_1p5()
            .py_0p5()
            .rounded(feel::md())
            .when(!current, |d| {
                d.cursor_pointer()
                    .text_color(theme.muted_foreground)
                    .hover(|s| s.text_color(theme.foreground))
                    .lit(theme.accent, cx)
                    .sunk(theme.primary.opacity(0.4), cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if this.dragging_task() {
                            return;
                        }
                        this.go_here(Nav::Workspace(go.clone()), cx);
                    }))
            })
            .child(div().flex_none().child(workspace_icon(
                ws.icon.as_deref(),
                ws.color.as_deref(),
                NAV_ICON_SIZE,
                cx,
            )))
            .child(div().min_w_0().max_w(px(240.)).truncate().child(name))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            });
        if current {
            return el.test_support().into_any_element();
        }
        self.drop_zone(el, DropTarget::Workspace(Some(ws.id.clone())), cx)
            .test_support()
            .into_any_element()
    }

    fn render_folder_row(
        &self,
        at: usize,
        workspace: usize,
        depth: usize,
        count: usize,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let ws = &self.workspaces[workspace];
        let cursor = self.cursor.as_deref() == Some(ws.id.as_str());
        let (toggle_id, go_id, menu_id) = (ws.id.clone(), ws.id.clone(), ws.id.clone());
        let view = cx.entity().downgrade();
        let el = row()
            .id(("folder", at))
            .w_full()
            .h(FOLDER_HEIGHT * self.row_density.rows())
            .relative()
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(theme.border)
            .cursor_pointer()
            .when(cursor, |d| {
                d.bg(theme.accent.opacity(0.4)).child(
                    div()
                        .id(("folder-cursor", at))
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(3.))
                        .bg(theme.primary)
                        .test_support(),
                )
            })
            .when(!cursor, |d| d.lit(theme.muted.opacity(0.4), cx))
            .sunk(theme.accent.opacity(0.6), cx)
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .pl(LIST_INDENT * depth as f32)
                    .child(
                        div()
                            .id(("folder-toggle", at))
                            .flex_none()
                            .size_6()
                            .mr_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(feel::md())
                            .text_color(theme.muted_foreground)
                            .hover(|s| s.bg(theme.accent).text_color(theme.foreground))
                            .sunk(theme.primary.opacity(0.4), cx)
                            .child(
                                app_icon(if open {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                })
                                .small(),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.toggle_list_folder(&toggle_id, cx);
                            }))
                            .test_support(),
                    )
                    .child(div().flex_none().child(workspace_icon(
                        ws.icon.as_deref(),
                        ws.color.as_deref(),
                        NAV_ICON_SIZE,
                        cx,
                    )))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .child(ws.name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(count.to_string()),
                    ),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if this.dragging_task() {
                    return;
                }
                this.go_here(Nav::Workspace(go_id.clone()), cx);
            }));
        self.drop_zone(el, DropTarget::Workspace(Some(ws.id.clone())), cx)
            .rounded_none()
            .test_support()
            .right_menu(move |menu, _, _| {
                let item =
                    |label: &'static str, run: fn(&mut MainView, Id, &mut Context<MainView>)| {
                        let view = view.clone();
                        let id = menu_id.clone();
                        PopupMenuItem::new(label).on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| run(this, id.clone(), cx));
                        })
                    };
                menu.item(item(say!("開く"), |this, id, cx| {
                    this.go_here(Nav::Workspace(id), cx)
                }))
                .item(item(
                    if open {
                        say!("折りたたむ")
                    } else {
                        say!("展開")
                    },
                    |this, id, cx| this.toggle_list_folder(&id, cx),
                ))
            })
            .into_any_element()
    }

    fn render_task_row(
        &self,
        ix: usize,
        depth: usize,
        table: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let task = &self.tasks[self.visible[ix]];
        let id = task.id.clone();
        let active = self.panel.as_deref() == Some(id.as_str());
        let cursor = self.cursor.as_deref() == Some(id.as_str());
        let closed = !task.status.is_open();
        let now = malakt_core::now_ms();
        let arranging = {
            let session = self.ai_session.read(cx);
            session.is_arranging(&task.id) || session.is_tracking(&task.id)
        };

        let select = {
            let id = id.clone();
            div().w_6().flex_none().child(
                Checkbox::new(("select", ix))
                    .py(px(4.))
                    .my(px(-4.))
                    .accessibility_label(say!("「{title}」を選択", title = task.title))
                    .checked(self.selected.contains(&task.id))
                    .on_click(cx.listener(move |this, _: &bool, window, cx| {
                        this.click_select(&id, window.modifiers().shift, cx)
                    })),
            )
        };
        let mut chips = row().gap_1().overflow_hidden();
        let mut has_chips = false;
        let home = (self.nav == Nav::All)
            .then_some(task.workspace_id.as_deref())
            .flatten()
            .map(|id| view::workspace_path(&self.workspaces, id))
            .filter(|path| !path.is_empty());
        if let Some(path) = home {
            has_chips = true;
            let ws = &self.workspaces[path[path.len() - 1]];
            let go = ws.id.clone();
            let names: Vec<&str> = path
                .iter()
                .map(|&at| self.workspaces[at].name.as_str())
                .collect();
            let tip: SharedString = names.join(" › ").into();
            let parents = names[..names.len() - 1]
                .iter()
                .map(|name| format!("{name} › "))
                .collect::<String>();
            chips = chips.child(
                row()
                    .id(("home", ix))
                    .flex_shrink(1.)
                    .min_w_0()
                    .max_w(rems(16.))
                    .gap_1()
                    .items_center()
                    .px_1p5()
                    .rounded(feel::md())
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.accent).text_color(theme.foreground))
                    .sunk(theme.primary.opacity(0.4), cx)
                    .child(workspace_icon(
                        ws.icon.as_deref(),
                        ws.color.as_deref(),
                        px(12.),
                        cx,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(format!("{parents}{}", ws.name)),
                    )
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if this.dragging_task() {
                            return;
                        }
                        this.go_here(Nav::Workspace(go.clone()), cx)
                    }))
                    .test_support(),
            );
        }
        for (at, category) in task.categories.iter().enumerate() {
            has_chips = true;
            chips = chips.child(
                div()
                    .id(SharedString::from(format!("row-label-{ix}-{at}")))
                    .flex_shrink(1.)
                    .min_w(px(48.))
                    .max_w(rems(16.))
                    .px_2()
                    .rounded_full()
                    .border_1()
                    .border_color(theme.foreground.opacity(0.2))
                    .bg(theme.secondary)
                    .text_xs()
                    .child(div().min_w_0().truncate().child(category.clone()))
                    .test_support(),
            );
        }
        if !closed && task.percent > 0 {
            has_chips = true;
            chips = chips.child(
                row()
                    .flex_none()
                    .gap_1()
                    .items_center()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(percent_bar(task.percent, px(48.), cx))
                    .child(format!("{}%", task.percent)),
            );
        }
        if !task.linked_workspace_ids.is_empty() {
            has_chips = true;
            chips = chips.child(
                row()
                    .flex_none()
                    .gap_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(app_icon("link").xsmall())
                    .child(say!("同期 {n}", n = task.linked_workspace_ids.len() + 1)),
            );
        }
        let repeating = self.repeating.contains(&task.id).then(|| {
            div()
                .id(("repeating", ix))
                .flex_none()
                .text_color(theme.muted_foreground)
                .child(app_icon("repeat").xsmall())
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(say!("繰り返し")).build(window, cx)
                })
        });
        let title = {
            let id = id.clone();
            col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .pl(LIST_INDENT * depth as f32
                    + px(if task.parent_id.is_some() { 16. } else { 0. }))
                .child(
                    div()
                        .id(("title", ix))
                        .flex()
                        .items_center()
                        .gap_2()
                        .when(arranging, |d| {
                            d.child(
                                div()
                                    .id(("ai-working", ix))
                                    .flex_none()
                                    .child(Spinner::new().small())
                                    .test_support(),
                            )
                        })
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .cursor_pointer()
                        .hover(|s| s.text_color(theme.primary))
                        .active(|s| s.opacity(0.6))
                        .when(closed, |d| {
                            d.text_color(theme.muted_foreground).line_through()
                        })
                        .child(div().min_w_0().truncate().child(task.title.clone()))
                        .children(self.read_only_mark(("read-only", ix), &task.id, px(12.), cx))
                        .children(repeating)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            if this.dragging_task() {
                                return;
                            }
                            this.open_panel(&id, window, cx)
                        }))
                        .test_support(),
                )
                .when(has_chips, |d| d.child(chips))
        };
        let status = self.status_menu(("status", ix), &id, task.status, cx);
        let completing = self
            .task_step(cx)
            .filter(|step| *step == malakt_core::tutorial::Step::CompleteTask)
            .filter(|_| {
                let open = self
                    .visible
                    .iter()
                    .map(|&i| &self.tasks[i])
                    .find(|t| t.status != Status::Completed);
                open.is_some_and(|open| open.id == id)
            });
        let status = match completing {
            Some(step) => self.task_pointed(status, step, cx).into_any_element(),
            None => status.into_any_element(),
        };
        let current = Prio::of(task.priority);
        let priority = {
            let id = id.clone();
            self.value_menu(
                ("prio", ix),
                priority_label(current, cx),
                Self::priority_options(current),
                move |this, value, cx| {
                    let id = id.clone();
                    this.act(Act::Priority { id, value }, cx);
                },
                cx,
            )
        };
        let assignees = {
            let id = id.clone();
            self.value_menu(
                ("assignee", ix),
                self.assignee_cell(&task.assignee_ids, table, cx),
                self.assignee_options(task.workspace_id.as_deref(), &task.assignee_ids),
                move |this, person: Id, cx| {
                    let id = id.clone();
                    this.act(Act::Person { id, person }, cx);
                },
                cx,
            )
        };
        let due = {
            let format = crate::theme::due_format(cx);
            let view = cx.entity().downgrade();
            div()
                .id(("due-cell", ix))
                .max_w_full()
                .child(self.date_trigger(
                    ("due", ix),
                    crate::date_pick::DateTarget::Task {
                        id: id.clone(),
                        which: When::Due,
                        list: true,
                    },
                    self.due_label(task, cx).min_w_0().truncate().text_sm(),
                    cx,
                ))
                .test_support()
                .right_menu(move |menu, _, _| crate::state::due_format_items(menu, &view, format))
        };
        let updated = div()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(view::format_relative(task.updated_at, now));
        let estimate = self.estimate_trigger(
            ("estimate", ix),
            crate::estimate_pick::EstimateTarget {
                id: id.clone(),
                list: true,
            },
            cx,
        );
        let elapsed = self.elapsed_cell(task, ix, cx);
        let last_comment = self.last_comment_cell(task, ix, now, cx);
        let comment_count = self.comment_count_cell(task, ix, cx);

        let view = cx.entity().downgrade();
        let menu_id = id.clone();
        let menu_status = task.status;
        let dragged = self
            .task_drag
            .as_ref()
            .is_some_and(|d| d.moved && d.id == id);
        let drop_edge = (self.drop_over() == Some(&DropTarget::Row(ix)))
            .then(|| {
                let from = self
                    .dragged_task()
                    .and_then(|d| self.visible.iter().position(|&i| self.tasks[i].id == *d));
                match from {
                    Some(from) => (from != ix).then_some(from > ix),
                    None => Some(true),
                }
            })
            .flatten();
        let drag_id = id.clone();
        let base = div()
            .id(("row", ix))
            .w_full()
            .relative()
            .border_b_1()
            .border_color(theme.border)
            .when(dragged, |d| d.opacity(0.4))
            .when_some(drop_edge, |d, above| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .h(px(3.))
                        .when(above, |d| d.top_0())
                        .when(!above, |d| d.bottom_0())
                        .bg(theme.primary),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.start_task_drag(&drag_id, event.position, cx)
                }),
            )
            .drag_over::<ExternalPaths>(drop_tint)
            .on_drop(cx.listener({
                let id = id.clone();
                move |this, paths: &ExternalPaths, _, cx| {
                    this.attach_paths_to(&id, paths.paths(), cx);
                }
            }))
            .drag_over::<ExternalText>(text_tint)
            .on_drop(cx.listener({
                let id = id.clone();
                move |this, text: &ExternalText, _, cx| {
                    this.drop_urls(Some(&id), text.text(), cx);
                }
            }))
            .child(
                self.drops
                    .mark(view.clone(), Some(DropTarget::Row(ix)), false),
            )
            .when(cursor, |d| {
                d.child(
                    div()
                        .id(("row-cursor", ix))
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(3.))
                        .bg(theme.primary)
                        .test_support(),
                )
            })
            .when(active || cursor, |d| {
                feel::selected(d, theme.accent.opacity(0.4), cx)
            })
            .when(!active && !cursor, |d| d.lit(theme.muted.opacity(0.4), cx));
        let row_el = if table {
            base.h(task_height(true, self.row_density))
                .flex()
                .flex_row()
                .items_center()
                .px_3()
                .gap_3()
                .child(select)
                .child(title)
                .children(self.column_cells([
                    Some(status.into_any_element()),
                    Some(priority.into_any_element()),
                    Some(assignees.into_any_element()),
                    Some(due.into_any_element()),
                    Some(updated.into_any_element()),
                    Some(estimate.into_any_element()),
                    Some(elapsed),
                    Some(last_comment),
                    Some(comment_count),
                ]))
                .children(self.plugin_cells(&id, cx))
        } else {
            base.h(task_height(false, self.row_density))
                .flex()
                .flex_col()
                .justify_center()
                .px_3()
                .gap_1()
                .child(row().gap_3().child(select).child(title))
                .child(
                    row()
                        .gap_1()
                        .pl_8()
                        .child(status)
                        .child(priority)
                        .child(due)
                        .child(assignees),
                )
        };
        row_el
            .test_support()
            .right_menu(move |menu, window, cx| {
                let item = |label: &'static str,
                            run: fn(&mut MainView, Id, &mut Window, &mut Context<MainView>)| {
                    let view = view.clone();
                    let id = menu_id.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| run(this, id.clone(), window, cx));
                    })
                };
                menu.item(item(say!("開く"), |this, id, window, cx| {
                    this.open_panel(&id, window, cx)
                }))
                .submenu(say!("状態を変更"), window, cx, {
                    let (view, id) = (view.clone(), menu_id.clone());
                    move |menu, _, _| status_items(menu, &view, &id, menu_status)
                })
                .separator()
                .item(item(say!("コピー"), |this, id, _, cx| {
                    this.copy_task(&id, cx)
                }))
                .item(paste_item(&view, cx))
                .map(|menu| {
                    crate::plugins::menu_items(
                        menu,
                        &crate::plugins::get(cx).commands(malakt_plugins::Place::Task),
                        &view,
                        &crate::plugins::Target::Task(menu_id.clone()),
                    )
                })
                .separator()
                .item(item(say!("削除"), |this, id, _, cx| {
                    this.modal = Modal::DeleteTasks(vec![id]);
                    cx.notify();
                }))
            })
            .into_any_element()
    }

    fn render_quick_add_row(&self, table: bool, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let quick = &self.quick;
        let status = self.value_menu(
            "quick-status",
            status_badge(quick.status, cx),
            Status::ALL
                .into_iter()
                .map(|s| (s.label().into(), s == quick.status, s))
                .collect(),
            |this, value, cx| {
                this.quick.status = value;
                this.touch_quick(cx);
            },
            cx,
        );
        let current = Prio::of(quick.priority);
        let priority = self.value_menu(
            "quick-priority",
            priority_label(current, cx),
            Self::priority_options(current),
            |this, value, cx| {
                this.quick.priority = value;
                this.touch_quick(cx);
            },
            cx,
        );
        let assignees = self.value_menu(
            "quick-assignee",
            self.assignee_cell(&quick.assignee_ids, table, cx),
            self.assignee_options(self.current_workspace(), &quick.assignee_ids),
            |this, person: Id, cx| {
                if let Some(i) = this.quick.assignee_ids.iter().position(|a| a == &person) {
                    this.quick.assignee_ids.remove(i);
                } else {
                    this.quick.assignee_ids.push(person);
                }
                this.touch_quick(cx);
            },
            cx,
        );
        let due = self.date_trigger(
            "quick-due",
            crate::date_pick::DateTarget::Quick,
            match &quick.due {
                Some(due) => div().text_sm().child(view::format_date(due, &self.today)),
                None => div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("—"),
            },
            cx,
        );
        let input = Input::new(&self.inputs.quick_add)
            .id("quick-add")
            .aria_label(say!("タスクを追加"))
            .prefix(app_icon("plus").small())
            .flex_1();
        let input = match self.task_step(cx) {
            Some(step @ malakt_core::tutorial::Step::AddTask) => self
                .task_pointed(input, step, cx)
                .flex()
                .flex_1()
                .into_any_element(),
            _ => input.into_any_element(),
        };
        let view = cx.entity().downgrade();
        let submit = move || {
            let view = view.clone();
            feel::gloss(
                button("quick-add-submit")
                    .label(say!("追加"))
                    .primary()
                    .on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| this.submit_quick_add(window, cx));
                    }),
            )
        };
        let updated_shown = self.shown_columns().any(|c| c.column == Column::Updated);
        let base = div()
            .flex_none()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.muted.opacity(0.3))
            .px_3()
            .py_2();
        if table {
            base.flex()
                .flex_row()
                .items_center()
                .gap_3()
                .child(div().w_6().flex_none())
                .child(input)
                .children(self.column_cells([
                    Some(status.into_any_element()),
                    Some(priority.into_any_element()),
                    Some(assignees.into_any_element()),
                    Some(due.into_any_element()),
                    updated_shown.then(|| submit().into_any_element()),
                    None,
                    None,
                    None,
                    None,
                ]))
                .children(self.plugin_blanks(cx))
                .when(!updated_shown, |d| d.child(submit()))
        } else {
            base.flex()
                .flex_col()
                .gap_2()
                .child(row().gap_2().child(input).child(submit()))
                .child(
                    row()
                        .gap_1()
                        .flex_wrap()
                        .child(status)
                        .child(priority)
                        .child(assignees)
                        .child(due),
                )
        }
    }

    fn compose(
        &self,
        which: Compose,
        input: &Entity<TextareaState>,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme().clone();
        let line = crate::theme::strong_border(cx);
        let preview = self.previewing.contains(&which);
        let wide = self.shown_wide() == Some(which);
        let tab_line = if !preview && self.compose_focus == Some(which) {
            theme.ring
        } else {
            line
        };
        let key = match which {
            Compose::Description => "desc",
            Compose::Comment => "comment",
            Compose::Status => "status",
            Compose::Edit => "edit",
        };
        let tab = |name: &str, label: &'static str, active: bool, cx: &mut Context<Self>| {
            let on = name == "preview";
            div()
                .id(SharedString::from(format!("{key}-{name}")))
                .aria_selected(active)
                .relative()
                .mb(px(-1.))
                .px_3()
                .py_1()
                .rounded_t(feel::md())
                .border_1()
                .border_b_0()
                .text_sm()
                .font_weight(FontWeight::BOLD)
                .cursor_pointer()
                .when(active, |d| d.border_color(tab_line))
                .when(!active, |d| d.mb_0().border_color(transparent_black()))
                .tab_look(active, cx)
                .active(|s| s.opacity(0.6))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.set_preview(which, on, window, cx)
                }))
                .test_support()
        };
        let tabs = row()
            .items_end()
            .gap_1()
            .child(tab("write", say!("書く"), !preview, cx))
            .child(tab("preview", say!("プレビュー"), preview, cx))
            .child(
                div()
                    .id(SharedString::from(format!("{key}-hint")))
                    .ml_auto()
                    .min_w_0()
                    .pb_1()
                    .text_xs()
                    .text_right()
                    .text_color(theme.muted_foreground)
                    .when(self.viewport_width >= NARROW, |d| {
                        d.child(if which == Compose::Comment {
                            say!("Markdown が使えます（@ でメンション）")
                        } else {
                            say!("Markdown が使えます")
                        })
                    })
                    .test_support(),
            )
            .when(which.widens(), |d| {
                d.child(
                    div().pb_1().child(feel::gloss(
                        button(SharedString::from(format!("{key}-wide")))
                            .icon(app_icon(if wide { "minimize-2" } else { "maximize-2" }))
                            .ghost()
                            .small()
                            .tooltip(if wide {
                                say!("縮める")
                            } else {
                                say!("広げる")
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_wide_compose((!wide).then_some(which), window, cx)
                            })),
                    )),
                )
            });
        let preview_height = self
            .compose_seen
            .borrow()
            .get(&which)
            .copied()
            .unwrap_or(px(88.));
        let body: AnyElement = if preview {
            let value = input.read(cx).value().to_string();
            let panel = div()
                .id(SharedString::from(format!("{key}-preview-body")))
                .when(wide, |d| d.min_h_full())
                .when(!wide, |d| d.min_h(preview_height))
                .px_3()
                .py_2()
                .rounded(feel::md())
                .border_1()
                .border_color(line)
                .bg(theme.background)
                .text_sm();
            let shown = if value.trim().is_empty() {
                panel
                    .text_color(theme.muted_foreground)
                    .child(say!("プレビューするものがありません"))
                    .test_support()
                    .into_any_element()
            } else {
                panel
                    .child(
                        shows_images(
                            crate::md_copy::markdown(
                                SharedString::from(format!("{key}-preview-text")),
                                if matches!(which, Compose::Comment | Compose::Edit) {
                                    self.md_text(&self.md_mentions(&value))
                                } else {
                                    self.md_text(&value)
                                },
                            ),
                            self.inline_images(&value, cx),
                        )
                        .style(md_style())
                        .markdown_extensions(crate::mention_chip::extensions())
                        .on_link_click(crate::browser::task_link(self.panel.as_deref())),
                    )
                    .test_support()
                    .into_any_element()
            };
            if wide {
                div()
                    .id(SharedString::from(format!("{key}-preview-scroll")))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(shown)
                    .into_any_element()
            } else {
                shown
            }
        } else {
            let seen = self.compose_seen.clone();
            let floor = self
                .comment_edit_floor
                .filter(|_| which == Compose::Edit && !wide);
            div()
                .id(SharedString::from(format!("{key}-body")))
                .relative()
                .w_full()
                .when(wide, |d| d.flex_1().min_h_0())
                .when_some(floor, |d, floor| d.min_h(floor))
                .child(
                    Textarea::new(input)
                        .rounded_tl(px(0.))
                        .when(matches!(which, Compose::Comment | Compose::Edit), |t| {
                            let bots = self.bots.clone();
                            let main = self.main_bot.clone();
                            t.token(move |token, _, cx| {
                                crate::mention_chip::token(token, &bots, main.as_deref(), cx)
                            })
                        })
                        .when(wide, |t| t.h(relative(1.)))
                        .border_color(line)
                        .on_paste(self.paste_files_into(which, cx)),
                )
                .child(
                    canvas(
                        move |bounds, _, _| {
                            if !wide {
                                seen.borrow_mut().insert(which, bounds.size.height);
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .test_support()
                .into_any_element()
        };
        let grip = (!wide && !preview).then(|| {
            let dragging = self.compose_drag.is_some_and(|(w, _, _)| w == which);
            let group = SharedString::from(format!("{key}-grip"));
            div()
                .id(group.clone())
                .group(group.clone())
                .mt(px(-6.))
                .h(px(10.))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_row_resize()
                .child(
                    div()
                        .h(px(4.))
                        .w(px(if dragging { 56. } else { 40. }))
                        .rounded_full()
                        .bg(if dragging { theme.ring } else { line })
                        .group_hover(group, |s| s.bg(theme.ring).w(px(56.))),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.compose_input(which)
                            .update(cx, |s, cx| s.focus(window, cx));
                        if event.click_count >= 2 {
                            this.reset_compose_rows(which, cx);
                        } else {
                            this.start_compose_drag(which, event.position.y, cx);
                        }
                    }),
                )
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(say!("高さを変更")).build(window, cx)
                })
                .test_support()
        });
        let attach = row().child(self.attach_button(which, cx));
        col()
            .gap_2()
            .rounded(feel::md())
            .when(wide, |d| d.flex_1().min_h_0())
            .drops_files_into(which, cx)
            .child(
                div()
                    .flex()
                    .flex_col_reverse()
                    .when(wide, |d| d.flex_1().min_h_0())
                    .child(body)
                    .child(tabs),
            )
            .children(grip)
            .when(which != Compose::Edit, |d| d.child(attach))
    }

    fn paste_files_into(
        &self,
        which: Compose,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClipboardItem, &mut Window, &mut App) -> bool + 'static {
        let view = cx.entity().downgrade();
        move |item, window, cx| {
            let Some((paths, images)) = crate::ai_view::pasted_files(item) else {
                return false;
            };
            let incoming = if paths.is_empty() {
                crate::state::Incoming::Bytes(images)
            } else {
                crate::state::Incoming::Paths(paths)
            };
            view.update(cx, |this, cx| this.attach_into(which, incoming, window, cx))
                .is_ok()
        }
    }

    fn attach_button(&self, which: Compose, cx: &mut Context<Self>) -> impl IntoElement {
        let key = match which {
            Compose::Description => "desc",
            Compose::Comment => "comment",
            Compose::Status => "status",
            Compose::Edit => "edit",
        };
        feel::gloss(
            button(SharedString::from(format!("{key}-attach")))
                .icon(app_icon("paperclip"))
                .label(say!("ファイルを添付"))
                .tooltip(say!("貼り付けやドラッグ＆ドロップでも添付できます（{size} を超えるファイルは zip に圧縮）", size = view::format_bytes(malakt_core::MAX_ATTACHMENT_BYTES)))
                .framed(cx)
                .xsmall()
                .loading(self.attaching > 0)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.pick_files_into(which, window, cx)),
                ),
        )
    }

    fn render_attachments(&self, detail: &Detail, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let mut list = col().gap_1();
        for (ix, a) in detail.attachments.iter().enumerate() {
            let (open_id, save_id, delete_id) = (a.id.clone(), a.id.clone(), a.id.clone());
            list = list.child(
                row()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(a.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(view::format_bytes(a.size)),
                    )
                    .child(feel::gloss(
                        button(("att-open", ix))
                            .label(say!("開く"))
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.view_attachment(&open_id, window, cx);
                            })),
                    ))
                    .child(feel::gloss(
                        button(("att-save", ix))
                            .label(say!("保存"))
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.save_attachment(&save_id, window, cx);
                            })),
                    ))
                    .child(feel::gloss(
                        button(("att-del", ix))
                            .label(say!("削除"))
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.write(cx, |s| s.delete_attachment(&delete_id));
                            })),
                    )),
            );
        }
        col()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .child(section_title(say!("添付")))
                    .when(!detail.attachments.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(say!("{n} 件"; "file", n = detail.attachments.len())),
                        )
                    })
                    .child(div().flex_1())
                    .child(feel::gloss(
                        button("att-add")
                            .label(say!("ファイルを追加"))
                            .small()
                            .loading(self.attaching > 0)
                            .on_click(cx.listener(|this, _, window, cx| this.attach(window, cx))),
                    )),
            )
            .child(list)
    }

    fn render_comment(
        &self,
        ix: usize,
        c: &Comment,
        grouped: bool,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let (pin_id, delete_id, edit_id, link_id, pinned) = (
            c.id.clone(),
            c.id.clone(),
            c.id.clone(),
            c.id.clone(),
            c.pinned,
        );
        let focus = self
            .comment_focus
            .as_ref()
            .filter(|focus| focus.id == c.id)
            .map(|focus| focus.scroll.clone());
        let author = c
            .author_id
            .as_deref()
            .map_or("", |a| self.person_name(a))
            .to_owned();
        let editing = self.editing_comment.as_deref() == Some(c.id.as_str());
        let links = malakt_core::tasklink::find(&c.body);
        let mine = c.author_id.is_some()
            && c.author_id == self.self_id
            && c.actor.bot_id().is_none()
            && c.actor.machine_name().is_none();
        let (face, name) = match self.bot_speaker(("comment-bot", ix), &c.actor, COMMENT_FACE, cx) {
            Some((face, name)) => (
                face,
                name.children(
                    c.actor
                        .badge()
                        .map(|text| crate::history_view::badge(text, cx)),
                ),
            ),
            None => (
                match c.actor.machine_name() {
                    Some(_) => div()
                        .size(COMMENT_FACE)
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(theme.muted)
                        .text_color(theme.muted_foreground)
                        .child(app_icon(c.actor.machine_icon()).size(COMMENT_FACE * 0.6))
                        .into_any_element(),
                    None => avatar(&author, cx).size(COMMENT_FACE).into_any_element(),
                },
                row()
                    .gap_1()
                    .flex_none()
                    .when(!mine, |d| d.child(author))
                    .children(
                        c.actor
                            .machine_name()
                            .or_else(|| c.actor.badge())
                            .map(|text| crate::history_view::badge(text, cx)),
                    ),
            ),
        };
        let group = SharedString::from(format!("comment-group-{ix}"));
        let tool = |id: ElementId, icon: &str, tip: &'static str| {
            button(id)
                .icon(app_icon(icon))
                .ghost()
                .xsmall()
                .tooltip(tip)
        };
        let actions = row()
            .id(("comment-tools", ix))
            .flex_none()
            .p_0p5()
            .gap_0p5()
            .items_center()
            .rounded(px(8.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow_sm()
            .opacity(0.)
            .hover(|s| s.opacity(1.))
            .group_hover(group.clone(), |s| s.opacity(1.))
            .child(feel::gloss(
                tool(("comment-link", ix).into(), "link", say!("リンク")).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.copy_comment_link(&link_id, cx);
                    },
                )),
            ))
            .child(feel::gloss(
                tool(("edit-comment", ix).into(), "pen", say!("編集")).on_click(cx.listener(
                    move |this, _, window, cx| this.start_edit_comment(&edit_id, window, cx),
                )),
            ))
            .when(!c.is_completion_report(), |d| {
                d.child(feel::gloss(
                    tool(
                        ("pin", ix).into(),
                        if pinned { "pin-off" } else { "pin" },
                        if pinned {
                            say!("ピン留めを外す")
                        } else {
                            say!("ピン留め")
                        },
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let id = pin_id.clone();
                        this.act(Act::PinComment { id, on: !pinned }, cx);
                    })),
                ))
            })
            .child(feel::gloss(
                tool(("del-comment", ix).into(), "trash", say!("削除")).on_click(cx.listener(
                    move |this, _, _, cx| {
                        let id = delete_id.clone();
                        this.act(Act::DeleteComment { id }, cx);
                    },
                )),
            ))
            .test_support();
        let slot = row().h(px(0.)).flex_none();
        let (meta_tools, edge_tools) = match (editing, grouped) {
            (true, _) => (None, None),
            (false, false) => (Some(slot.items_center().child(actions)), None),
            (false, true) => (
                None,
                Some(
                    slot.items_start()
                        .relative()
                        .top(px(-14.))
                        .when(mine, |d| d.justify_start())
                        .when(!mine, |d| d.justify_end())
                        .child(actions),
                ),
            ),
        };
        let (tools_before, tools_after) = if mine {
            (meta_tools, None)
        } else {
            (None, meta_tools)
        };
        let meta = row()
            .gap_2()
            .items_center()
            .flex_wrap()
            .text_xs()
            .text_color(theme.muted_foreground)
            .when(mine, |d| d.justify_end())
            .children(tools_before)
            .child(div().text_sm().text_color(theme.foreground).child(name))
            .child(view::format_relative(c.created_at, now))
            .when(c.is_edited(), |d| d.child(say!("（編集済み）")))
            .children(tools_after);
        let corner = px(4.);
        let bubble = col()
            .id(("comment-bubble", ix))
            .min_w_0()
            .gap_1()
            .px_3()
            .py_2()
            .rounded(COMMENT_BUBBLE)
            .when(mine, |d| d.rounded_tr(corner).bg(theme.accent))
            .when(!mine, |d| {
                d.rounded_tl(corner).bg(theme.foreground.opacity(0.08))
            })
            .border_1()
            .border_color(transparent_black())
            .when(editing, |d| d.w_full().p_0().bg(transparent_black()))
            .when(focus.is_some(), |d| d.border_color(theme.primary))
            .when(editing, |d| d.child(self.render_comment_edit(ix, cx)))
            .when(!editing, |d| {
                let body = if links.is_empty() {
                    c.body.clone()
                } else {
                    malakt_core::tasklink::strip(&c.body)
                };
                let heights = self.comment_text_heights.clone();
                let measured = c.id.clone();
                d.child(
                    div()
                        .id(("comment-text", ix))
                        .relative()
                        .text_sm()
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    heights.borrow_mut().insert(measured, bounds.size.height);
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                        .when(!body.is_empty(), |d| {
                            d.child(
                                shows_images(
                                    crate::md_copy::markdown(
                                        ("comment-body", ix),
                                        self.md_text(&self.md_mentions(&body)),
                                    ),
                                    self.inline_images(&body, cx),
                                )
                                .style(md_style())
                                .markdown_extensions(crate::mention_chip::extensions())
                                .on_link_click(crate::browser::task_link(self.panel.as_deref())),
                            )
                        })
                        .test_support(),
                )
            })
            .children(
                links
                    .into_iter()
                    .enumerate()
                    .map(|(n, id)| self.task_card(("task-card", ix * 16 + n), id, cx)),
            )
            .children(c.agent_run.as_ref().and_then(|run| {
                crate::agent_chip::chip(
                    ("comment-agent-row", ix),
                    ("comment-agent", ix),
                    run,
                    true,
                    None,
                    cx,
                )
            }))
            .test_support();
        let said = col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .when(mine, |d| d.items_end())
            .when(!mine, |d| d.items_start())
            .when(!grouped, |d| d.child(meta))
            .child(
                row()
                    .w_full()
                    .when(mine, |d| d.flex_row_reverse())
                    .child(
                        row()
                            .id(("comment-lane", ix))
                            .relative()
                            .min_w_0()
                            .flex_basis(COMMENT_LANE_BASIS)
                            .flex_grow(if editing { 1. } else { 1. - COMMENT_LANE_ROOM })
                            .items_start()
                            .when(mine, |d| d.justify_end())
                            .child(
                                col()
                                    .flex_col_reverse()
                                    .min_w_0()
                                    .when(editing, |d| d.w_full())
                                    .child(
                                        bubble
                                            .max_w_full()
                                            .when(mine, |d| d.self_end())
                                            .when(!mine, |d| d.self_start()),
                                    )
                                    .children(edge_tools),
                            )
                            .test_support(),
                    )
                    .when(!editing, |d| {
                        d.child(div().flex_basis(px(0.)).flex_grow(COMMENT_LANE_ROOM))
                    }),
            );
        row()
            .group(group)
            .gap_2()
            .items_start()
            .when(mine, |d| d.flex_row_reverse())
            .when(grouped, |d| d.mt(px(-4.)))
            .child(
                div()
                    .size(COMMENT_FACE)
                    .flex_none()
                    .when(!grouped, |d| d.child(face)),
            )
            .child(said)
            .when_some(focus, |d, scroll| {
                d.relative().child(self.scroll_to_comment(scroll))
            })
            .id(("comment", ix))
            .test_support()
            .into_any_element()
    }

    fn render_comment_edit(&self, ix: usize, cx: &mut Context<Self>) -> Div {
        let wide = self.shown_wide() == Some(Compose::Edit);
        col()
            .gap_2()
            .when(wide, |d| d.flex_1().min_h_0())
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                if this.editing_comment.is_some() {
                    this.save_comment_edit(window, cx);
                }
            }))
            .child(
                div()
                    .id(("comment-edit-input", ix))
                    .flex()
                    .flex_col()
                    .when(wide, |d| d.flex_1().min_h_0())
                    .test_support()
                    .child(self.compose(Compose::Edit, &self.inputs.comment_edit, cx)),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(feel::gloss(
                        button(("comment-edit-save", ix))
                            .label(say!("保存"))
                            .tooltip(say!("Ctrl / ⌘ + Enter で保存、Esc でキャンセル"))
                            .primary()
                            .xsmall()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_comment_edit(window, cx)
                            })),
                    ))
                    .child(feel::gloss(
                        button(("comment-edit-cancel", ix))
                            .label(say!("キャンセル"))
                            .xsmall()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.cancel_comment_edit(window, cx)
                            })),
                    ))
                    .child(self.attach_button(Compose::Edit, cx)),
            )
    }

    fn scroll_to_comment(&self, pending: Rc<Cell<bool>>) -> impl IntoElement {
        let handle = self.detail_scroll.clone();
        canvas(
            move |bounds, window, _| {
                if !pending.get() {
                    return;
                }
                let view = handle.bounds();
                if view.size.height <= px(0.) {
                    window.refresh();
                    return;
                }
                pending.set(false);
                let offset = handle.offset();
                let max = handle.max_offset();
                let y = (offset.y - (bounds.top() - view.top()) + px(24.)).clamp(-max.y, px(0.));
                if y != offset.y {
                    handle.set_offset(point(offset.x, y));
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    fn task_card(&self, id: impl Into<ElementId>, task_id: &str, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let task = self
            .detail
            .as_ref()
            .and_then(|d| d.linked.iter().find(|t| t.id == task_id));
        let card = row()
            .id(id)
            .gap_2()
            .px_2()
            .py_1p5()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_sm();
        let card = match task {
            Some(task) => {
                let open = task.id.clone();
                card.cursor_pointer()
                    .hover(|s| s.border_color(theme.primary))
                    .sunk(theme.accent, cx)
                    .child(status_badge(task.status, cx).flex_none())
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::BOLD)
                                    .child(task.title.clone()),
                            )
                            .children(self.read_only_mark(
                                "task-card-read-only",
                                &task.id,
                                px(12.),
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(self.workspace_name(task.workspace_id.as_deref())),
                    )
                    .child(
                        app_icon("arrow-right")
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.open_panel(&open, window, cx)
                    }))
            }
            None => card
                .text_color(theme.muted_foreground)
                .child(app_icon("link").small())
                .child(say!("リンク先のタスクが見つかりません")),
        };
        div().child(card.test_support())
    }

    fn assignee_value(&self, task: &Todo, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let roles_on = self.detail.as_ref().is_none_or(|d| d.roles);
        let mut list = row().gap_x_3().gap_y_1().flex_wrap().min_w_0();
        if task.assignee_ids.is_empty() {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(say!("未割り当て")),
            );
        }
        for (i, person_id) in task.assignee_ids.iter().enumerate() {
            let roles = task.roles_of(person_id).unwrap_or_default();
            let done = task.is_done_by(person_id);
            let name = self.person_name(person_id);
            let check = div()
                .id(("p-done", i))
                .size_5()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .cursor_pointer()
                .when(done, |d| {
                    d.bg(theme.success)
                        .border_color(theme.success)
                        .text_color(theme.success_foreground)
                        .child(app_icon("check").size_3p5())
                })
                .when(!done, |d| {
                    d.bg(theme.background)
                        .border_color(theme.muted_foreground.opacity(0.6))
                        .hover(|s| s.border_color(theme.success))
                })
                .active(|s| s.opacity(0.7))
                .tooltip({
                    let text = if done {
                        say!("{name} さんの分を未完了に戻す", name)
                    } else {
                        say!("{name} さんの分を完了にする", name)
                    };
                    move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
                    }
                })
                .on_click(cx.listener({
                    let id = person_id.clone();
                    move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.toggle_assignee_done(&id, cx)
                    }
                }))
                .test_support();
            let badge = div()
                .id(("p-roles", i))
                .flex_none()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted)
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(theme.muted_foreground)
                .lit(theme.accent, cx)
                .tooltip({
                    let text = roles.labels();
                    move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
                    }
                })
                .child(
                    roles
                        .iter()
                        .map(Raci::code)
                        .collect::<Vec<_>>()
                        .join(say!("・"; "list")),
                )
                .test_support();
            list = list.child(
                row()
                    .min_w_0()
                    .gap_2()
                    .child(check)
                    .child(avatar(name, cx))
                    .child(div().min_w_0().text_sm().child(name.to_owned()))
                    .when(roles_on, |d| d.child(badge)),
            );
        }
        let value = div()
            .id("p-assignees")
            .px_2()
            .py_0p5()
            .min_h_6()
            .flex()
            .items_center()
            .rounded(feel::md())
            .cursor_pointer()
            .lit(theme.accent.opacity(0.4), cx)
            .when(self.assignee_picker, |d| d.bg(theme.accent.opacity(0.4)))
            .child(list)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.assignee_picker = !this.assignee_picker;
                cx.notify();
            }))
            .test_support();
        div().flex().min_w_0().max_w_full().child(value)
    }

    fn assignee_picker(&self, task: &Todo, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let roles_on = self.detail.as_ref().is_none_or(|d| d.roles);
        let mut list = col()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .bg(theme.background);
        let workspace = task.workspace_id.as_deref();
        let (here, others): (Vec<&Person>, Vec<&Person>) = self
            .people
            .iter()
            .partition(|p| task.assignee_ids.contains(&p.id) || self.person_is_in(p, workspace));
        let naming = self
            .person_naming
            .as_ref()
            .filter(|_| self.modal == Modal::None);
        for (i, p) in here.into_iter().enumerate() {
            let row_ix = task.assignee_ids.iter().position(|a| a == &p.id);
            let id = p.id.clone();
            let mut item = col()
                .when(i > 0, |d| d.border_t_1().border_color(theme.border))
                .child(
                    row()
                        .id(("p-as", i))
                        .gap_2()
                        .px_3()
                        .py_2()
                        .cursor_pointer()
                        .lit(theme.accent.opacity(0.4), cx)
                        .sunk(theme.accent, cx)
                        .child(
                            div()
                                .size_5()
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .border_1()
                                .when(row_ix.is_some(), |d| {
                                    d.bg(theme.primary)
                                        .border_color(theme.primary)
                                        .text_color(theme.primary_foreground)
                                        .child(app_icon("check").size_3p5())
                                })
                                .when(row_ix.is_none(), |d| d.border_color(theme.input)),
                        )
                        .child(avatar(&p.name, cx))
                        .map(|d| {
                            if naming == Some(&p.id) {
                                d.child(
                                    div()
                                        .id("p-as-name")
                                        .flex_1()
                                        .min_w_0()
                                        .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                                            this.save_person_name(window, cx)
                                        }))
                                        .on_click(|_, _, cx| cx.stop_propagation())
                                        .child(
                                            Input::new(&self.inputs.name)
                                                .id("person-input")
                                                .aria_label(say!("名前"))
                                                .text_sm()
                                                .bg(theme.background)
                                                .border_color(theme.ring)
                                                .px_2(),
                                        ),
                                )
                            } else {
                                d.child(div().min_w_0().truncate().text_sm().child(p.name.clone()))
                            }
                        })
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.toggle_assignee(&id, cx)
                        }))
                        .test_support(),
                );
            if let Some(row_ix) = row_ix.filter(|_| roles_on) {
                let roles = task.roles_of(&p.id).unwrap_or_default();
                let mut chips = row().flex_wrap().gap_1p5().pt_0p5().pr_3().pb_2().pl_10();
                for role in Raci::ALL {
                    let id = p.id.clone();
                    let on = roles.contains(role);
                    chips = chips.child(
                        row()
                            .id(("p-role", row_ix * 4 + role as usize))
                            .gap_1()
                            .px_2()
                            .py_1()
                            .rounded(feel::md())
                            .border_1()
                            .text_xs()
                            .cursor_pointer()
                            .when(on, |d| {
                                d.bg(theme.primary)
                                    .border_color(theme.primary)
                                    .text_color(theme.primary_foreground)
                            })
                            .when(!on, |d| {
                                d.bg(theme.background)
                                    .border_color(theme.border)
                                    .lit(theme.accent, cx)
                            })
                            .active(|s| s.opacity(0.7))
                            .child(div().font_weight(FontWeight::BOLD).child(role.code()))
                            .child(role.label())
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(role.hint())
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.toggle_role(&id, role, cx)
                            }))
                            .test_support(),
                    );
                }
                item = item.child(chips);
            }
            list = list.child(item);
        }
        let view = cx.entity().downgrade();
        let others: Vec<(Id, SharedString)> = others
            .into_iter()
            .map(|p| (p.id.clone(), p.name.clone().into()))
            .collect();
        col().gap_1().child(list).child(
            row().child(
                button("p-add-person")
                    .icon(app_icon("user-plus"))
                    .label(say!("担当者を登録"))
                    .ghost()
                    .small()
                    .pop_menu(move |menu, _, _| person_items(menu, &view, &others)),
            ),
        )
    }

    fn render_urls(&self, task: &Todo, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut urls = row()
            .id("task-urls")
            .w_full()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .rounded(feel::md())
            .drag_over::<ExternalText>(text_tint)
            .on_drop(cx.listener({
                let id = task.id.clone();
                move |this, text: &ExternalText, _, cx| {
                    this.drop_urls(Some(&id), text.text(), cx);
                }
            }));
        for (ix, url) in task.urls.iter().enumerate() {
            let shown = malakt_ai::link::shown(url);
            let (link, aux, tip, remove): (SharedString, SharedString, SharedString, String) = (
                url.clone().into(),
                url.clone().into(),
                url.clone().into(),
                url.clone(),
            );
            urls = urls.child(
                row()
                    .id(("task-url", ix))
                    .flex_none()
                    .max_w(px(320.))
                    .gap_1()
                    .items_center()
                    .pl_2()
                    .pr_0p5()
                    .py_0p5()
                    .rounded(feel::md())
                    .border_1()
                    .border_color(theme.border)
                    .text_sm()
                    .cursor_pointer()
                    .lit(theme.secondary_hover, cx)
                    .active(|s| s.opacity(0.7))
                    .child(app_icon(shown.icon).small().flex_none())
                    .child(div().min_w_0().truncate().child(shown.label))
                    .child(
                        remove_x(
                            ("task-url-remove", ix),
                            say!("URL を外す"),
                            cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.remove_url(&remove, cx);
                            }),
                            cx,
                        )
                        .text_color(theme.muted_foreground)
                        .test_support(),
                    )
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .on_drag(ExternalText(url.clone()), |text, _, window, cx| {
                        crate::url_drag::grab(text.text(), window, cx)
                    })
                    .on_click({
                        let open = crate::browser::task_link(Some(&task.id));
                        move |event, window, cx| open(&link, event, window, cx)
                    })
                    .on_aux_click({
                        let open = crate::browser::task_link(Some(&task.id));
                        move |event, window, cx| open(&aux, event, window, cx)
                    })
                    .test_support(),
            );
        }
        if let Some(detail) = self.detail.as_ref().filter(|d| d.task.id == task.id) {
            for (ix, artifact) in detail.artifacts.iter().enumerate() {
                let (link, remove) = (
                    malakt_core::artifact::url(&artifact.id),
                    artifact.id.clone(),
                );
                urls = urls.child(
                    row()
                        .id(("task-artifact", ix))
                        .flex_none()
                        .max_w(px(320.))
                        .gap_1()
                        .items_center()
                        .pl_2()
                        .pr_0p5()
                        .py_0p5()
                        .rounded(feel::md())
                        .border_1()
                        .border_color(theme.border)
                        .text_sm()
                        .cursor_pointer()
                        .lit(theme.secondary_hover, cx)
                        .active(|s| s.opacity(0.7))
                        .child(app_icon(crate::artifact_chip::ICON).small().flex_none())
                        .child(div().min_w_0().truncate().child(artifact.title.clone()))
                        .child(
                            remove_x(
                                ("task-artifact-remove", ix),
                                say!("アーティファクトを削除"),
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.write(cx, |s| s.delete_artifact(&remove));
                                }),
                                cx,
                            )
                            .text_color(theme.muted_foreground)
                            .test_support(),
                        )
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(say!(
                                "アーティファクトを開く"
                            ))
                            .build(window, cx)
                        })
                        .on_click(move |_, window, cx| crate::browser::open(&link, window, cx))
                        .test_support(),
                );
            }
        }
        let urls = if self.editing == Some(Editing::Url) {
            urls.child(
                div()
                    .w(px(320.))
                    .max_w_full()
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                        this.save_url(window, cx);
                    }))
                    .child(
                        Input::new(&self.inputs.url)
                            .id("url-input")
                            .aria_label("URL")
                            .small()
                            .bg(theme.background)
                            .border_color(theme.ring),
                    ),
            )
        } else {
            urls.child(feel::gloss(
                button("url-add")
                    .icon(app_icon("link"))
                    .ghost()
                    .xsmall()
                    .tooltip(say!("URL を追加"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_editing(Editing::Url, window, cx)
                    })),
            ))
        };
        urls.test_support()
    }

    fn property(&self, label: &'static str, cx: &App) -> Div {
        row().gap_2().child(self.property_label(label, cx))
    }

    fn tall_property(&self, label: &'static str, cx: &App) -> Div {
        row()
            .gap_2()
            .items_start()
            .child(self.property_label(label, cx))
    }

    fn property_label(&self, label: &'static str, cx: &App) -> impl IntoElement {
        self.property_box(label, cx).h_6().test_support()
    }

    fn property_box(&self, label: &'static str, cx: &App) -> Stateful<Div> {
        div()
            .id(SharedString::from(format!("property-{label}")))
            .w(px(96.))
            .flex_none()
            .flex()
            .items_center()
            .text_sm()
            .font_weight(FontWeight::BOLD)
            .text_color(cx.theme().muted_foreground)
            .child(label)
    }

    fn chip_high_property(&self, label: &'static str, cx: &App) -> Div {
        row().gap_2().items_start().child(
            self.property_box(label, cx)
                .py_0p5()
                .border_y_1()
                .border_color(gpui_kit::transparent_black())
                .test_support(),
        )
    }

    fn render_detail_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let in_pane = self.task_pane;
        let beside_browser = self.beside_browser;
        let splits = !self.bots_window
            && !self.beside_browser
            && !self
                .parent
                .as_ref()
                .and_then(|p| p.upgrade())
                .is_some_and(|p| p.read(cx).bots_window);
        button("detail-menu")
            .icon(app_icon("ellipsis"))
            .tooltip(say!("メニュー"))
            .framed(cx)
            .small()
            .pop_menu_at(Anchor::TopRight, move |mut menu, _, _| {
                let item = |label: &'static str,
                                icon: &str,
                                run: fn(&mut MainView, &mut Window, &mut Context<MainView>)| {
                        let view = view.clone();
                        PopupMenuItem::new(label)
                            .icon(app_icon(icon))
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| run(this, window, cx));
                            })
                    };
                if splits {
                    menu = menu
                        .item(item(
                            say!("右に分割して出す"),
                            "columns-2",
                            |this, window, cx| {
                                this.task_to_pane(Some(malakt_core::panes::Dir::Right), window, cx)
                            },
                        ))
                        .item(item(
                            say!("下に分割して出す"),
                            "rows-2",
                            |this, window, cx| {
                                this.task_to_pane(Some(malakt_core::panes::Dir::Down), window, cx)
                            },
                        ));
                    if !in_pane {
                        menu = menu.item(item(
                            say!("タブで出す"),
                            "panels-top-left",
                            |this, window, cx| this.task_to_pane(None, window, cx),
                        ));
                    }
                }
                menu = menu.item(item(
                    say!("別のウィンドウに出す"),
                    "picture-in-picture-2",
                    |this, window, cx| this.task_to_window(window, cx),
                ));
                if in_pane && !beside_browser {
                    menu = menu.item(item(say!("一覧に戻す"), "list-todo", |this, _, cx| {
                        this.task_pane = false;
                        cx.notify();
                    }));
                }
                menu
            })
            .into_any_element()
    }

    fn render_task_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let panel = self.render_panel(None, cx);
        bot_pane_frame(cx)
            .relative()
            .text_color(theme.foreground)
            .map(|d| match panel {
                Some(panel) => d.child(panel),
                None => d.items_center().justify_center().child(
                    div()
                        .id("task-pane-missing")
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(say!("タスクが見つかりません"))
                        .test_support(),
                ),
            })
            .into_any_element()
    }

    fn render_panel_motion(
        &mut self,
        width: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(panel) = self.render_panel(width, cx) {
            if !self.motion {
                return Some(panel.into_any_element());
            }
            return Some(
                panel
                    .with_animation("panel-in", appear(PANEL_MOTION_MS), panel_shift)
                    .into_any_element(),
            );
        }
        let (at, last) = self.panel_closing.take()?;
        let progress = self.motion_now.saturating_duration_since(at).as_millis() as f32
            / PANEL_MOTION_MS as f32;
        if !self.motion || progress >= 1. {
            return None;
        }
        window.request_animation_frame();
        let editing = self.editing.take();
        self.detail = Some(last);
        let panel = self.render_panel(width, cx);
        if let Some(last) = self.detail.take() {
            self.panel_closing = Some((at, last));
        }
        self.editing = editing;
        Some(
            panel_shift(panel?, 1. - ease_out_quint()(progress))
                .id("panel-closing")
                .child(div().absolute().inset_0().occlude())
                .test_support()
                .into_any_element(),
        )
    }

    fn render_panel(&self, width: Option<Pixels>, cx: &mut Context<Self>) -> Option<Div> {
        let sheet = width.is_none();
        let in_pane = self.task_pane;
        let detail = self.detail.as_ref()?;
        let theme = cx.theme().clone();
        let task = &detail.task;
        let now = malakt_core::now_ms();
        let open = task.status.is_open();

        let title = if self.editing == Some(Editing::Title) {
            div()
                .mx(px(-8.))
                .text_xl()
                .font_weight(FontWeight::BOLD)
                .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    if this.editing == Some(Editing::Title) {
                        this.save_title(window, cx);
                        cx.notify();
                    }
                }))
                .child(
                    Input::new(&self.inputs.title)
                        .id("title-input")
                        .aria_label(say!("タイトル"))
                        .text_xl()
                        .bg(theme.background)
                        .border_color(theme.ring)
                        .px_2(),
                )
        } else {
            div().child(
                div()
                    .id("detail-title")
                    .mx(px(-8.))
                    .px_2()
                    .py_1()
                    .rounded(feel::md())
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .when(!open, |d| d.text_color(theme.muted_foreground))
                    .cursor_pointer()
                    .lit(theme.muted, cx)
                    .child(
                        row()
                            .items_start()
                            .gap_2()
                            .child(div().min_w_0().child(task.title.clone()))
                            .children(
                                self.read_only_mark("detail-read-only", &task.id, px(16.), cx)
                                    .map(|mark| div().flex_none().mt(px(6.)).child(mark)),
                            ),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.start_editing(Editing::Title, window, cx)
                    }))
                    .test_support(),
            )
        };

        let ai_state = {
            let session = self.ai_session.read(cx);
            if session.is_tracking(&task.id) {
                None
            } else if let Some(note) = session.track_notes.get(&task.id) {
                let detail = note.clone();
                let id = task.id.clone();
                Some(
                    row()
                        .gap_1()
                        .items_center()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(
                            row()
                                .id("ai-track-note")
                                .gap_2()
                                .items_center()
                                .child(app_icon("bot").small().flex_none())
                                .child(crate::ai::arrange_note_label(note))
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(detail.clone())
                                        .build(window, cx)
                                })
                                .test_support(),
                        )
                        .child(feel::gloss(
                            button("ai-track-retry")
                                .icon(app_icon("refresh-cw"))
                                .ghost()
                                .small()
                                .tooltip(say!("もう一度更新する"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.ai_session.update(cx, |s, cx| s.retry_track(&id, cx));
                                })),
                        ))
                        .into_any_element(),
                )
            } else if session.is_arranging(&task.id) {
                Some(
                    row()
                        .id("ai-working")
                        .gap_2()
                        .items_center()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(Spinner::new().small())
                        .child(crate::shimmer::shimmer(say!("AI が整えています"), cx))
                        .test_support()
                        .into_any_element(),
                )
            } else {
                session.arrange_notes.get(&task.id).map(|note| {
                    let detail = note.clone();
                    let id = task.id.clone();
                    row()
                        .gap_1()
                        .items_center()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(
                            row()
                                .id("ai-note")
                                .gap_2()
                                .items_center()
                                .child(app_icon("bot").small().flex_none())
                                .child(crate::ai::arrange_note_label(note))
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(detail.clone())
                                        .build(window, cx)
                                })
                                .test_support(),
                        )
                        .child(feel::gloss(
                            button("ai-note-retry")
                                .icon(app_icon("refresh-cw"))
                                .ghost()
                                .small()
                                .tooltip(say!("もう一度整える"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.ai_session.update(cx, |s, cx| s.retry_arrange(&id, cx));
                                })),
                        ))
                        .into_any_element()
                })
            }
        };

        let title_tools = row()
            .flex_none()
            .gap_1()
            .pt_2()
            .child(feel::gloss(
                button("ai-task-chat")
                    .icon(app_icon("bot"))
                    .framed(cx)
                    .small()
                    .tooltip(say!("このタスクについて AI と話す"))
                    .on_click(cx.listener({
                        let id = task.id.clone();
                        move |this, _, window, cx| {
                            this.chat_about_task(&id, window, cx);
                        }
                    })),
            ))
            .child(feel::gloss(
                button("task-terminal")
                    .icon(app_icon("terminal"))
                    .framed(cx)
                    .small()
                    .tooltip(say!("このタスクでターミナルを開く"))
                    .on_click(cx.listener({
                        let id = task.id.clone();
                        move |this, _, window, cx| {
                            this.open_task_terminal(&id, window, cx);
                        }
                    })),
            ));

        let (ai_log_toggle, ai_log_runs) = {
            let session = self.ai_session.read(cx);
            let runs = session.runs_for(&task.id);
            let now = malakt_core::now_ms();
            let open = self.ai_log_open;
            let toggle = (!runs.is_empty()).then(|| {
                row()
                    .id("ai-log")
                    .gap_1()
                    .items_center()
                    .px_1()
                    .rounded(feel::md())
                    .cursor_pointer()
                    .lit(theme.muted, cx)
                    .child(say!("AI の記録 {n}", n = runs.len()))
                    .child(
                        app_icon(if open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        })
                        .small(),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.ai_log_open = !this.ai_log_open;
                        cx.notify();
                    }))
                    .test_support()
            });
            let listed = (open && !runs.is_empty()).then(|| {
                let mut log = col().gap_1();
                for (ix, run) in runs.into_iter().enumerate() {
                    log = log.child(
                        col()
                            .id(("ai-log-run", ix))
                            .gap_1()
                            .child(
                                row()
                                    .gap_2()
                                    .px_3()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(run.kind.titled(&[]))
                                    .child(malakt_core::view::format_relative(run.at, now)),
                            )
                            .child(crate::ai_view::run_details(run, &theme, cx))
                            .test_support(),
                    );
                }
                log
            });
            (toggle, listed)
        };

        let status_actions =
            {
                let id = task.id.clone();
                let mut actions = row().gap_2().flex_wrap();
                let set = |label: &'static str, key: &'static str, status: Status| {
                    let id = id.clone();
                    let button = status_look(
                        button(key).icon(app_icon(status_icon(status))).label(label),
                        status,
                        cx,
                    );
                    feel::gloss(button.on_click(
                        cx.listener(move |this, _, _, cx| this.set_status(&id, status, cx)),
                    ))
                };
                let note = task.complete_note(self.self_id.as_deref());
                if open {
                    match note {
                        Some(malakt_core::CompleteNote::MineDone(_)) => {}
                        Some(malakt_core::CompleteNote::Mine(_)) => {
                            actions = actions.child(set(
                                say!("自分の分を完了にする"),
                                "to-completed",
                                Status::Completed,
                            ))
                        }
                        _ => {
                            actions = actions.child(set(
                                say!("完了にする"),
                                "to-completed",
                                Status::Completed,
                            ))
                        }
                    }
                    actions =
                        actions.child(set(say!("中止にする"), "to-cancelled", Status::Cancelled));
                } else {
                    actions = actions.child(set(
                        say!("再開する"; "reopen"),
                        "to-reopen",
                        Status::NeedsAction,
                    ));
                }
                let id = task.id.clone();
                let hint = if open {
                    self.complete_note_text()
                } else {
                    self.reopen_note_text().map(str::to_owned)
                };
                actions
                    .child(feel::gloss(
                        button("status-with-comment")
                            .icon(app_icon("message-square-plus"))
                            .framed(cx)
                            .tooltip(say!("コメントを付けて状態を変更"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.ask_status(&id, window, cx)
                            })),
                    ))
                    .when_some(hint, |d, hint| {
                        d.child(
                            div()
                                .id("status-note")
                                .w_full()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(hint)
                                .test_support(),
                        )
                    })
            };

        let pinned: Vec<_> = detail.comments.iter().filter(|c| c.pinned).collect();
        let description_wide = self.shown_wide() == Some(Compose::Description);
        let description = if self.editing == Some(Editing::Description) {
            col()
                .gap_2()
                .when(description_wide, |d| d.flex_1().min_h_0())
                .child(self.compose(Compose::Description, &self.inputs.description, cx))
                .child(
                    row()
                        .gap_2()
                        .child(feel::gloss(
                            button("desc-save")
                                .label(say!("保存"))
                                .tooltip(say!("Ctrl / ⌘ + Enter で保存、Esc でキャンセル"))
                                .primary()
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_description(window, cx)
                                })),
                        ))
                        .child(feel::gloss(
                            button("desc-cancel")
                                .label(say!("キャンセル"))
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.editing = None;
                                    cx.notify();
                                })),
                        )),
                )
        } else if task.description.is_empty() {
            div().child(
                div()
                    .id("detail-description")
                    .cursor_pointer()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(say!("説明を追加…"))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.start_editing(Editing::Description, window, cx)
                    }))
                    .test_support(),
            )
        } else {
            col()
                .gap_1()
                .child(
                    div()
                        .id("detail-description")
                        .relative()
                        .mx(px(-8.))
                        .px_2()
                        .py_1()
                        .rounded(feel::md())
                        .cursor_text()
                        .text_sm()
                        .lit(theme.secondary_hover, cx)
                        .child(
                            shows_images(
                                crate::md_copy::copies_source(TextView::new(
                                    &self.description_view,
                                )),
                                self.inline_images(&task.description, cx),
                            )
                            .style(md_style())
                            .markdown_extensions(crate::artifact_chip::extensions())
                            .on_link_click(crate::browser::task_link(self.panel.as_deref())),
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            if this.description_selected(cx) {
                                return;
                            }
                            this.start_editing(Editing::Description, window, cx)
                        }))
                        .test_support(),
                )
                .child(
                    row()
                        .relative()
                        .gap_1()
                        .child(feel::gloss(
                            button("desc-edit")
                                .label(say!("編集"))
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.start_editing(Editing::Description, window, cx)
                                })),
                        ))
                        .child(feel::gloss(
                            button("desc-quote")
                                .label(say!("選択範囲にコメント"))
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.quote_selection(window, cx)
                                })),
                        ))
                        .keep_text_selection("desc-actions-keep-selection"),
                )
        };

        let done = detail
            .subtasks
            .iter()
            .filter(|t| !t.status.is_open())
            .count();
        let mut subtasks = col().gap_1();
        for (ix, sub) in detail.subtasks.iter().enumerate() {
            let id = sub.id.clone();
            subtasks = subtasks.child(
                row()
                    .id(("subtask", ix))
                    .gap_2()
                    .cursor_pointer()
                    .text_sm()
                    .child(status_badge(sub.status, cx))
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(div().min_w_0().truncate().child(sub.title.clone()))
                            .children(self.read_only_mark(
                                ("subtask-read-only", ix),
                                &sub.id,
                                px(12.),
                                cx,
                            )),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.open_panel(&id, window, cx)
                    }))
                    .test_support(),
            );
        }

        let pill = || {
            div()
                .flex()
                .max_w_full()
                .rounded(feel::md())
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
        };
        let named = |name: &'static str, value: Div| {
            row()
                .gap_1p5()
                .text_sm()
                .child(div().text_color(theme.muted_foreground).child(name))
                .child(value)
        };
        let status_chip = pill().child(self.status_chip("p-status", &task.id, task.status, cx));
        let current_priority = Prio::of(task.priority);
        let prio_chip = pill().child(self.value_menu(
            "p-prio",
            named(say!("優先度"), priority_label(current_priority, cx)),
            Self::priority_options(current_priority),
            |this, value, cx| {
                this.act_on_open(cx, |id| Act::Priority { id, value });
            },
            cx,
        ));
        let due_shown = match task.due.as_deref() {
            Some(value) => div().text_sm().child(view::format_date(value, &self.today)),
            None => named(say!("期限"), div().child("—")),
        };
        let due_chip = pill().child(self.date_trigger(
            "due-value",
            crate::date_pick::DateTarget::Task {
                id: task.id.clone(),
                which: When::Due,
                list: false,
            },
            due_shown,
            cx,
        ));
        let assignee_chip = pill().child(self.assignee_value(task, cx));
        let workspace_chip = pill().child(
            button("chip-workspace")
                .ghost()
                .small()
                .max_w_full()
                .tooltip(say!("移動"))
                .child(
                    div()
                        .max_w(px(200.))
                        .truncate()
                        .text_sm()
                        .child(self.workspace_name(task.workspace_id.as_deref())),
                )
                .on_click(cx.listener({
                    let id = task.id.clone();
                    move |this, _, _, cx| {
                        this.modal = Modal::MoveTasks(vec![id.clone()]);
                        cx.notify();
                    }
                })),
        );
        let main_fields = col()
            .gap_1()
            .child(
                row()
                    .id("detail-chips")
                    .gap_1p5()
                    .flex_wrap()
                    .items_center()
                    .child(status_chip)
                    .child(prio_chip)
                    .child(due_chip)
                    .child(assignee_chip)
                    .child(workspace_chip)
                    .test_support(),
            )
            .when(self.assignee_picker, |d| {
                d.child(self.assignee_picker(task, cx))
            });

        let start = self.when_property(task, When::Start, cx);
        let mut percent = row().gap_1p5().flex_wrap().items_center().child(
            row()
                .flex_none()
                .gap_2()
                .mr_1()
                .items_center()
                .text_sm()
                .child(percent_bar(task.percent, px(64.), cx))
                .child(format!("{}%", task.percent)),
        );
        for (i, value) in [0u8, 25, 50, 75, 100].into_iter().enumerate() {
            percent = percent.child(
                chip(
                    ("p-percent", i),
                    format!("{value}%"),
                    task.percent == value,
                    cx,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.act_on_open(cx, |id| Act::Percent { id, value });
                }))
                .test_support(),
            );
        }

        if self.ai_session.read(cx).is_tracking(&task.id) {
            percent = percent.child(
                div()
                    .id("ai-tracking")
                    .flex_none()
                    .px_1()
                    .child(Spinner::new().small())
                    .tooltip(|window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(say!("AI がコメントから更新中"))
                            .build(window, cx)
                    })
                    .test_support(),
            );
        } else if let Some(tracked) = self.ai_session.read(cx).tracked_for(task) {
            let id = task.id.clone();
            percent = percent.child(feel::gloss(
                button("ai-tracked-undo")
                    .icon(app_icon("undo-2"))
                    .ghost()
                    .small()
                    .tooltip(say!("AI の更新（{tracked}）を元に戻す", tracked))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.modal = Modal::ConfirmTrackUndo(id.clone());
                        cx.notify();
                    })),
            ));
        }

        let mut categories = row().flex_1().min_w_0().gap_1p5().flex_wrap();
        for (i, c) in task.categories.iter().enumerate() {
            let value = c.clone();
            categories = categories.child(
                row()
                    .id(("p-cat", i))
                    .flex_none()
                    .max_w_full()
                    .gap_0p5()
                    .rounded_full()
                    .bg(theme.secondary)
                    .py_0p5()
                    .pr_0p5()
                    .pl_2p5()
                    .text_sm()
                    .text_color(theme.secondary_foreground)
                    .child(div().min_w_0().truncate().child(c.clone()))
                    .child(
                        remove_x(
                            ("p-cat-remove", i),
                            say!("ラベル「{label}」を外す", label = c),
                            cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.remove_category(&value, cx)
                            }),
                            cx,
                        )
                        .test_support(),
                    )
                    .test_support(),
            );
        }
        categories = categories.child(
            Input::new(&self.inputs.category)
                .id("category-input")
                .aria_label(say!("ラベル"))
                .small()
                .w(px(168.))
                .max_w_full(),
        );

        let parent = match &detail.parent {
            Some(parent) => {
                let id = parent.id.clone();
                row()
                    .gap_2()
                    .child(div().text_sm().truncate().child(parent.title.clone()))
                    .children(self.read_only_mark("parent-read-only", &id, px(12.), cx))
                    .child(feel::gloss(
                        button("parent-open").label(say!("開く")).xsmall().on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.open_panel(&id, window, cx)
                            }),
                        ),
                    ))
                    .child(feel::gloss(
                        button("parent-clear")
                            .label(say!("外す"))
                            .ghost()
                            .xsmall()
                            .on_click(
                                cx.listener(|this, _, window, cx| this.clear_parent(window, cx)),
                            ),
                    ))
            }
            None => div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(say!("なし")),
        };

        let workspace = {
            let id = task.id.clone();
            let link_id = task.id.clone();
            let shared = !task.linked_workspace_ids.is_empty();
            let mut places = col().flex_1().min_w_0().gap_1().child(
                row()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .id("task-workspace-name")
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(self.workspace_name(task.workspace_id.as_deref()))
                            .test_support(),
                    )
                    .child(feel::gloss(
                        button("move-task")
                            .label(say!("移動"))
                            .xsmall()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.modal = Modal::MoveTasks(vec![id.clone()]);
                                cx.notify();
                            })),
                    ))
                    .when_some(task.workspace_id.clone().filter(|_| shared), |d, home| {
                        let task_id = task.id.clone();
                        d.child(feel::gloss(
                            button("unlink-home")
                                .label(say!("外す"))
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.unlink_task_from(&task_id, &home, cx)
                                })),
                        ))
                    }),
            );
            for (ix, linked) in task.linked_workspace_ids.iter().enumerate() {
                let (task_id, linked_id) = (task.id.clone(), linked.clone());
                places = places.child(
                    row()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .child(self.workspace_name(Some(linked))),
                        )
                        .child(feel::gloss(
                            button(("unlink", ix))
                                .label(say!("外す"))
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.unlink_task_from(&task_id, &linked_id, cx)
                                })),
                        )),
                );
            }
            places.when(task.workspace_id.is_some(), |d| {
                d.child(
                    row().child(feel::gloss(
                        button("link-add")
                            .label(say!("ほかのワークスペースと同期"))
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.modal = Modal::LinkTask(link_id.clone());
                                cx.notify();
                            })),
                    )),
                )
            })
        };

        let unresolved = detail
            .comments
            .iter()
            .filter(|c| c.is_thread_root() && c.resolved_at.is_none())
            .count();
        let mut comments = col().gap_2();
        let events = self.timeline_events(detail, cx);
        let mut events = events.iter().enumerate().peekable();
        let mut said: Option<&Comment> = None;
        for (ix, c) in detail.comments.iter().enumerate() {
            if c.reply_to.is_some() || c.is_completion_report() {
                continue;
            }
            while let Some((n, event)) = events.next_if(|(_, e)| e.at <= c.created_at) {
                comments = comments.child(self.render_event(n, event, now, cx));
                said = None;
            }
            if !c.is_thread_root() {
                let grouped = said.is_some_and(|prev| view::comment_follows(prev, c));
                comments = comments.child(self.render_comment(ix, c, grouped, now, cx));
                said = Some(c);
                continue;
            }
            said = None;
            let resolved = c.resolved_at.is_some();
            let open = !resolved || self.expanded_threads.contains(&c.id);
            let (toggle_id, resolve_id, reply_id) = (c.id.clone(), c.id.clone(), c.id.clone());
            let mut thread =
                col()
                    .gap_1()
                    .p_2()
                    .border_1()
                    .border_color(theme.border)
                    .rounded(feel::md())
                    .child(
                        row()
                            .gap_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(if resolved {
                                say!("レビュー（解決済み）")
                            } else {
                                say!("レビュー")
                            })
                            .when(!open, |d| {
                                d.child(
                                    div().flex_1().min_w_0().truncate().child(
                                        c.body.lines().next().unwrap_or_default().to_owned(),
                                    ),
                                )
                            })
                            .when(open, |d| d.child(div().flex_1()))
                            .when(resolved, |d| {
                                d.child(feel::gloss(
                                    button(("thread-toggle", ix))
                                        .label(if open {
                                            say!("折りたたむ")
                                        } else {
                                            say!("開く")
                                        })
                                        .ghost()
                                        .xsmall()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_thread(&toggle_id, cx)
                                        })),
                                ))
                            })
                            .child(feel::gloss(
                                button(("thread-resolve", ix))
                                    .label(if resolved {
                                        say!("再開する"; "reopen")
                                    } else {
                                        say!("解決済みにする")
                                    })
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_thread_resolved(&resolve_id, !resolved, cx)
                                    })),
                            )),
                    );
            if open {
                if let Some(anchor) = &c.anchor {
                    let found = task.description.contains(anchor.exact.as_str());
                    thread = thread.child(
                        col()
                            .pl_2()
                            .border_l_2()
                            .border_color(theme.border)
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(anchor.exact.clone())
                            .when(!found, |d| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .child(say!("（説明のこの部分は書き換えられました）")),
                                )
                            }),
                    );
                }
                thread = thread.child(self.render_comment(ix, c, false, now, cx));
                let mut replies = col().gap_1().pl_4();
                let mut prev = c;
                for (reply_ix, reply) in detail.comments.iter().enumerate() {
                    if reply.reply_to.as_deref() == Some(c.id.as_str()) {
                        let grouped = view::comment_follows(prev, reply);
                        replies =
                            replies.child(self.render_comment(reply_ix, reply, grouped, now, cx));
                        prev = reply;
                    }
                }
                thread = thread.child(replies).child(
                    row().child(feel::gloss(
                        button(("thread-reply", ix))
                            .label(say!("返信"))
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_reply(&reply_id, window, cx)
                            })),
                    )),
                );
            }
            comments = comments.child(thread);
        }
        for (n, event) in events {
            comments = comments.child(self.render_event(n, event, now, cx));
        }
        for (i, (bot_id, name)) in self
            .ai_session
            .read(cx)
            .answering(&task.id)
            .into_iter()
            .enumerate()
        {
            let face = match self.bots.iter().find(|b| b.id == bot_id) {
                Some(bot) => {
                    crate::bot_look::face(("bot-answering-look", i), bot, COMMENT_FACE, true, cx)
                }
                None => Spinner::new().small().into_any_element(),
            };
            comments = comments.child(
                row()
                    .id(("bot-answering", i))
                    .gap_2()
                    .items_start()
                    .child(
                        div()
                            .id(("bot-answering-face", i))
                            .size(COMMENT_FACE)
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(face)
                            .test_support(),
                    )
                    .child(
                        col()
                            .min_w_0()
                            .gap_1()
                            .items_start()
                            .child(
                                self.bot_name_tag(("bot-answering", i), bot_id, name.to_owned())
                                    .text_sm(),
                            )
                            .child(
                                div()
                                    .id(("bot-answering-bubble", i))
                                    .px_3()
                                    .py_2()
                                    .rounded(COMMENT_BUBBLE)
                                    .rounded_tl(px(4.))
                                    .overflow_hidden()
                                    .bg(theme.foreground.opacity(0.08))
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(crate::shimmer::shimmer(say!("答えを書いています"), cx))
                                    .test_support(),
                            ),
                    ),
            );
        }
        let report_items: Vec<AnyElement> = detail
            .comments
            .iter()
            .enumerate()
            .filter(|(_, c)| c.is_completion_report())
            .map(|(ix, c)| self.render_comment(ix, c, false, now, cx))
            .collect();
        let report_items_empty = report_items.is_empty();

        let composing: Option<SharedString> = match (&self.comment_mode, &self.pending_anchor) {
            (CommentMode::Reply(_), _) => Some(say!("スレッドに返信します").into()),
            (CommentMode::New, Some(anchor)) => Some(
                say!(
                    "「{text}」にレビューコメントを付けます",
                    text = anchor.exact
                )
                .into(),
            ),
            (CommentMode::New, None) => None,
            (CommentMode::Report, _) => Some(say!("完了報告を書く").into()),
        };
        let is_new = self.comment_mode == CommentMode::New;
        let reporting = self.comment_mode == CommentMode::Report;
        let comment_empty = self.inputs.comment.read(cx).value().trim().is_empty();
        let comment_actions = self.comment_actions(cx);
        let comment_notes: Vec<String> =
            if is_new && self.pending_anchor.is_none() && task.status.is_open() {
                std::iter::once(malakt_words::tell(crate::state::REPORT_HINT).to_owned())
                    .chain(self.complete_note_text())
                    .collect()
            } else {
                Vec::new()
            };
        let mut mention_row = row().gap_1().flex_wrap();
        let mentions = self.mention_candidates(cx);
        let mention_active = self.mention_active.min(mentions.len().saturating_sub(1));
        for (i, pick) in mentions.into_iter().enumerate() {
            let active = i == mention_active;
            let label = format!("@{}", pick.name());
            let face = match &pick {
                crate::state::MentionPick::Bot(bot) => {
                    crate::bot_look::face(("mention-look", i), bot, MENTION_FACE, false, cx)
                }
                crate::state::MentionPick::Person(person) => avatar(&person.name, cx)
                    .size(MENTION_FACE)
                    .into_any_element(),
            };
            let star = match &pick {
                crate::state::MentionPick::Bot(bot) => self.main_bot_star(
                    ("mention", i),
                    &bot.id,
                    active.then_some(theme.primary_foreground),
                ),
                crate::state::MentionPick::Person(_) => None,
            };
            let shown = chip_frame(("mention", i), active, cx)
                .flex()
                .items_center()
                .gap_1()
                .pl_1()
                .child(
                    div()
                        .id(("mention-face", i))
                        .flex_none()
                        .rounded_full()
                        .when(active, |d| {
                            d.bg(theme.background).text_color(theme.foreground)
                        })
                        .test_support()
                        .child(face),
                )
                .child(label)
                .children(star);
            mention_row = mention_row.child(
                shown
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.complete_mention(&pick, window, cx)
                    }))
                    .test_support(),
            );
        }

        let (description_here, description_wide) = if description_wide {
            (None, Some(description))
        } else {
            (Some(description), None)
        };
        let comment_wide = self.shown_wide() == Some(Compose::Comment);
        let composer = col()
            .gap_2()
            .when(comment_wide, |d| d.flex_1().min_h_0())
            .when_some(composing, |d, text| {
                d.child(
                    row()
                        .gap_2()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(div().flex_1().min_w_0().truncate().child(text))
                        .child(feel::gloss(
                            button("comment-cancel")
                                .label(say!("キャンセル"))
                                .ghost()
                                .xsmall()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.cancel_comment_mode(window, cx)
                                })),
                        )),
                )
            })
            .child(
                div()
                    .mention_keys(cx)
                    .relative()
                    .when(comment_wide, |d| d.flex_1().min_h_0().flex().flex_col())
                    .child(self.scroll_to_comment(self.reveal_composer.clone()))
                    .when(reporting, |d| {
                        d.p_2()
                            .rounded(feel::md())
                            .border_2()
                            .border_color(theme.success.opacity(0.6))
                            .bg(theme.success.opacity(0.05))
                    })
                    .child(self.compose(Compose::Comment, &self.inputs.comment, cx)),
            )
            .child(mention_row)
            .children(comment_notes.into_iter().enumerate().map(|(ix, note)| {
                div()
                    .id(("comment-note", ix))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(note)
                    .test_support()
            }))
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .when(!reporting, |d| {
                        d.child(feel::gloss(
                            button("comment-submit")
                                .label(match self.comment_mode {
                                    CommentMode::Reply(_) => say!("返信する"),
                                    _ => say!("コメントする"),
                                })
                                .tooltip(say!("Ctrl / ⌘ + Enter で送信"))
                                .primary()
                                .small()
                                .disabled(comment_empty)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_comment(window, cx)
                                })),
                        ))
                    })
                    .when(is_new && self.pending_anchor.is_none(), |d| {
                        d.child(feel::gloss(
                            button("comment-review")
                                .label(say!("レビューとしてコメント"))
                                .small()
                                .disabled(comment_empty)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_comment_as(true, window, cx)
                                })),
                        ))
                    })
                    .children(comment_actions.into_iter().map(|(status, label)| {
                        let key = match (status, reporting) {
                            (_, true) => "comment-report",
                            (Status::Completed, _) => "comment-complete",
                            (Status::Cancelled, _) => "comment-cancelled",
                            _ => "comment-reopen",
                        };
                        let button = status_look(
                            button(key)
                                .icon(app_icon(status_icon(status)))
                                .label(label)
                                .small()
                                .disabled(reporting && comment_empty)
                                .when(reporting, |b| b.tooltip(say!("Ctrl / ⌘ + Enter で送信"))),
                            status,
                            cx,
                        );
                        feel::gloss(button.on_click(cx.listener(move |this, _, window, cx| {
                            this.submit_comment_status(status, window, cx)
                        })))
                    })),
            );
        let (composer_here, composer_wide) = if comment_wide {
            (None, Some(composer))
        } else {
            (Some(composer), None)
        };
        let edit_wide = (self.shown_wide() == Some(Compose::Edit))
            .then(|| {
                let id = self.editing_comment.as_ref()?;
                let ix = detail.comments.iter().position(|c| &c.id == id)?;
                Some(self.render_comment_edit(ix, cx))
            })
            .flatten();
        let wide = composer_wide.or(description_wide).or(edit_wide);

        let delete_id = task.id.clone();
        let bar = row()
            .flex_none()
            .h_12()
            .px_4()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .when(!crate::theme::floating_now(), |d| d.bg(theme.popover))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::BOLD)
                    .child(say!("タスクの詳細")),
            )
            .child({
                let link_task = task.id.clone();
                feel::gloss(
                    button("copy-link")
                        .icon(app_icon("link"))
                        .tooltip(say!("リンクをコピー"))
                        .framed(cx)
                        .small()
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.copy_task_link(&link_task, cx)),
                        ),
                )
            })
            .child({
                let ticket_task = task.id.clone();
                feel::gloss(
                    button("ticket-open")
                        .icon(app_icon("bookmark"))
                        .tooltip(say!("完了チケット"))
                        .framed(cx)
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_ticket_dialog(&ticket_task, cx)
                        })),
                )
            })
            .child(self.render_detail_menu(cx))
            .child(feel::gloss(
                button("close-panel")
                    .icon(app_icon("x"))
                    .tooltip(say!("閉じる"))
                    .framed(cx)
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.task_pane {
                            this.close_task_pane(window, cx);
                        } else {
                            this.close_panel(cx);
                        }
                    })),
            ));
        let description_card = card(cx)
            .child(section_title(say!("説明")))
            .children(description_here);
        let comments_card =
            card(cx)
                .child(row().gap_2().child(section_title(say!("コメント"))).when(
                    unresolved > 0,
                    |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(say!("（未解決のレビュー {n} 件）", n = unresolved)),
                        )
                    },
                ))
                .child(comments)
                .children(composer_here);
        let title_status = self.title_status(&task.id, task.status, cx);
        let narrow = width.unwrap_or(self.detail_area) < NARROW;
        let (description_above, description_below) = if narrow {
            (Some(description_card), None)
        } else {
            (None, Some(description_card))
        };
        let (comments_above, comments_below) = if narrow {
            (Some(comments_card), None)
        } else {
            (None, Some(comments_card))
        };
        let content =
            col()
                .p_4()
                .gap_4()
                .child(
                    col()
                        .gap_1p5()
                        .child(
                            row()
                                .items_start()
                                .gap_2()
                                .child(title_status)
                                .child(title.flex_1().min_w_0())
                                .child(title_tools),
                        )
                        .child(self.render_urls(task, cx)),
                )
                .children(ai_state)
                .children(description_above)
                .child(main_fields)
                .children(description_below)
                .child(
                    card(cx)
                        .gap_3()
                        .child(self.property(say!("開始日"), cx).child(start))
                        .when_some(
                            self.task_alert_menu(&task.id, task.due.as_deref(), cx),
                            |d, menu| d.child(self.property(say!("通知"), cx).child(menu)),
                        )
                        .child(
                            self.property(say!("繰り返し"), cx)
                                .child(self.repeat_property(detail, cx)),
                        )
                        .when_some(self.repeat_ai_property(detail, cx), |d, ai| {
                            d.child(self.tall_property(say!("AI への指示"), cx).child(ai))
                        })
                        .child(self.chip_high_property(say!("進捗"), cx).child(percent))
                        .when(detail.work.0 > 0, |d| {
                            d.child(self.property(say!("作業時間"), cx).child({
                                let text = say!(
                                    "{time}（{n} 回）",
                                    time = malakt_core::pomodoro::duration_label(detail.work.1),
                                    n = detail.work.0
                                );
                                div()
                                    .id("work-total")
                                    .text_sm()
                                    .aria_label(text.clone())
                                    .child(text)
                                    .test_support()
                            }))
                        })
                        .child(self.property(say!("予想工数"), cx).child(self.estimate_trigger(
                            "estimate-value",
                            crate::estimate_pick::EstimateTarget {
                                id: task.id.clone(),
                                list: false,
                            },
                            cx,
                        )))
                        .child(
                            self.property(say!("所要時間"), cx)
                                .child(self.elapsed_property(task, cx)),
                        )
                        .child(self.tall_property(say!("ラベル"), cx).child(categories))
                        .child(self.property(say!("親タスク"), cx).child(parent))
                        .child(self.tall_property(say!("ワークスペース"), cx).child(workspace))
                        .when_some(task.completed_at, |d, at| {
                            d.child(
                                self.property(say!("完了日時"), cx)
                                    .child(div().text_sm().child(view::format_datetime(at))),
                            )
                        }),
                )
                .child(
                    col()
                        .gap_1()
                        .child(
                            row()
                                .gap_x_3()
                                .gap_y_1()
                                .flex_wrap()
                                .items_center()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(self.render_authorship(task, now, cx))
                                .child(feel::gloss(
                                    button("history")
                                        .icon(app_icon("rotate-ccw-clock"))
                                        .label(say!("変更履歴"))
                                        .framed(cx)
                                        .small()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.modal = Modal::History;
                                            cx.notify();
                                        })),
                                ))
                                .when_some(detail.synced.clone(), |d, label| {
                                    d.child(
                                        row()
                                            .id("detail-synced")
                                            .gap_1()
                                            .items_center()
                                            .child(app_icon("refresh-cw").small().flex_none())
                                            .child(label.clone())
                                            .tooltip(move |window, cx| {
                                                gpui_kit::component::tooltip::Tooltip::new(say!("同期: {label}", label))
                                                .build(window, cx)
                                            })
                                            .test_support(),
                                    )
                                })
                                .children(ai_log_toggle),
                        )
                        .children(ai_log_runs),
                )
                .child(status_actions)
                .when(!pinned.is_empty(), |d| {
                    d.child(
                        col()
                            .id("detail-pinned")
                            .gap_1()
                            .p_2()
                            .rounded(feel::md())
                            .bg(theme.secondary)
                            .child(section_title(say!("ピン留め")))
                            .children(pinned.iter().enumerate().map(|(i, c)| {
                                div().text_sm().child(
                                    shows_images(
                                        crate::md_copy::markdown(
                                            ("pinned-body", i),
                                            self.md_text(&c.body),
                                        ),
                                        self.inline_images(&c.body, cx),
                                    )
                                    .style(md_style())
                                    .markdown_extensions(crate::artifact_chip::extensions())
                                    .on_link_click(
                                        crate::browser::task_link(self.panel.as_deref()),
                                    ),
                                )
                            }))
                            .test_support(),
                    )
                })
                .when(!report_items.is_empty(), |d| {
                    d.child(
                        col()
                            .gap_1()
                            .p_2()
                            .rounded(feel::md())
                            .border_1()
                            .border_color(theme.border)
                            .child(section_title(say!("完了報告")))
                            .children(report_items),
                    )
                })
                .when(
                    report_items_empty && task.status == Status::Completed,
                    |d| {
                        d.child(
                            col()
                                .id("reports-empty")
                                .gap_1()
                                .p_2()
                                .rounded(feel::md())
                                .border_1()
                                .border_color(theme.border)
                                .child(section_title(say!("完了報告はまだありません")))
                                .child(div().text_sm().text_color(theme.muted_foreground).child(
                                    say!("成果物やエビデンス（スクショ・ファイル）を書いておくと、ここに固定されます。"),
                                ))
                                .child(row().child(feel::gloss(
                                    button("report-write")
                                        .icon(app_icon("pen"))
                                        .label(say!("完了報告を書く"))
                                        .framed(cx)
                                        .small()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.start_report(window, cx)
                                        })),
                                )))
                                .test_support(),
                        )
                    },
                )
                .children(comments_above)
                .children(self.plugin_fields(cx).into_iter().enumerate().map(
                    |(ix, (title, body))| {
                        let shown = match body {
                            Ok(text) => div().text_sm().child(
                                crate::md_copy::markdown(
                                    ("plugin-field-text", ix),
                                    self.md_text(&text),
                                )
                                .style(md_style())
                                .markdown_extensions(crate::artifact_chip::extensions())
                                .on_link_click(crate::browser::task_link(self.panel.as_deref())),
                            ),
                            Err(error) => div().text_sm().text_color(theme.danger).child(error),
                        };
                        card(cx)
                            .id(("plugin-field", ix))
                            .child(
                                row()
                                    .gap_2()
                                    .child(div().font_weight(FontWeight::BOLD).child(title))
                                    .child(
                                        app_icon("puzzle")
                                            .small()
                                            .text_color(theme.muted_foreground),
                                    ),
                            )
                            .child(shown)
                            .test_support()
                    },
                ))
                .child(
                    card(cx)
                        .child(row().gap_2().child(section_title(say!("サブタスク"))).when(
                            !detail.subtasks.is_empty(),
                            |d| {
                                d.child(div().text_xs().text_color(theme.muted_foreground).child(
                                    say!("（{done}/{all} 件が完了）", done, all = detail.subtasks.len()),
                                ))
                            },
                        ))
                        .child(subtasks)
                        .child(
                            Input::new(&self.inputs.subtask)
                                .id("subtask-input")
                                .aria_label(say!("サブタスクを追加"))
                                .small(),
                        ),
                )
                .child(card(cx).child(self.render_attachments(detail, cx)))
                .children(comments_below)
                .child(
                    card(cx).child(section_title(say!("削除"))).child(
                        row().child(feel::gloss(
                            button("delete-task")
                                .label(say!("このタスクを削除"))
                                .danger_framed(cx)
                                .small()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.modal = Modal::DeleteTasks(vec![delete_id.clone()]);
                                    cx.notify();
                                })),
                        )),
                    ),
                );

        let glass_fill = crate::theme::backdrop(cx)
            .filter(|_| crate::theme::floating_now())
            .map(|backdrop| theme.background.opacity((backdrop.alpha + 1.) / 2.));
        let corner = px(15.);
        let frost = (!in_pane && (sheet || crate::theme::overlay(cx))).then(|| {
            if !crate::theme::floating_now() {
                Corners::default()
            } else if sheet {
                Corners::all(corner)
            } else {
                Corners {
                    top_right: corner,
                    bottom_right: corner,
                    ..Default::default()
                }
            }
        });
        Some(
            div()
                .absolute()
                .top_0()
                .right_0()
                .bottom_0()
                .when(sheet, |d| d.left_0())
                .when_some(width, |d, width| {
                    d.w(width).border_l_1().border_color(theme.border)
                })
                .when(crate::theme::floating_now() && !in_pane, |d| {
                    let half = FLOAT_GAP / 2.;
                    d.top(half)
                        .right(FLOAT_GAP)
                        .bottom(FLOAT_GAP)
                        .rounded_tr(corner)
                        .rounded_br(corner)
                        .when(sheet, |d| {
                            d.left(half).rounded_tl(corner).rounded_bl(corner)
                        })
                        .overflow_hidden()
                })
                .when(!sheet && crate::theme::overlay(cx), |d| {
                    d.elevate(Elevation::High, cx)
                })
                .map(|d| match (frost, glass_fill) {
                    (Some(corners), Some(fill)) => d.children(frosted_glass(
                        corners,
                        vec![page_fill(&theme, cx), fill],
                        cx,
                    )),
                    (_, fill) => d.bg(fill.unwrap_or(theme.background)),
                })
                .occlude()
                .child(self.drops.mark(cx.entity().downgrade(), None, false))
                .flex()
                .flex_col()
                .child(bar)
                .child(
                    div()
                        .id("detail-panel")
                        .flex_1()
                        .min_h_0()
                        .drag_over::<ExternalPaths>(drop_tint)
                        .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                            this.attach_paths(paths.paths(), cx);
                        }))
                        .drag_over::<ExternalText>(text_tint)
                        .on_drop(cx.listener(|this, text: &ExternalText, _, cx| {
                            this.drop_urls(None, text.text(), cx);
                        }))
                        .relative()
                        .map(|d| match wide {
                            Some(wide) => d.child(
                                div()
                                    .id("compose-wide")
                                    .size_full()
                                    .flex()
                                    .flex_col()
                                    .p_4()
                                    .child(wide)
                                    .test_support(),
                            ),
                            None => d
                                .child(
                                    div()
                                        .id("detail-scroll")
                                        .size_full()
                                        .track_scroll(&self.detail_scroll)
                                        .overflow_y_scroll()
                                        .child(content),
                                )
                                .vertical_scrollbar(&self.detail_scroll),
                        })
                        .test_support(),
                )
                .when(!sheet, |d| {
                    d.child(
                        div()
                            .id("panel-resize")
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(-3.))
                            .w(px(6.))
                            .cursor_col_resize()
                            .when(self.panel_resize.is_some(), |d| d.bg(theme.ring))
                            .lit(theme.ring, cx)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    if event.click_count >= 2 {
                                        this.reset_panel_width(cx);
                                    } else {
                                        this.start_panel_resize(event.position.x.into(), cx);
                                    }
                                }),
                            )
                            .test_support(),
                    )
                }),
        )
    }

    fn promo_services(&self, cx: &mut Context<Self>) -> Div {
        let session = self.ai_session.read(cx);
        let (agents, current) = (session.agents_here(), session.provider);
        let theme = cx.theme().clone();
        let rows: Vec<AnyElement> = agents
            .into_iter()
            .chain([malakt_ai::Provider::Local])
            .map(|service| {
                let chosen = service == current;
                row()
                    .id(SharedString::from(format!("ai-promo-{}", service.as_str())))
                    .w_full()
                    .gap_2()
                    .px_2()
                    .py_1p5()
                    .items_center()
                    .rounded(feel::md())
                    .text_sm()
                    .cursor_pointer()
                    .when(chosen, |d| d.bg(theme.accent))
                    .lit(theme.muted, cx)
                    .active(|s| s.opacity(0.6))
                    .child(
                        div()
                            .w_4()
                            .flex_none()
                            .when(chosen, |d| d.child(app_icon("check").size_4())),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(service.label()))
                    .child(crate::ai_pick::access_badge(service.access(), true))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.ai_session
                            .update(cx, |s, cx| s.pick_first_service(service, cx));
                        cx.notify();
                    }))
                    .test_support()
                    .into_any_element()
            })
            .collect();
        col().flex_none().gap_1().children(rows)
    }

    pub(crate) fn dialog(
        &self,
        title: impl Into<SharedString>,
        body: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        self.dialog_as("dialog", px(460.), title, body, cx)
    }

    pub(crate) fn dialog_as(
        &self,
        id: &'static str,
        width: Pixels,
        title: impl Into<SharedString>,
        body: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        self.dialog_sized(id, width, None, title, body, cx)
    }

    pub(crate) fn dialog_sized(
        &self,
        id: &'static str,
        width: Pixels,
        height: Option<Pixels>,
        title: impl Into<SharedString>,
        body: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme().clone();
        let backdrop = match id {
            "dialog" => "dialog-backdrop",
            "dialog-list" => "dialog-list-backdrop",
            _ => "dialog-under-backdrop",
        };
        let t = self.dialog_t.get();
        let shake = self
            .dialog_refused
            .filter(|_| id == "dialog")
            .map(|c| shake_offset(c.progress(DIALOG_SHAKE)));
        let dialog = div()
            .id(backdrop)
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .when(t < 1., |d| d.opacity(t))
            .occlude()
            .child(self.drops.mark(cx.entity().downgrade(), None, false))
            .child(
                overlay_grip("dialog-top-grip", cx)
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(HEADER_HEIGHT),
            )
            .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                this.outside_busy = this.person_naming.is_some()
                    || this.preset_naming.is_some()
                    || this.pane_preset_naming.is_some()
                    || this.key_naming.is_some()
                    || this.key_limit_editing.is_some();
            }))
            .on_click(cx.listener(|this, _, window, cx| this.dismiss_outside(window, cx)))
            .child(
                col()
                    .id(id)
                    .occlude()
                    .when(t < 1., |d| d.relative().top(px(12.) * (1. - t)))
                    .when_some(shake, |d, x| d.relative().left(x))
                    .w(width)
                    .when_some(height, |d, height| d.h(height))
                    .max_w(relative(0.94))
                    .max_h(relative(0.9))
                    .p_4()
                    .gap_3()
                    .map(|d| {
                        if crate::theme::floating_now() {
                            d.rounded(px(16.))
                        } else {
                            d.rounded(feel::lg())
                        }
                    })
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .elevate(Elevation::High, cx)
                    .child(
                        row()
                            .child(dialog_title(title.into(), cx))
                            .child(feel::gloss(
                                button("dialog-close")
                                    .icon(app_icon("x"))
                                    .tooltip(say!("閉じる"))
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_top_dialog(window, cx)
                                    })),
                            )),
                    )
                    .child(body)
                    .test_support(),
            );
        div().absolute().inset_0().child(dialog)
    }

    fn people_editor(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let mut list = col().gap_1();
        let view = cx.entity().downgrade();
        let roots: Vec<(Id, SharedString)> = self
            .workspaces
            .iter()
            .filter(|w| w.parent_id.is_none())
            .map(|w| (w.id.clone(), w.name.clone().into()))
            .collect();
        for (ix, p) in self.people.iter().enumerate() {
            let id = p.id.clone();
            let scope = (!p.is_self).then(|| {
                let (view, person, roots) = (view.clone(), p.id.clone(), roots.clone());
                let current: Vec<Id> = p
                    .workspace_ids
                    .iter()
                    .map(|w| self.root_of(w).to_owned())
                    .collect();
                let label: SharedString = match current.as_slice() {
                    [] => say!("すべてのワークスペース").into(),
                    [one] => self.workspace_name(Some(one)),
                    many => say!(
                        "{name} ほか {n}",
                        name = self.workspace_name(Some(&many[0])),
                        n = many.len() - 1
                    )
                    .into(),
                };
                button(("person-scope", ix))
                    .icon(app_icon(if p.is_global() { "globe" } else { "folder" }))
                    .ghost()
                    .xsmall()
                    .tooltip(label)
                    .pop_menu(move |menu, _, _| {
                        person_workspace_items(menu, &view, &person, &current, &roots)
                    })
            });
            let name = if self.person_naming.as_ref() == Some(&p.id) {
                div()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down_out(
                        cx.listener(|this, _, window, cx| this.save_person_name(window, cx)),
                    )
                    .child(
                        Input::new(&self.inputs.name)
                            .id("person-input")
                            .aria_label(say!("名前"))
                            .text_base()
                            .bg(theme.background)
                            .border_color(theme.ring)
                            .px_2(),
                    )
                    .into_any_element()
            } else {
                let id = id.clone();
                div()
                    .id(("person", ix))
                    .flex_1()
                    .min_w_0()
                    .h(PERSON_ROW_HEIGHT)
                    .flex()
                    .items_center()
                    .px_2()
                    .rounded(feel::md())
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .cursor_pointer()
                    .lit(theme.muted, cx)
                    .child(div().truncate().child(p.name.clone()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.rename_person(id.clone(), window, cx)
                    }))
                    .test_support()
                    .into_any_element()
            };
            list = list.child(
                row()
                    .gap_2()
                    .child(name)
                    .when(p.is_self, |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(theme.primary)
                                .child(say!("自分")),
                        )
                    })
                    .children(scope)
                    .child(feel::gloss(
                        button(("del-person", ix))
                            .label(say!("削除"))
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.act(Act::DeletePerson { id: id.clone() }, cx);
                            })),
                    )),
            );
        }
        let body = col().gap_3().child(list).child(
            row().child(feel::gloss(
                button("person-add")
                    .icon(app_icon("plus"))
                    .framed(cx)
                    .label(say!("担当者を追加"))
                    .on_click(cx.listener(|this, _, window, cx| this.add_person(window, cx))),
            )),
        );
        body
    }

    fn settings_laid_now(&self, cx: &App) -> crate::render::SettingsLaid {
        use crate::state::CustomizeSection as Section;
        use crate::state::SettingsPage as Page;
        let query = self
            .inputs
            .customize_search
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let searching = !query.is_empty();
        let every = self.customize_settings(cx);
        let pages: Vec<Page> = Page::ALL
            .into_iter()
            .filter(|page| every.iter().any(|item| item.section.page() == *page))
            .collect();
        let items: Vec<Setting> = every
            .into_iter()
            .filter(|item| !searching || item.matches(&query))
            .collect();
        let shown: Vec<Section> = Section::ALL
            .into_iter()
            .filter(|section| items.iter().any(|item| item.section == *section))
            .collect();
        let width = if self.viewport_width * 0.94 < APPEARANCE_WIDTH {
            self.viewport_width * 0.94
        } else {
            APPEARANCE_WIDTH
        };
        SettingsLaid {
            compact: width < SETTINGS_COMPACT_WIDTH,
            arrange: self.settings_arrange,
            with_preview: !searching && width >= SETTINGS_PREVIEW_WIDTH,
            query,
            pages,
            items,
            shown,
        }
    }

    fn settings_active(
        &self,
        shown: &[crate::state::CustomizeSection],
    ) -> crate::state::CustomizeSection {
        if self.appearance_pinned && shown.contains(&self.appearance_section) {
            return self.appearance_section;
        }
        shown
            .get(self.appearance_scroll.logical_scroll_top().item_ix)
            .or(shown.first())
            .copied()
            .unwrap_or(self.appearance_section)
    }

    fn settings_search(&self) -> Input {
        Input::new(&self.inputs.customize_search)
            .id("customize-search")
            .aria_label(say!("設定を検索"))
            .prefix(app_icon("search").small())
            .cleanable(true)
    }

    fn settings_nav(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::state::CustomizeSection as Section;
        use crate::state::SettingsPage as Page;
        let theme = cx.theme().clone();
        let laid = self.settings_laid_now(cx);
        let (pages, shown) = (&laid.pages, &laid.shown);
        let searching = !laid.query.is_empty();
        self.settings_nav_top
            .set(Some(self.appearance_scroll.logical_scroll_top().item_ix));
        let active = self.settings_active(shown);
        let page = active.page();
        if laid.compact {
            let mut rail = col().items_center().gap_1();
            for (ix, each) in Page::ALL.into_iter().enumerate() {
                if !pages.contains(&each) {
                    continue;
                }
                let found = !searching || shown.iter().any(|s| s.page() == each);
                rail = rail.child(
                    self.rail_link(
                        ("settings-page", ix),
                        app_icon(each.icon()).small().into_any_element(),
                        each.label(),
                        !searching && page == each,
                        cx,
                    )
                    .when(!found, |d| d.opacity(0.4))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.show_settings_page(each, window, cx)
                    }))
                    .test_support(),
                );
            }
            return col()
                .size_full()
                .min_h_0()
                .border_r_1()
                .border_color(theme.border)
                .child(
                    div()
                        .id("customize-nav-list")
                        .flex_1()
                        .min_h_0()
                        .pr_2()
                        .child(rail)
                        .overflow_y_scrollbar(),
                )
                .child(
                    col()
                        .items_center()
                        .pt_2()
                        .pr_2()
                        .child(compact_version(cx)),
                )
                .into_any_element();
        }
        let mut list = col()
            .gap_0p5()
            .child(div().pb_3().child(self.settings_search()));
        for (ix, each) in Page::ALL.into_iter().enumerate() {
            if !pages.contains(&each) {
                continue;
            }
            let here = !searching && page == each;
            let found = !searching || shown.iter().any(|s| s.page() == each);
            list = list.child(
                row().child(
                    self.nav_link(
                        ("settings-page", ix),
                        app_icon(each.icon()).small(),
                        each.label(),
                        here,
                        cx,
                    )
                    .when(!found, |d| d.opacity(0.4))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.show_settings_page(each, window, cx)
                    }))
                    .test_support(),
                ),
            );
            let own: Vec<Section> = shown.iter().copied().filter(|s| s.page() == each).collect();
            if here && own.len() > 1 {
                let mut sub = col().gap_0p5().pl_5().pb_1();
                for section in &own {
                    let section = *section;
                    let ix = Section::ALL.iter().position(|s| *s == section).unwrap();
                    sub = sub.child(
                        row().child(
                            self.sub_nav_link(
                                ("customize-nav", ix),
                                section.label(),
                                active == section,
                                cx,
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.show_appearance_section(section, window, cx)
                            }))
                            .test_support(),
                        ),
                    );
                }
                list = list.child(if self.motion {
                    sub.with_animation(("settings-sub-in", ix), appear(180), |d, t| d.opacity(t))
                        .into_any_element()
                } else {
                    sub.into_any_element()
                });
            }
        }
        col()
            .size_full()
            .min_h_0()
            .border_r_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("customize-nav-list")
                    .flex_1()
                    .min_h_0()
                    .pr_3()
                    .child(list)
                    .overflow_y_scrollbar(),
            )
            .child(settings_version(cx.entity(), cx).px_3().pt_2())
            .into_any_element()
    }

    fn settings_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        use crate::state::CustomizeSection as Section;
        let laid = Rc::new(self.settings_laid_now(cx));
        let scroll = self.appearance_scroll.clone();
        let before = self.settings_laid.replace(Some(laid.clone()));
        if let Some(before) = before.as_ref().filter(|b| b.query.is_empty()) {
            let mut heights = self.settings_heights.borrow_mut();
            for (section, height) in before.shown.iter().zip(scroll.item_heights()) {
                if let Some(height) = height {
                    heights[section.index()] = Some(height);
                }
            }
        }
        let changed = before.as_ref().is_none_or(|b| {
            b.shown != laid.shown || b.query != laid.query || b.arrange != laid.arrange
        });
        if before.as_ref().is_some_and(|b| b.arrange != laid.arrange) {
            self.settings_heights.borrow_mut().fill(None);
        }
        if changed || scroll.item_count() != laid.shown.len() {
            let top = before.as_ref().and_then(|b| {
                let at = scroll.logical_scroll_top();
                b.shown
                    .get(at.item_ix)
                    .map(|section| (*section, at.offset_in_item))
            });
            let heights = self.settings_heights.borrow();
            let hints: Vec<Option<Pixels>> = laid
                .shown
                .iter()
                .map(|section| {
                    let rows = laid.items.iter().filter(|i| i.section == *section).count();
                    heights[section.index()]
                        .filter(|_| laid.query.is_empty())
                        .or(Some(px(64. + 56. * rows as f32)))
                })
                .collect();
            drop(heights);
            scroll.reset_with_heights(&hints);
            let same_query = before.as_ref().is_some_and(|b| b.query == laid.query);
            if let Some((section, offset)) = top.filter(|_| same_query) {
                if let Some(ix) = laid.shown.iter().position(|s| *s == section) {
                    scroll.scroll_to(ListOffset {
                        item_ix: ix,
                        offset_in_item: offset,
                    });
                }
            }
        }
        if let Some(target) = self.settings_target.take() {
            if let Some(ix) = laid.shown.iter().position(|s: &Section| *s == target) {
                scroll.scroll_to(ListOffset {
                    item_ix: ix,
                    offset_in_item: px(0.),
                });
            }
        }
        let top = scroll.logical_scroll_top().item_ix;
        if self.settings_nav_top.get() != Some(top) {
            let view = cx.entity();
            cx.defer(move |cx| {
                view.update(cx, |this, cx| this.parts.redraw_part(PART_SETTINGS_NAV, cx))
            });
        }
        if !laid.query.is_empty() && laid.shown.is_empty() {
            return div()
                .id("appearance-scroll")
                .size_full()
                .map(|d| settings_sides(d, laid.compact))
                .child(
                    div()
                        .px_1()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(say!("見つかりません。")),
                )
                .test_support()
                .into_any_element();
        }
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("appearance-scroll")
                    .size_full()
                    .child(
                        list(
                            scroll.clone(),
                            cx.processor(|this, ix: usize, _, cx| this.settings_section(ix, cx)),
                        )
                        .size_full()
                        .map(|d| settings_sides(d, laid.compact))
                        .pb_4(),
                    )
                    .test_support(),
            )
            .vertical_scrollbar(&scroll)
            .into_any_element()
    }

    fn settings_section(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        self.appearance_drawn.set(self.appearance_drawn.get() + 1);
        let theme = cx.theme().clone();
        let Some(laid) = self.settings_laid.borrow().clone() else {
            return div().into_any_element();
        };
        let Some(section) = laid.shown.get(ix).copied() else {
            return div().into_any_element();
        };
        let title = (ix == 0 || laid.shown[ix - 1].page() != section.page())
            .then(|| section.page().label());
        let beside =
            if laid.with_preview && section.page() == crate::state::SettingsPage::Appearance {
                PREVIEW_WIDTH
            } else {
                px(0.)
            };
        let mut block = col()
            .w_full()
            .max_w(SETTINGS_CONTENT_WIDTH + beside)
            .pr(beside)
            .gap_3()
            .pb_8();
        if let Some(title) = title {
            block = block.child(div().px_1().pb_1().text_lg().child(title));
        }
        let folding = laid.arrange == Arrange::Fold && laid.query.is_empty();
        let (more, usual): (Vec<&Setting>, Vec<&Setting>) = laid
            .items
            .iter()
            .filter(|item| item.section == section)
            .partition(|item| folding && item.key.folds());
        let listing = laid.arrange == Arrange::Rows && laid.query.is_empty();
        let single = laid
            .shown
            .iter()
            .filter(|s| s.page() == section.page())
            .count()
            == 1;
        let named_row = listing && {
            let mut own = laid.items.iter().filter(|item| item.section == section);
            own.next()
                .is_some_and(|item| item.key.listed() && item.key.list_title() == section.label())
                && own.next().is_none()
        };
        let label = !(named_row || single && section.label() == section.page().label());
        let tight = laid.arrange == Arrange::Columns;
        let repeated = {
            let mut own = laid.items.iter().filter(|item| item.section == section);
            own.next()
                .filter(|item| label && item.name == section.label())
                .filter(|_| own.next().is_none())
        };
        let noted = repeated.and_then(|item| item.note).filter(|_| tight);
        let repeated = repeated.map(|item| item.key);
        let line = |this: &Self, item: &Setting, first: bool, cx: &mut Context<Self>| {
            let line = if listing && item.key.listed() {
                this.list_line(item.key, first, cx)
            } else if repeated == Some(item.key) {
                let unnamed = Setting {
                    name: "",
                    note: item.note.filter(|_| !tight),
                    words: String::new(),
                    ..*item
                };
                this.setting_row(&unnamed, first, cx)
            } else {
                this.setting_row(item, first, cx)
            };
            if item.key.nested() {
                div().pl_6().child(line).into_any_element()
            } else {
                line
            }
        };
        let mut card = setting_card(cx);
        let mut first = true;
        for item in usual {
            card = card.child(line(self, item, first, cx));
            first = false;
        }
        if !more.is_empty() {
            let open = self.unfolded.contains(&section);
            let names = more.iter().map(|item| item.name).collect::<Vec<_>>();
            card = card.child(
                row()
                    .id(("settings-more", section.index()))
                    .min_h(px(44.))
                    .gap_2()
                    .cursor_pointer()
                    .text_sm()
                    .when(!first, |d| {
                        d.border_t_1().border_color(theme.border.opacity(0.6))
                    })
                    .child(
                        app_icon(if open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        })
                        .small(),
                    )
                    .child(div().flex_none().child(say!("詳細")))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(names.join(say!("・"))),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if !this.unfolded.remove(&section) {
                            this.unfolded.insert(section);
                        }
                        this.appearance_scroll.splice(ix..ix + 1, 1);
                        cx.notify();
                    }))
                    .test_support(),
            );
            if open {
                for item in more {
                    card = card.child(line(self, item, false, cx));
                }
            }
        }
        let heading = label.then(|| {
            row()
                .px_1()
                .gap_2()
                .text_color(theme.muted_foreground)
                .child(app_icon(section.icon()).small())
                .child(
                    div()
                        .id(("settings-heading", section.index()))
                        .min_w_0()
                        .child(section.label())
                        .test_support(),
                )
                .children(noted.map(|note| note_mark(section.label(), note, &theme)))
        });
        let card = card.id(("settings-card", section.index())).test_support();
        if laid.arrange == Arrange::Columns && !laid.compact {
            return block
                .child(
                    row()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .flex_none()
                                .w(SETTINGS_SIDE_WIDTH)
                                .pt_3()
                                .text_sm()
                                .children(heading),
                        )
                        .child(div().flex_1().min_w_0().child(card)),
                )
                .into_any_element();
        }
        block.children(heading).child(card).into_any_element()
    }

    fn list_count(&self, key: SettingKey, cx: &App) -> Option<usize> {
        use crate::ai_settings::AiRow as Ai;
        let store = &self.db.read(cx).store;
        match key {
            SettingKey::Ai(Ai::Bots) => store.ai_bots().ok().map(|list| list.len()),
            SettingKey::Ai(Ai::Skills) => store.ai_skills(None).ok().map(|list| list.len()),
            SettingKey::Ai(Ai::Routines) => store.routines(None).ok().map(|list| list.len()),
            SettingKey::Ai(Ai::Schedules) => store.schedules(None).ok().map(|list| list.len()),
            SettingKey::Ai(Ai::CatchRules) => store.catch_rules().ok().map(|list| list.len()),
            SettingKey::Ai(Ai::CatchRecent) => Some(crate::catch::shared(cx).read(cx).recent.len()),
            SettingKey::People => Some(self.people.len()),
            SettingKey::McpKeys => Some(self.access_keys(cx).len()),
            SettingKey::Plugins => Some(crate::plugins::get(cx).found.plugins.len()),
            _ => None,
        }
    }

    fn list_line(&self, key: SettingKey, first: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let count = self.list_count(key, cx);
        row()
            .id(key.list_id())
            .min_h(px(56.))
            .gap_2()
            .cursor_pointer()
            .text_sm()
            .when(!first, |d| {
                d.border_t_1().border_color(theme.border.opacity(0.6))
            })
            .lit(theme.muted, cx)
            .child(div().flex_1().min_w_0().truncate().child(key.list_title()))
            .children(count.map(|n| {
                div()
                    .text_color(theme.muted_foreground)
                    .child(say!("{n} 件", n))
            }))
            .child(
                app_icon("chevron-right")
                    .small()
                    .text_color(theme.muted_foreground),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.focus.focus(window, cx);
                this.ai_settings.update(cx, |s, cx| s.close_catch(cx));
                this.settings_list = Some(key);
                cx.notify();
            }))
            .test_support()
            .into_any_element()
    }

    fn list_dialog(&mut self, key: SettingKey, cx: &mut Context<Self>) -> Div {
        use crate::ai_settings::AiRow as Ai;
        let theme = cx.theme().clone();
        let key = match key {
            SettingKey::Ai(Ai::CatchRecent) if self.ai_settings.read(cx).editing_catch() => {
                SettingKey::Ai(Ai::CatchRules)
            }
            key => key,
        };
        let narrow = self.viewport_width < NARROW;
        let content = match key {
            SettingKey::Ai(row_kind) => self
                .ai_settings
                .update(cx, |settings, cx| settings.control(row_kind, narrow, cx)),
            SettingKey::People => self.people_editor(cx).into_any_element(),
            SettingKey::McpKeys => self.access_keys_editor(cx),
            _ => self.plugins_editor(cx).into_any_element(),
        };
        let note = match key {
            SettingKey::Ai(row_kind) => row_kind.note(),
            _ => None,
        };
        let body = col()
            .gap_2()
            .min_h_0()
            .children(note.map(|note| {
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(note)
            }))
            .child(
                div()
                    .id("settings-list-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(content),
            );
        self.dialog_as("dialog-list", px(640.), key.list_title(), body, cx)
    }

    fn list_motion(&self, over: Div, fade: f32) -> AnyElement {
        if self.settings_list.is_none() {
            over.opacity(fade)
                .child(
                    div()
                        .id("settings-list-closing")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .test_support(),
                )
                .into_any_element()
        } else if fade < 1. {
            over.opacity(fade).into_any_element()
        } else {
            over.into_any_element()
        }
    }

    fn list_shown(&self) -> Option<(SettingKey, f32)> {
        if let Some(key) = self.settings_list {
            let fade = self
                .list_opened
                .map_or(1., |c| ease_out_quint()(c.progress(SUB_OPEN)));
            return Some((key, fade));
        }
        let (clock, key) = self.list_closing?;
        let progress = clock.progress(DIALOG_CLOSE);
        (progress < 1.).then(|| (key, 1. - ease_out_quint()(progress)))
    }

    fn render_appearance(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let laid = self.settings_laid_now(cx);
        let nav_width = if laid.compact {
            px(RAIL_BUTTON + 8.)
        } else {
            px(216.)
        };
        let nav = div()
            .flex_none()
            .w(nav_width)
            .h_full()
            .min_h_0()
            .child(self.parts.place(
                PART_SETTINGS_NAV,
                draw_settings_nav,
                crate::part::full(),
                cx,
            ));
        let scroller = div().relative().flex_1().min_h_0().child(self.parts.place(
            PART_SETTINGS_LIST,
            draw_settings_list,
            over_everything(),
            cx,
        ));
        let content = col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap_2()
            .when(laid.compact, |d| {
                d.mr_neg_4().child(
                    settings_sides(div(), true)
                        .pb_2()
                        .child(self.settings_search()),
                )
            })
            .child(scroller)
            .when_some(self.error.clone(), |d, error| {
                d.child(
                    settings_sides(div(), laid.compact)
                        .text_sm()
                        .text_color(theme.danger)
                        .child(error),
                )
            });
        let content = content.when(laid.with_preview, |d| {
            let part = self.parts.place(
                PART_SETTINGS_PREVIEW,
                draw_settings_preview,
                crate::part::full(),
                cx,
            );
            d.relative().child(beside_appearance(
                part,
                self.appearance_scroll.clone(),
                laid.shown.clone(),
            ))
        });
        let body = row()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .child(nav)
            .child(content);
        let list = self.list_shown().map(|(key, fade)| {
            let over = self.list_dialog(key, cx);
            self.list_motion(over, fade)
        });
        let sized = |id: &'static str, body: Div, cx: &mut Context<Self>| {
            self.dialog_sized(
                id,
                APPEARANCE_WIDTH,
                Some(APPEARANCE_HEIGHT),
                say!("設定"),
                body,
                cx,
            )
        };
        let under = |body: Div, list: Option<AnyElement>, cx: &mut Context<Self>| {
            let settings = sized("dialog-under", body, cx);
            div().absolute().inset_0().child(settings).children(list)
        };
        let (title, width, over) = match self.sub_shown().map(|(sub, _)| sub) {
            None | Some(SubModal::Skills | SubModal::Routines | SubModal::Schedules) => {
                return match list {
                    Some(list) => under(body, Some(list), cx),
                    None => sized("dialog", body, cx),
                };
            }
            Some(SubModal::AppIcon) => (say!("アイコン"), px(520.), self.app_icon_picker(cx)),
            Some(SubModal::Font) => (say!("フォント"), px(440.), self.font_picker(false, cx)),
            Some(SubModal::MonoFont) => {
                (say!("等幅フォント"), px(440.), self.font_picker(true, cx))
            }
            Some(SubModal::Scene) => (say!("背景の画像"), px(680.), self.scene_picker(cx)),
            Some(SubModal::AddAccount) => {
                let (title, over) = self
                    .caldav_settings
                    .update(cx, |s, cx| (s.add_title(), s.add_dialog(cx)));
                (title, px(440.), over)
            }
            Some(SubModal::DonePeople) => {
                (say!("知らせる担当者"), px(400.), self.done_picker(true, cx))
            }
            Some(SubModal::DoneWorkspaces) => (
                say!("知らせるワークスペース"),
                px(400.),
                self.done_picker(false, cx),
            ),
            Some(SubModal::TaskWorkspace) => (
                say!("ワークスペース"),
                px(400.),
                self.workspace_pick(false, cx),
            ),
            Some(SubModal::WorkspaceSettingsPick) => (
                say!("基準日と初期値"),
                px(400.),
                self.workspace_pick(true, cx),
            ),
            Some(SubModal::PluginSettings) => {
                let (title, inner) = self.plugin_settings_dialog(cx);
                let over = self.dialog_as("dialog", px(440.), title, inner, cx);
                let over = self.sub_motion(over);
                return under(body, list, cx).child(over);
            }
            Some(sub @ (SubModal::FetchPlugin | SubModal::KeepPlugin)) => {
                let (title, inner) = match sub {
                    SubModal::KeepPlugin => self.plugin_warning(cx),
                    _ => (say!("URL から追加").into(), self.plugin_url_dialog(cx)),
                };
                let over = self.dialog_as("dialog", px(480.), title, inner, cx);
                let over = self.sub_motion(over);
                return under(body, list, cx).child(over);
            }
            Some(SubModal::EnablePlugin) => {
                let (title, approval) = self.plugin_approval(cx);
                let over = self.dialog_as("dialog", px(440.), title, approval, cx);
                let over = self.sub_motion(over);
                return under(body, list, cx).child(over);
            }
            Some(SubModal::ClearBrowser) => (
                say!("ブラウザのデータを消す"),
                px(440.),
                self.clear_browser_question(cx),
            ),
            Some(SubModal::RemoveAccount) => {
                let (title, question) = self.caldav_settings.read(cx).remove_question();
                let body = col()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(question),
                    )
                    .child(
                        row()
                            .gap_2()
                            .justify_end()
                            .child(feel::gloss(
                                button("account-remove-no")
                                    .label(say!("キャンセル"))
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sub_modal = None;
                                        cx.notify();
                                    })),
                            ))
                            .child(feel::gloss(
                                button("account-remove-yes").label(title).danger().on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.sub_modal = None;
                                        this.caldav_settings
                                            .update(cx, |s, cx| s.confirm_remove(cx));
                                        cx.notify();
                                    }),
                                ),
                            )),
                    );
                (title, px(440.), body)
            }
        };
        let over = self.dialog_as("dialog", width, title, over, cx);
        let over = self.sub_motion(over);
        under(body, list, cx).child(over)
    }

    fn appearance_preview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::state::PreviewPick as Pick;
        let theme = cx.theme().clone();
        let mut density = crate::theme::density(cx);
        let mut due = crate::theme::due_format(cx);
        let mut feel_now = crate::theme::feel(cx);
        let mut cards = crate::theme::cards(cx);
        let mut floating = crate::theme::floating(cx);
        let mut overlay = crate::theme::overlay(cx);
        let mut chat = self.ai_docked(cx);
        match self.preview_pick {
            Some(Pick::Density(pick)) => density = pick,
            Some(Pick::Due(pick)) => due = pick,
            Some(Pick::Feel(pick)) => feel_now = pick,
            Some(Pick::Cards(pick)) => cards = pick,
            Some(Pick::Float(pick)) => floating = pick,
            Some(Pick::Layout(ix)) => {
                let layout = crate::theme::Layout::PATTERNS[ix];
                (overlay, cards, floating) = (layout.overlay, layout.cards, layout.floating);
                chat = layout.chat.unwrap_or(chat);
            }
            None => {}
        }
        let image = scene_thumbnail(&crate::theme::scene(cx), theme.is_dark());
        let panel_bg = glass(theme.background, cx);
        let ink = theme.muted_foreground.opacity(0.45);
        let line = |width: f32, color: Hsla| {
            div()
                .w(relative(width))
                .h(px(4.))
                .flex_none()
                .rounded_full()
                .bg(color)
        };
        let radius = if floating { px(8.) } else { px(0.) };
        let panel = || {
            col()
                .min_h_0()
                .gap(px(6.))
                .p(px(8.))
                .bg(panel_bg)
                .rounded(radius)
                .when(floating, |d| d.border_1().border_color(theme.border))
        };
        let side = panel()
            .w(px(46.))
            .flex_none()
            .when(!floating, |d| d.border_r_1().border_color(theme.border))
            .child(line(0.8, theme.primary))
            .child(line(1., ink))
            .child(line(0.7, ink))
            .child(line(0.85, ink));
        let today = view::today();
        let due_label =
            |days: i64| view::format_due(None, &view::add_days(&today, days), &today, due);
        let row_height = px(26. * density.rows());
        let mut rows = col().gap(px(if cards { 5. } else { 0. }));
        for (ix, (title, days)) in [
            ("Lorem ipsum", 0),
            ("Dolor sit amet", 1),
            ("Consectetur", 3),
            ("Adipiscing elit", -2),
        ]
        .into_iter()
        .enumerate()
        {
            let hovered = ix == 1;
            rows = rows.child(
                row()
                    .relative()
                    .h(row_height)
                    .flex_none()
                    .px(px(6.))
                    .gap(px(6.))
                    .text_xs()
                    .when(cards, |d| {
                        d.rounded(px(6.))
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                    })
                    .when(!cards && ix > 0, |d| {
                        d.border_t_1().border_color(theme.border.opacity(0.6))
                    })
                    .when(hovered, |d| {
                        d.child(feel::hover_sample(
                            feel_now,
                            theme.secondary_hover,
                            if cards { px(6.) } else { px(0.) },
                        ))
                    })
                    .child(
                        div()
                            .size(px(9.))
                            .flex_none()
                            .rounded_full()
                            .border_1()
                            .border_color(theme.muted_foreground),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .child(
                        div()
                            .flex_none()
                            .text_color(if days < 0 {
                                theme.danger
                            } else {
                                theme.muted_foreground
                            })
                            .child(due_label(days)),
                    )
                    .when(hovered, |d| {
                        d.child(
                            div().absolute().right(px(18.)).bottom(px(-6.)).child(
                                app_icon("mouse-pointer-2")
                                    .xsmall()
                                    .text_color(theme.foreground),
                            ),
                        )
                    }),
            );
        }
        let list = panel()
            .flex_1()
            .min_w_0()
            .when(cards, |d| {
                d.bg(theme.transparent).border_color(theme.transparent)
            })
            .child(div().text_xs().child(say!("すべてのタスク")))
            .child(rows);
        let detail = panel()
            .w(px(66.))
            .flex_none()
            .when(!floating && !overlay, |d| {
                d.border_l_1().border_color(theme.border)
            })
            .child(line(0.6, theme.primary))
            .child(line(1., ink))
            .child(line(0.8, ink))
            .child(line(0.9, ink));
        let detail = if overlay {
            detail
                .absolute()
                .top(px(14.))
                .bottom(px(14.))
                .right(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .elevate(Elevation::High, cx)
        } else {
            detail
        };
        let chat_panel = chat.then(|| {
            panel()
                .w(px(46.))
                .flex_none()
                .when(!floating, |d| d.border_l_1().border_color(theme.border))
                .child(line(0.9, ink))
                .child(line(0.6, ink))
        });
        let frame = row()
            .relative()
            .h(PREVIEW_FRAME_HEIGHT)
            .items_stretch()
            .rounded(feel::lg())
            .overflow_hidden()
            .border_1()
            .border_color(theme.border)
            .bg(if image.is_some() || floating {
                theme.muted
            } else {
                theme.background
            })
            .children(image.map(|image| {
                img(image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
            }))
            .when(floating, |d| d.p(px(6.)).gap(px(6.)))
            .child(side)
            .child(list)
            .child(detail)
            .children(chat_panel);
        col()
            .id("appearance-preview")
            .w(PREVIEW_WIDTH)
            .flex_none()
            .pl_4()
            .gap_2()
            .border_l_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(say!("プレビュー")),
            )
            .child(frame)
            .test_support()
    }

    pub fn customize_sections(&self, cx: &App) -> Vec<crate::state::CustomizeSection> {
        let items = self.customize_settings(cx);
        crate::state::CustomizeSection::ALL
            .into_iter()
            .filter(|section| items.iter().any(|item| item.section == *section))
            .collect()
    }

    pub fn current_settings(&self, cx: &App) -> Vec<(&'static str, &'static str, &'static str)> {
        self.customize_settings(cx)
            .into_iter()
            .map(|s| (s.section.page().label(), s.section.label(), s.name))
            .collect()
    }

    fn customize_settings(&self, cx: &App) -> Vec<Setting> {
        use crate::state::CustomizeSection as Section;
        let list = |items: &[&str]| {
            let mut words: Vec<String> = Vec::new();
            for item in items {
                words.push((*item).to_owned());
                let told = malakt_words::tell(item);
                if told != *item {
                    words.push(told.to_owned());
                }
            }
            words.join(" ")
        };
        let mut themes = list(&[mark!("プリセット"), mark!("見本"), mark!("保存")]);
        for preset in crate::theme::Preset::recommended_with(&self.fonts)
            .iter()
            .chain(&self.own_presets)
        {
            themes.push(' ');
            themes.push_str(&preset.name);
        }
        let mut layouts = list(&[
            mark!("並べ方"),
            mark!("一覧"),
            mark!("詳細"),
            mark!("チャット"),
        ]);
        for layout in crate::theme::Layout::PATTERNS {
            layouts.push(' ');
            layouts.push_str(layout.name);
            layouts.push(' ');
            layouts.push_str(malakt_words::tell(layout.name));
        }
        let mut all = vec![
            Setting::new(
                Section::Theme,
                SettingKey::Themes,
                say!("テーマ"),
                None,
                themes,
            ),
            Setting::new(
                Section::Layout,
                SettingKey::Layouts,
                say!("レイアウト"),
                None,
                layouts,
            ),
            Setting::new(
                Section::Backdrop,
                SettingKey::Scene,
                say!("背景の画像"),
                None,
                list(&[
                    mark!("壁紙"),
                    mark!("ガラス"),
                    mark!("青い空"),
                    mark!("森"),
                    mark!("夕暮れ"),
                ]),
            ),
        ];
        if crate::theme::scene(cx) != crate::theme::Scene::None {
            all.push(Setting::new(
                Section::Backdrop,
                SettingKey::Clear,
                say!("透明度"),
                None,
                list(&[mark!("ガラス"), mark!("透明")]),
            ));
            all.push(Setting::new(
                Section::Backdrop,
                SettingKey::Blur,
                say!("ぼかし"),
                None,
                list(&[mark!("ガラス")]),
            ));
        }
        all.push(Setting::new(
            Section::Look,
            SettingKey::Font,
            say!("フォント"),
            None,
            list(&[
                mark!("書体"),
                mark!("文字"),
                mark!("優先順"),
                mark!("フォールバック"),
            ]),
        ));
        all.push(Setting::new(
            Section::Look,
            SettingKey::MonoFont,
            say!("等幅フォント"),
            Some(say!("ターミナルとコード")),
            list(&[
                mark!("書体"),
                mark!("ターミナル"),
                mark!("コード"),
                "Nerd Font",
                mark!("優先順"),
                mark!("フォールバック"),
            ]),
        ));
        for slot in crate::theme::Slot::ALL {
            all.push(Setting::new(
                Section::Look,
                SettingKey::Color(slot),
                slot.label(),
                None,
                list(&[mark!("色"), mark!("カラー")]),
            ));
        }
        all.extend([
            Setting::new(
                Section::Display,
                SettingKey::TextZoom,
                say!("文字の大きさ"),
                Some(crate::shortcuts::TEXT_KEYS),
                list(&[
                    mark!("文字"),
                    mark!("大きさ"),
                    mark!("拡大"),
                    mark!("縮小"),
                    mark!("ズーム"),
                ]),
            ),
            Setting::new(
                Section::Display,
                SettingKey::Density,
                say!("密度"),
                None,
                format!(
                    "{} {}",
                    crate::theme::Density::ALL.map(|d| d.label()).join(" "),
                    list(&[mark!("一覧の行の間隔")])
                ),
            ),
            Setting::new(
                Section::Display,
                SettingKey::Feel,
                say!("ホバー"),
                None,
                format!(
                    "{} {}",
                    crate::theme::Feel::ALL.map(|f| f.label()).join(" "),
                    list(&[mark!("乗せたとき・押したときの見え方")])
                ),
            ),
            Setting::new(
                Section::Display,
                SettingKey::ChatTime,
                say!("発言の時間"),
                Some(say!("会話の発言に乗せたとき")),
                list(&[mark!("発言"), mark!("時間"), mark!("相対"), mark!("絶対")]),
            ),
            Setting::new(
                Section::Display,
                SettingKey::Cards,
                say!("一覧をカードで表示"),
                None,
                list(&[
                    mark!("カードで表示"),
                    mark!("タスクの一覧"),
                    mark!("カード"),
                ]),
            ),
            Setting::new(
                Section::Display,
                SettingKey::Float,
                say!("パネルを浮かせる"),
                None,
                list(&[mark!("カード"), mark!("パネル")]),
            ),
        ]);
        all.push(Setting::new(
            Section::Language,
            SettingKey::Language,
            say!("言語"),
            None,
            format!(
                "{} Language {}",
                list(&[mark!("言語"), mark!("システムに合わせる")]),
                malakt_words::languages()
                    .into_iter()
                    .map(|l| l.name)
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
        ));
        all.extend(crate::app_look_view::settings(list, cx));
        all.extend(crate::prefs_view::settings(list));
        for row_kind in crate::ai_settings::AiRow::ALL {
            if !row_kind.shown_for(self.ai_settings.read(cx).picked().read(cx), cx) {
                continue;
            }
            let section = match row_kind.group() {
                crate::ai_settings::AiGroup::Bots => Section::AiBots,
                crate::ai_settings::AiGroup::Model => Section::AiModel,
                crate::ai_settings::AiGroup::Behavior => Section::AiBehavior,
                crate::ai_settings::AiGroup::Skills => Section::AiSkills,
                crate::ai_settings::AiGroup::Routines => Section::AiRoutines,
                crate::ai_settings::AiGroup::Schedules => Section::AiSchedules,
                crate::ai_settings::AiGroup::Github => Section::AiGithub,
                crate::ai_settings::AiGroup::Catch => Section::AiCatch,
            };
            all.push(Setting::new(
                section,
                SettingKey::Ai(row_kind),
                row_kind.name(),
                row_kind.note(),
                format!("{} {}", row_kind.words(), list(row_kind.former())),
            ));
        }
        all.push(Setting::new(
            Section::Lock,
            SettingKey::LockOn,
            say!("ロック"),
            None,
            list(&[mark!("パスキー"), "Windows Hello", "Touch ID"]),
        ));
        let locked = self.lock_enabled(cx);
        if locked {
            all.push(Setting::new(
                Section::Lock,
                SettingKey::AutoLock,
                say!("無操作で自動ロック"),
                None,
                list(&[
                    mark!("自動でロック"),
                    mark!("操作がないままこの時間がたつとロックする"),
                    mark!("時間"),
                ]),
            ));
            all.push(Setting::new(
                Section::Lock,
                SettingKey::LockNow,
                say!("今すぐロック"),
                Some(crate::shortcuts::LOCK_KEY),
                list(&[mark!("ロック")]),
            ));
        }
        all.extend([Setting::new(
            Section::AccessKeys,
            SettingKey::McpKeys,
            say!("アクセスキー"),
            None,
            list(&[
                "MCP",
                mark!("キー"),
                mark!("トークン"),
                mark!("エージェント"),
                "Claude Code",
                "Cursor",
                "Codex",
                mark!("期限"),
                mark!("時間帯"),
                mark!("セキュリティ"),
            ]),
        )]);
        all.extend([
            Setting::new(
                Section::Display,
                SettingKey::SettingsArrange,
                say!("設定の並べ方"),
                None,
                list(&[
                    mark!("設定"),
                    mark!("並び"),
                    mark!("段組"),
                    mark!("レイアウト"),
                ]),
            ),
            Setting::new(
                Section::McpConnection,
                SettingKey::McpKeyless,
                say!("キーなしの接続"),
                None,
                list(&[
                    "MCP",
                    mark!("アクセスキー"),
                    mark!("エージェント"),
                    "Claude Code",
                    mark!("ロック"),
                    mark!("時間帯"),
                    mark!("セキュリティ"),
                ]),
            ),
            Setting::new(
                Section::McpConnection,
                SettingKey::McpHttp,
                say!("HTTP 接続"),
                Some(say!("この PC のみ")),
                list(&[
                    "MCP",
                    "HTTP",
                    mark!("ポート"),
                    "URL",
                    mark!("自動"),
                    mark!("固定"),
                    "Streamable HTTP",
                    "Claude Code",
                ]),
            ),
        ]);
        all.extend([
            Setting::new(
                Section::NoticeList,
                SettingKey::NoticeKeep,
                say!("保存期間"),
                None,
                list(&[mark!("通知"), mark!("保存"), mark!("期間"), mark!("削除")]),
            ),
            Setting::new(
                Section::Notices,
                SettingKey::AlertTimed,
                say!("時刻つきの期限"),
                None,
                list(&[
                    mark!("期限"),
                    mark!("通知"),
                    mark!("リマインダー"),
                    mark!("分前"),
                    mark!("時間前"),
                ]),
            ),
            Setting::new(
                Section::Notices,
                SettingKey::AlertDate,
                say!("日付だけの期限"),
                None,
                list(&[
                    mark!("期限"),
                    mark!("通知"),
                    mark!("リマインダー"),
                    mark!("当日"),
                    mark!("前日"),
                ]),
            ),
            Setting::new(
                Section::Notices,
                SettingKey::AlertHour,
                say!("日付だけの期限の時刻"),
                None,
                list(&[mark!("期限"), mark!("通知"), mark!("時刻")]),
            ),
            Setting::new(
                Section::DoneNotices,
                SettingKey::DoneOn,
                say!("完了を知らせる"),
                None,
                list(&[
                    mark!("完了"),
                    mark!("通知"),
                    mark!("担当者"),
                    mark!("完了チケット"),
                ]),
            ),
        ]);
        if self.done_notices(cx).enabled {
            all.extend([
                Setting::new(
                    Section::DoneNotices,
                    SettingKey::DoneWhen,
                    say!("知らせるとき"),
                    None,
                    list(&[mark!("完了"), mark!("通知"), mark!("1 人ずつ")]),
                ),
                Setting::new(
                    Section::DoneNotices,
                    SettingKey::DoneRoles,
                    say!("完了にした人の役"),
                    None,
                    list(&[
                        mark!("完了"),
                        mark!("通知"),
                        mark!("役"),
                        "RACI",
                        "R",
                        "A",
                        "C",
                        "I",
                    ]),
                ),
                Setting::new(
                    Section::DoneNotices,
                    SettingKey::DonePeople,
                    say!("知らせる担当者"),
                    None,
                    list(&[mark!("完了"), mark!("通知"), mark!("担当者"), mark!("人")]),
                ),
                Setting::new(
                    Section::DoneNotices,
                    SettingKey::DoneWorkspaces,
                    say!("知らせるワークスペース"),
                    None,
                    list(&[mark!("完了"), mark!("通知"), mark!("ワークスペース")]),
                ),
            ]);
        }
        if let Some(name) =
            crate::reminders::setting_label(cx).filter(|_| !crate::reminders::is_app(cx))
        {
            all.push(Setting::new(
                Section::Notices,
                SettingKey::Reminders,
                name,
                None,
                list(&[mark!("リマインダー"), mark!("期限"), mark!("通知")]),
            ));
        }
        if locked {
            all.push(Setting::new(
                Section::Lock,
                SettingKey::LockedNotices,
                say!("ロック中の通知"),
                None,
                list(&[mark!("ロック"), mark!("通知")]),
            ));
            all.push(Setting::new(
                Section::Lock,
                SettingKey::LockBot,
                say!("ロック画面の bot"),
                None,
                list(&[mark!("ロック"), mark!("表示")]),
            ));
        }
        if crate::autostart::available(cx) {
            all.push(Setting::new(
                Section::Startup,
                SettingKey::Autostart,
                say!("ログインしたときに起動"),
                None,
                list(&[
                    mark!("スタートアップ"),
                    mark!("自動起動"),
                    mark!("起動"),
                    mark!("ログイン"),
                ]),
            ));
        }
        all.push(Setting::new(
            Section::Update,
            SettingKey::Version,
            say!("バージョン"),
            None,
            list(&[mark!("更新")]),
        ));
        if crate::update::menu_label(cx).is_some() {
            all.push(Setting::new(
                Section::Update,
                SettingKey::AutoUpdate,
                say!("自動アップデート"),
                Some(say!("ウィンドウを閉じたときに更新")),
                list(&[
                    mark!("ウィンドウを閉じたときに新しいバージョンにする"),
                    mark!("更新"),
                    mark!("バージョン"),
                ]),
            ));
            all.push(Setting::new(
                Section::Update,
                SettingKey::EarlyUpdate,
                say!("アーリーアップデート"),
                Some(say!("リリース候補版をお届け！")),
                list(&[mark!("更新"), mark!("バージョン")]),
            ));
            all.push(Setting::new(
                Section::Update,
                SettingKey::SmartUpdate,
                say!("スマートアップデート"),
                Some(say!("作業がないときに再起動して更新")),
                list(&[mark!("更新"), mark!("再起動"), mark!("バージョン")]),
            ));
        }
        let mut people = list(&[
            mark!("人"),
            mark!("名前"),
            mark!("追加"),
            mark!("削除"),
            mark!("自分"),
            mark!("ワークスペース"),
        ]);
        for person in &self.people {
            people.push(' ');
            people.push_str(&person.name);
        }
        let keys = list(&[mark!("キー"), mark!("ショートカット"), mark!("一覧")])
            + &crate::keys_help::search_words();
        all.extend([
            Setting::new(
                Section::People,
                SettingKey::People,
                say!("担当者"),
                None,
                people,
            ),
            Setting::new(
                Section::Sync,
                SettingKey::CalDav,
                say!("連携"),
                None,
                list(&[
                    mark!("同期"),
                    mark!("端末間同期"),
                    mark!("スマホ"),
                    mark!("ペアリング"),
                    mark!("照合コード"),
                    mark!("連携"),
                    mark!("取り込み"),
                    mark!("インポート"),
                    "Notion",
                    "Redmine",
                    "Backlog",
                    "ClickUp",
                    "Slack",
                    "CSV",
                    "CalDAV",
                    mark!("サーバー"),
                    mark!("カレンダー"),
                    "Fastmail",
                    "Nextcloud",
                    mark!("リマインダー"),
                    mark!("アカウント"),
                ]),
            ),
            Setting::new(
                Section::Remote,
                SettingKey::PhoneAccess,
                say!("デバイス間同期"),
                None,
                list(&[
                    mark!("リモート"),
                    "Tailscale",
                    "QR",
                    mark!("登録"),
                    mark!("許可"),
                    mark!("端末"),
                    mark!("ターミナル"),
                    "bot",
                    "iPhone",
                    "Android",
                ]),
            ),
            Setting::new(
                Section::Keys,
                SettingKey::Keys,
                say!("キー操作の一覧"),
                Some(crate::shortcuts::KEYS_KEY),
                keys,
            ),
            Setting::new(
                Section::Keys,
                SettingKey::PaneKeys,
                say!("ペインのキー"),
                Some(say!("Ctrl+B のあとに押すキー")),
                list(&[mark!("ペイン"), "herdr", "tmux", "Ctrl+B"]),
            ),
            Setting::new(
                Section::Window,
                SettingKey::NewWindow,
                say!("新しいウィンドウ"),
                Some(crate::shortcuts::NEW_WINDOW_KEY),
                list(&[mark!("ウィンドウ"), mark!("開く")]),
            ),
            Setting::new(
                Section::Window,
                SettingKey::Pomodoro,
                say!("ポモドーロ"),
                None,
                list(&[
                    mark!("ウィンドウ"),
                    mark!("タイマー"),
                    mark!("作業時間"),
                    mark!("休憩"),
                    mark!("音楽"),
                ]),
            ),
            Setting::new(
                Section::Window,
                SettingKey::Timer,
                say!("タイマー"),
                None,
                list(&[
                    mark!("ウィンドウ"),
                    mark!("カウントダウン"),
                    mark!("ストップウォッチ"),
                    mark!("アラーム"),
                ]),
            ),
            Setting::new(
                Section::Plugins,
                SettingKey::Plugins,
                say!("プラグイン"),
                None,
                list(&[
                    mark!("拡張"),
                    mark!("拡張機能"),
                    mark!("プラグイン"),
                    "WASM",
                    mark!("有効"),
                    mark!("無効"),
                ]),
            ),
            Setting::new(
                Section::Plugins,
                SettingKey::PluginFolders,
                say!("フォルダー"),
                None,
                list(&[
                    mark!("プラグイン"),
                    mark!("フォルダー"),
                    mark!("場所"),
                    malakt_plugins::ENV_DIRS,
                ]),
            ),
            Setting::new(
                Section::Data,
                SettingKey::Export,
                say!("エクスポート"),
                Some(say!("すべてのワークスペース")),
                list(&[
                    mark!("すべてのワークスペースをファイルに書き出す"),
                    mark!("書き出し"),
                    mark!("バックアップ"),
                    mark!("保存"),
                ]),
            ),
            Setting::new(
                Section::Data,
                SettingKey::Import,
                say!("インポート"),
                None,
                list(&[mark!("読み込み"), mark!("復元")]),
            ),
            Setting::new(
                Section::Browser,
                SettingKey::Download(crate::download_settings::DownloadRow::Folder),
                say!("ダウンロードの保存先"),
                None,
                list(&[
                    mark!("アプリ内ブラウザのダウンロードと PDF の保存先"),
                    mark!("ダウンロード"),
                    mark!("保存先"),
                    mark!("フォルダー"),
                    "PDF",
                ]),
            ),
            Setting::new(
                Section::Browser,
                SettingKey::Download(crate::download_settings::DownloadRow::Ask),
                say!("保存先を毎回確認する"),
                None,
                list(&[
                    mark!("ダウンロード"),
                    mark!("保存先"),
                    mark!("確認"),
                    mark!("名前を付けて保存"),
                    "PDF",
                ]),
            ),
            Setting::new(
                Section::Browser,
                SettingKey::Download(crate::download_settings::DownloadRow::Subfolder),
                say!("日付のフォルダ"),
                Some(say!("yyyy・yy・mm・dd が日付、/ で入れ子")),
                list(&[
                    mark!("保存先の中に日付のフォルダを作る（yyyy・yy・mm・dd が日付、/ で区切ると入れ子）"),
                    mark!("ダウンロード"),
                    mark!("日付"),
                    mark!("フォルダー"),
                    mark!("形式"),
                    "yyyy-mm-dd",
                    "PDF",
                ]),
            ),
            Setting::new(
                Section::Browser,
                SettingKey::BrowserData,
                say!("ブラウザのデータ"),
                Some(say!("ログイン情報とキャッシュ")),
                list(&[
                    mark!("アプリ内ブラウザのログインの情報とキャッシュ"),
                    mark!("ブラウザ"),
                    "Cookie",
                    mark!("キャッシュ"),
                    mark!("ログイン"),
                    mark!("使用量"),
                    mark!("容量"),
                ]),
            ),
            Setting::new(
                Section::Browser,
                SettingKey::TabsBeside,
                say!("タブを縦に並べる"),
                None,
                list(&[
                    mark!("ブラウザ"),
                    mark!("ターミナル"),
                    mark!("タブ"),
                    mark!("左"),
                ]),
            ),
        ]);
        all
    }

    fn clear_browser_question(&self, cx: &mut Context<Self>) -> Div {
        col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(say!("サイトからログアウトします。元に戻せません。")),
            )
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("browser-clear-cancel")
                            .label(say!("キャンセル"))
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sub_modal = None;
                                cx.notify();
                            })),
                    ))
                    .child(feel::gloss(
                        button("browser-clear-confirm")
                            .label(say!("消す"))
                            .danger()
                            .on_click(cx.listener(|this, _, _, cx| this.clear_browser_data(cx))),
                    )),
            )
    }

    fn ai_editor_dialog(&mut self, editor: AiEditor, cx: &mut Context<Self>) -> Div {
        let scope = |id: Option<String>| self.workspace_name(id.as_deref());
        let settings = self.ai_settings.read(cx);
        let title: SharedString = match editor {
            AiEditor::Bot => say!("bot を編集").into(),
            AiEditor::Skills => say!(
                "「{name}」の スキル",
                name = scope(settings.skills_scope.clone())
            )
            .into(),
            AiEditor::Routines => say!(
                "「{name}」のルーティン",
                name = scope(settings.routines_scope.clone())
            )
            .into(),
            AiEditor::Schedules => say!(
                "「{name}」の定時タスク",
                name = scope(settings.schedules_scope.clone())
            )
            .into(),
        };
        let inner = self.ai_settings.update(cx, |s, cx| {
            let editor = match editor {
                AiEditor::Bot => s.bot_editor(cx),
                AiEditor::Skills => s.skills_editor(false, cx),
                AiEditor::Routines => s.routines_editor(false, cx),
                AiEditor::Schedules => s.schedules_editor(false, cx),
            };
            col().gap_2().child(editor).children(s.wanting(false, cx))
        });
        let body = col()
            .max_h(px(520.))
            .overflow_y_scrollbar()
            .child(inner.flex_none().pr_3());
        let body = col().id("ai-editor-body").child(body).test_support();
        self.dialog_as("dialog", px(560.), title, col().child(body), cx)
    }

    fn section_dialog(
        &mut self,
        section: crate::state::CustomizeSection,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut card = setting_card(cx);
        let items = self.customize_settings(cx);
        for (ix, item) in items.iter().filter(|i| i.section == section).enumerate() {
            card = card.child(self.setting_row(item, ix == 0, cx));
        }
        let danger = cx.theme().danger;
        let body = col()
            .id("section-body")
            .gap_3()
            .max_h(px(520.))
            .overflow_y_scrollbar()
            .child(card.flex_none())
            .when_some(self.error.clone(), |d, error| {
                d.child(div().text_sm().text_color(danger).child(error))
            });
        let under = self.dialog_as("dialog", px(640.), section.label(), col().child(body), cx);
        if self.sub_modal != Some(SubModal::ClearBrowser) {
            return under;
        }
        let question = self.clear_browser_question(cx);
        let title = say!("ブラウザのデータを消す");
        let over = self.dialog_as("dialog", px(440.), title, question, cx);
        let over = self.sub_motion(over);
        div().absolute().inset_0().child(under).child(over)
    }

    fn setting_row(&self, item: &Setting, first: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let narrow = self.viewport_width < NARROW;
        let tight = self.settings_arrange == Arrange::Columns;
        let edge = |d: Div| {
            d.when(!first, |d| {
                d.border_t_1().border_color(theme.border.opacity(0.6))
            })
        };
        match item.key {
            SettingKey::Themes => {
                return edge(div().flex_none().w_full().py_3())
                    .child(self.preset_tiles(true, cx))
                    .into_any_element();
            }
            SettingKey::Layouts => {
                return edge(div().py_3())
                    .child(self.layout_tiles(cx))
                    .into_any_element();
            }
            SettingKey::Download(row_kind) => {
                let control = self
                    .download_settings
                    .update(cx, |settings, cx| settings.control(row_kind, cx));
                return setting_line(
                    item.name, item.note, control, false, first, narrow, tight, &theme,
                );
            }
            SettingKey::Ai(row_kind) => {
                let control = self
                    .ai_settings
                    .update(cx, |settings, cx| settings.control(row_kind, narrow, cx));
                return setting_line(
                    item.name,
                    item.note,
                    control,
                    row_kind.wide(),
                    first,
                    narrow,
                    tight,
                    &theme,
                );
            }
            SettingKey::AlertTimed | SettingKey::AlertDate => {
                return edge(div())
                    .child(self.due_alert_row(item, item.key == SettingKey::AlertTimed, cx))
                    .into_any_element();
            }
            SettingKey::AlertHour => {
                return edge(div())
                    .child(self.due_hour_row(item, cx))
                    .into_any_element();
            }
            SettingKey::People => {
                return edge(div().py_3())
                    .child(self.people_editor(cx))
                    .into_any_element();
            }
            SettingKey::CalDav => {
                return setting_line(
                    item.name,
                    item.note,
                    self.caldav_settings.clone().into_any_element(),
                    true,
                    first,
                    narrow,
                    tight,
                    &theme,
                );
            }
            SettingKey::Keys => {
                let open = feel::gloss(
                    button("keys-open")
                        .icon(app_icon("keyboard"))
                        .label(say!("開く"))
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.open_keys(window, cx))),
                )
                .into_any_element();
                return setting_line(
                    item.name, item.note, open, false, first, narrow, tight, &theme,
                );
            }
            SettingKey::PaneKeys => {
                use malakt_core::panes::Keys;
                let schemes =
                    row()
                        .flex_wrap()
                        .justify_end()
                        .gap_1()
                        .children(Keys::ALL.into_iter().map(|scheme| {
                            chip(
                                ("pane-keys", scheme as usize),
                                scheme.label(),
                                self.pane_keys == scheme,
                                cx,
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.set_pane_keys(scheme, cx)
                            }))
                            .test_support()
                        }));
                return setting_line(
                    item.name,
                    item.note,
                    schemes.into_any_element(),
                    false,
                    first,
                    narrow,
                    tight,
                    &theme,
                );
            }
            SettingKey::PhoneAccess => {
                return edge(div().py_3())
                    .child(self.sync_entry(cx))
                    .into_any_element();
            }
            SettingKey::McpKeys => {
                return edge(div().py_3())
                    .child(self.access_keys_editor(cx))
                    .into_any_element();
            }
            SettingKey::McpKeyless => {
                return setting_line(
                    item.name,
                    item.note,
                    self.keyless_editor(cx),
                    true,
                    first,
                    narrow,
                    tight,
                    &theme,
                );
            }
            SettingKey::McpHttp => {
                return edge(div().py_3())
                    .child(self.mcp_http_editor(cx))
                    .into_any_element();
            }
            SettingKey::Plugins => {
                return edge(div().py_3())
                    .child(self.plugins_editor(cx))
                    .into_any_element();
            }
            SettingKey::PluginFolders => {
                return setting_line(
                    item.name,
                    item.note,
                    self.plugin_folders_editor(cx).into_any_element(),
                    true,
                    first,
                    narrow,
                    tight,
                    &theme,
                );
            }
            _ => {}
        }
        use crate::state::PreviewPick as Pick;
        let look = crate::theme::look(cx);
        let reset = |id: &'static str, shown: bool| {
            button(id)
                .icon(app_icon("rotate-ccw"))
                .ghost()
                .small()
                .tooltip(say!("標準に戻す"))
                .when(!shown, |b| b.invisible().disabled(true))
        };
        let opener = |id: &'static str, text: String, cx: &mut Context<Self>| {
            row()
                .id(id)
                .w(CONTROL_WIDTH)
                .min_w_0()
                .h_8()
                .px_3()
                .gap_2()
                .rounded(feel::md())
                .border_1()
                .border_color(theme.input)
                .cursor_pointer()
                .text_sm()
                .lit(theme.accent, cx)
                .sunk(theme.primary.opacity(0.4), cx)
                .child(div().flex_1().truncate().child(text))
                .child(
                    app_icon("chevron-right")
                        .small()
                        .text_color(theme.muted_foreground),
                )
        };
        let slider = |id: &'static str, state: &Entity<SliderState>, name: &'static str| {
            div()
                .id(id)
                .w(CONTROL_WIDTH)
                .min_w_0()
                .child(Slider::new(state).accessibility_label(name))
                .test_support()
        };
        let control: AnyElement =
            match item.key {
                SettingKey::Themes
                | SettingKey::Layouts
                | SettingKey::Ai(_)
                | SettingKey::Download(_)
                | SettingKey::AlertTimed
                | SettingKey::AlertDate
                | SettingKey::AlertHour
                | SettingKey::People
                | SettingKey::CalDav
                | SettingKey::McpKeys
                | SettingKey::PhoneAccess
                | SettingKey::McpKeyless
                | SettingKey::McpHttp
                | SettingKey::Plugins
                | SettingKey::PluginFolders
                | SettingKey::Keys
                | SettingKey::PaneKeys => unreachable!(),
                SettingKey::SettingsArrange => row()
                    .gap_1()
                    .children(Arrange::ALL.into_iter().map(|arrange| {
                        chip(
                            ("settings-arrange", arrange as usize),
                            match arrange {
                                Arrange::Columns => say!("2段組"),
                                Arrange::Stacked => say!("1段"),
                                Arrange::Fold => say!("詳細を畳む"),
                                Arrange::Rows => say!("一覧を1行"),
                            },
                            self.settings_arrange == arrange,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_settings_arrange(arrange, cx)
                        }))
                        .test_support()
                    }))
                    .into_any_element(),
                SettingKey::LockNow => feel::gloss(
                    button("lock-now")
                        .icon(app_icon("lock"))
                        .label(say!("ロック"))
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_top_dialog(window, cx);
                            window.dispatch_action(Box::new(LockNow), cx)
                        })),
                )
                .into_any_element(),
                SettingKey::NewWindow => feel::gloss(
                    button("new-window")
                        .icon(app_icon("app-window"))
                        .label(say!("開く"))
                        .outline()
                        .small()
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(NewWindow), cx)),
                )
                .into_any_element(),
                SettingKey::Pomodoro => feel::gloss(
                    button("open-pomodoro")
                        .icon(app_icon("timer"))
                        .label(say!("開く"))
                        .outline()
                        .small()
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(crate::pomodoro::OpenPomodoro), cx)
                        }),
                )
                .into_any_element(),
                SettingKey::Timer => feel::gloss(
                    button("open-timer")
                        .icon(app_icon("alarm-clock"))
                        .label(say!("開く"))
                        .outline()
                        .small()
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(crate::timer::OpenTimer), cx)
                        }),
                )
                .into_any_element(),
                SettingKey::Scene => {
                    let scene = crate::theme::scene(cx);
                    let has_scene = scene != crate::theme::Scene::None;
                    row()
                        .gap_1()
                        .child(
                            opener("scene-open", scene.label(), cx)
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.open_scene_picker(cx)
                                }))
                                .test_support(),
                        )
                        .child(feel::gloss_when(
                            has_scene,
                            reset("scene-reset", has_scene).on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.set_scene(crate::theme::Scene::None, window, cx)
                                },
                            )),
                        ))
                        .into_any_element()
                }
                SettingKey::Clear => row()
                    .gap_1()
                    .child(slider("clear-slider", &self.clear_slider, say!("透明度")))
                    .child(reset("clear-reset", false).placeholder())
                    .into_any_element(),
                SettingKey::Blur => row()
                    .gap_1()
                    .child(slider("blur-slider", &self.blur_slider, say!("ぼかし")))
                    .child(reset("blur-reset", false).placeholder())
                    .into_any_element(),
                SettingKey::Font | SettingKey::MonoFont => {
                    let mono = item.key == SettingKey::MonoFont;
                    let (open, clear) = if mono {
                        ("mono-font-open", "mono-font-reset")
                    } else {
                        ("font-open", "font-reset")
                    };
                    let chosen = if mono {
                        crate::theme::mono_fonts(cx).is_some()
                    } else {
                        !look.fonts.is_empty()
                    };
                    row()
                        .gap_1()
                        .child(
                            opener(open, self.font_list(mono, cx).join(", "), cx)
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.open_font_picker(mono, window, cx)
                                }))
                                .test_support(),
                        )
                        .child(reset(clear, chosen).on_click(
                            cx.listener(move |this, _, _, cx| this.reset_fonts(mono, cx)),
                        ))
                        .into_any_element()
                }
                SettingKey::Color(slot) => {
                    let ix = crate::theme::Slot::ALL
                        .iter()
                        .position(|s| *s == slot)
                        .unwrap_or(0);
                    let id = ["accent-reset", "light-reset", "dark-reset"][ix];
                    row()
                        .gap_1()
                        .child(
                            div()
                                .id(("color-open", ix))
                                .child(
                                    ColorPicker::new(&self.color_pickers[ix])
                                        .accessibility_label(slot.label())
                                        .small(),
                                )
                                .test_support(),
                        )
                        .child(feel::gloss_when(
                            look.color(slot).is_some(),
                            reset(id, look.color(slot).is_some()).on_click(cx.listener(
                                move |this, _, window, cx| this.set_color(slot, None, window, cx),
                            )),
                        ))
                        .into_any_element()
                }
                SettingKey::TextZoom => {
                    let zoom = crate::theme::text_zoom(cx);
                    let step = |id: &'static str, icon: &'static str, tip: &'static str| {
                        button(id).icon(app_icon(icon)).ghost().small().tooltip(tip)
                    };
                    row()
                        .gap_1()
                        .child(
                            step("text-smaller", "minus", say!("縮小"))
                                .disabled(zoom == zoom.smaller())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_text_zoom(zoom.smaller(), cx)
                                })),
                        )
                        .child(
                            div()
                                .id("text-zoom")
                                .min_w(px(52.))
                                .text_sm()
                                .text_center()
                                .mono_font(cx)
                                .child(zoom.label()),
                        )
                        .child(
                            step("text-larger", "plus", say!("拡大"))
                                .disabled(zoom == zoom.larger())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_text_zoom(zoom.larger(), cx)
                                })),
                        )
                        .child(
                            reset("text-zoom-reset", zoom != Default::default()).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.set_text_zoom(Default::default(), cx)
                                }),
                            ),
                        )
                        .into_any_element()
                }
                SettingKey::Density => row()
                    .flex_wrap()
                    .justify_end()
                    .gap_1()
                    .children(crate::theme::Density::ALL.into_iter().enumerate().map(
                        |(ix, density)| {
                            chip(
                                ("density", ix),
                                density.label(),
                                crate::theme::density(cx) == density,
                                cx,
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.set_density(density, cx)
                            }))
                            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                                this.preview_hover(Pick::Density(density), *on, cx)
                            }))
                            .test_support()
                        },
                    ))
                    .child(reset("density-reset", false).placeholder())
                    .into_any_element(),
                SettingKey::TaskStatus
                | SettingKey::TaskPriority
                | SettingKey::TaskAssignee
                | SettingKey::TaskDue
                | SettingKey::TaskWorkspace
                | SettingKey::TaskRemember
                | SettingKey::TaskAllDone
                | SettingKey::TimeBasis
                | SettingKey::StatsPeriod
                | SettingKey::StatsWeek
                | SettingKey::WorkspaceFirst
                | SettingKey::WorkspaceAiIcon
                | SettingKey::WorkspaceSettings => self.pref_control(item.key, cx),
                SettingKey::AppNameShown | SettingKey::AppName | SettingKey::AppIcon => {
                    self.app_look_control(item.key, cx)
                }
                SettingKey::Language => self.language_control(cx),
                SettingKey::DueFormat => {
                    row()
                        .flex_wrap()
                        .justify_end()
                        .gap_1()
                        .children(view::DueFormat::ALL.into_iter().enumerate().map(
                            |(ix, format)| {
                                chip(
                                    ("due-format", ix),
                                    format.label(),
                                    crate::theme::due_format(cx) == format,
                                    cx,
                                )
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.set_due_format(format, cx)
                                }))
                                .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                                    this.preview_hover(Pick::Due(format), *on, cx)
                                }))
                                .test_support()
                            },
                        ))
                        .child(reset("due-format-reset", false).placeholder())
                        .into_any_element()
                }
                SettingKey::ChatTime => row()
                    .flex_wrap()
                    .justify_end()
                    .gap_1()
                    .children(
                        view::ChatTime::ALL
                            .into_iter()
                            .enumerate()
                            .map(|(ix, kind)| {
                                chip(
                                    ("chat-time", ix),
                                    kind.label(),
                                    crate::theme::chat_time(cx) == kind,
                                    cx,
                                )
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.set_chat_time(kind, cx)
                                }))
                                .test_support()
                            }),
                    )
                    .child(reset("chat-time-reset", false).placeholder())
                    .into_any_element(),
                SettingKey::Feel => {
                    row()
                        .flex_wrap()
                        .justify_end()
                        .gap_1()
                        .children(crate::theme::Feel::ALL.into_iter().enumerate().map(
                            |(ix, feel)| {
                                chip(
                                    ("feel", ix),
                                    feel.label(),
                                    crate::theme::feel(cx) == feel,
                                    cx,
                                )
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.set_feel(feel, cx)
                                }))
                                .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                                    this.preview_hover(Pick::Feel(feel), *on, cx)
                                }))
                                .test_support()
                            },
                        ))
                        .child(reset("feel-reset", false).placeholder())
                        .into_any_element()
                }
                SettingKey::Cards => row()
                    .gap_1()
                    .child({
                        let on = crate::theme::cards(cx);
                        div()
                            .id("cards-preview")
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                this.preview_hover(Pick::Cards(!on), *hovered, cx)
                            }))
                            .child(on_off(
                                on,
                                Switch::new("cards-switch").checked(on).on_click(
                                    cx.listener(|this, on: &bool, _, cx| this.set_cards(*on, cx)),
                                ),
                                cx,
                            ))
                    })
                    .child(reset("cards-reset", false).placeholder())
                    .into_any_element(),
                SettingKey::Float => row()
                    .gap_1()
                    .child({
                        let on = crate::theme::floating(cx);
                        div()
                            .id("float-preview")
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                this.preview_hover(Pick::Float(!on), *hovered, cx)
                            }))
                            .child(on_off(
                                on,
                                Switch::new("float-switch").checked(on).on_click(
                                    cx.listener(|this, on: &bool, _, cx| {
                                        this.set_floating(*on, cx)
                                    }),
                                ),
                                cx,
                            ))
                    })
                    .child(reset("float-reset", false).placeholder())
                    .into_any_element(),
                SettingKey::NoticeKeep => row()
                    .flex_wrap()
                    .justify_end()
                    .gap_1()
                    .children(
                        malakt_core::notice::NoticeKeep::ALL
                            .into_iter()
                            .enumerate()
                            .map(|(ix, keep)| {
                                chip(
                                    ("notice-keep", ix),
                                    keep.label(),
                                    self.notice_keep(cx) == keep,
                                    cx,
                                )
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.set_notice_keep(keep, cx)
                                }))
                                .test_support()
                            }),
                    )
                    .into_any_element(),
                SettingKey::DoneOn => {
                    let on = self.done_notices(cx).enabled;
                    on_off(
                        on,
                        Switch::new("done-switch").checked(on).on_click(cx.listener(
                            |this, on: &bool, _, cx| {
                                let mut notices = this.done_notices(cx);
                                notices.enabled = *on;
                                this.set_done_notices(&notices, cx);
                            },
                        )),
                        cx,
                    )
                }
                SettingKey::DoneWhen => {
                    use malakt_core::done_notice::When;
                    let view = cx.entity().downgrade();
                    let when = self.done_notices(cx).when;
                    menu_choice("done-when", when.label().into(), &theme)
                        .pop_menu(move |mut menu, _, _| {
                            for option in When::ALL {
                                let view = view.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(option.label())
                                        .checked(when == option)
                                        .on_click(move |_, _, cx| {
                                            let _ = view.update(cx, |this, cx| {
                                                let mut notices = this.done_notices(cx);
                                                notices.when = option;
                                                this.set_done_notices(&notices, cx);
                                            });
                                        }),
                                );
                            }
                            menu
                        })
                        .into_any_element()
                }
                SettingKey::DoneRoles => {
                    let roles = self.done_notices(cx).roles;
                    row()
                        .gap_1()
                        .justify_end()
                        .children(malakt_core::Role::ALL.into_iter().enumerate().map(
                            |(ix, role)| {
                                chip(("done-role", ix), role.code(), roles.contains(role), cx)
                                    .tooltip(move |window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(role.label())
                                            .build(window, cx)
                                    })
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        this.toggle_done_role(role, cx);
                                    }))
                                    .test_support()
                            },
                        ))
                        .child(
                            reset(
                                "done-roles-reset",
                                roles != malakt_core::done_notice::all_roles(),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                let mut notices = this.done_notices(cx);
                                notices.roles = malakt_core::done_notice::all_roles();
                                this.set_done_notices(&notices, cx);
                            })),
                        )
                        .into_any_element()
                }
                SettingKey::DonePeople | SettingKey::DoneWorkspaces => {
                    let people = item.key == SettingKey::DonePeople;
                    let notices = self.done_notices(cx);
                    let muted = if people {
                        notices.muted_people.len()
                    } else {
                        notices.muted_workspaces.len()
                    };
                    let text = match (people, muted) {
                        (true, 0) => say!("全員").to_owned(),
                        (false, 0) => say!("すべて").to_owned(),
                        (true, n) => say!("{n} 人を除く", n),
                        (false, n) => say!("{n} 個を除く", n),
                    };
                    let (id, reset_id) = if people {
                        ("done-people-open", "done-people-reset")
                    } else {
                        ("done-workspaces-open", "done-workspaces-reset")
                    };
                    row()
                        .gap_1()
                        .child(
                            opener(id, text, cx)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.open_done_picker(people, cx)
                                }))
                                .test_support(),
                        )
                        .child(reset(reset_id, muted > 0).on_click(cx.listener(
                            move |this, _, _, cx| {
                                let mut notices = this.done_notices(cx);
                                if people {
                                    notices.muted_people.clear();
                                } else {
                                    notices.muted_workspaces.clear();
                                }
                                this.set_done_notices(&notices, cx);
                            },
                        )))
                        .into_any_element()
                }
                SettingKey::LockOn => {
                    let on = self.lock_enabled(cx);
                    let busy = self.verifying(cx);
                    row()
                        .gap_1()
                        .flex_none()
                        .when(busy, |d| d.opacity(0.5))
                        .child(
                            chip("lock-none", say!("なし"), !on, cx)
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    if on {
                                        this.disable_lock(window, cx)
                                    }
                                }))
                                .test_support(),
                        )
                        .child(
                            chip("lock-passkey", say!("パスキー"), on, cx)
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    if !on {
                                        this.enable_lock(window, cx)
                                    }
                                }))
                                .test_support(),
                        )
                        .into_any_element()
                }
                SettingKey::AutoLock => {
                    let view = cx.entity().downgrade();
                    let auto = self.auto_lock(cx);
                    menu_choice("auto-lock", auto_lock_label(auto).into(), &theme)
                        .pop_menu(move |mut menu, _, _| {
                            let options = std::iter::once(None)
                                .chain(malakt_core::lock::AUTO_CHOICES.into_iter().map(Some));
                            for minutes in options {
                                let view = view.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(auto_lock_label(minutes))
                                        .checked(auto == minutes)
                                        .on_click(move |_, _, cx| {
                                            let _ = view.update(cx, |this, cx| {
                                                this.set_auto_lock(minutes, cx);
                                            });
                                        }),
                                );
                            }
                            menu
                        })
                        .into_any_element()
                }
                SettingKey::LockBot => {
                    let on = self.lock_screen_bot(cx);
                    on_off(
                        on,
                        Switch::new("lock-bot-switch")
                            .checked(on)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.set_lock_screen_bot(*on, cx);
                            })),
                        cx,
                    )
                }
                SettingKey::LockedNotices => {
                    let view = cx.entity().downgrade();
                    let notices = self.locked_notices(cx);
                    menu_choice("locked-notices", notices.label().into(), &theme)
                        .pop_menu(move |mut menu, _, _| {
                            for option in malakt_core::lock::LockedNotices::ALL {
                                let view = view.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(option.label())
                                        .checked(notices == option)
                                        .on_click(move |_, _, cx| {
                                            let _ = view.update(cx, |this, cx| {
                                                this.set_locked_notices(option, cx);
                                            });
                                        }),
                                );
                            }
                            menu
                        })
                        .into_any_element()
                }
                SettingKey::Reminders => {
                    let on = crate::reminders::enabled(cx);
                    on_off(
                        on,
                        Switch::new("reminders-switch").checked(on).on_click(
                            cx.listener(|this, _: &bool, _, cx| this.toggle_reminders(cx)),
                        ),
                        cx,
                    )
                }
                SettingKey::TabsBeside => {
                    let on = crate::term::shared(cx).read(cx).tabs_beside;
                    on_off(
                        on,
                        Switch::new("tabs-beside-switch")
                            .checked(on)
                            .on_click(cx.listener(|_, on: &bool, _, cx| {
                                let on = *on;
                                crate::term::shared(cx)
                                    .update(cx, |terms, cx| terms.set_tabs_beside(on, cx));
                                cx.notify();
                            })),
                        cx,
                    )
                }
                SettingKey::Autostart => {
                    let on = crate::autostart::enabled(cx);
                    on_off(
                        on,
                        Switch::new("autostart-switch").checked(on).on_click(
                            cx.listener(|this, _: &bool, _, cx| this.toggle_autostart(cx)),
                        ),
                        cx,
                    )
                }
                SettingKey::Version => row()
                    .gap_2()
                    .items_center()
                    .child(
                        crate::build_label::build_label("app-version", "", cx)
                            .text_sm()
                            .text_color(theme.muted_foreground),
                    )
                    .children(update_button(cx))
                    .into_any_element(),
                SettingKey::AutoUpdate => {
                    let on = crate::update::enabled(cx);
                    on_off(
                        on,
                        Switch::new("auto-update-switch").checked(on).on_click(
                            cx.listener(|this, _: &bool, _, cx| this.toggle_auto_update(cx)),
                        ),
                        cx,
                    )
                }
                SettingKey::EarlyUpdate => {
                    let on = crate::update::early(cx);
                    on_off(
                        on,
                        Switch::new("early-update-switch").checked(on).on_click(
                            cx.listener(|this, _: &bool, _, cx| this.toggle_early_update(cx)),
                        ),
                        cx,
                    )
                }
                SettingKey::SmartUpdate => {
                    let on = crate::update::smart(cx);
                    on_off(
                        on,
                        Switch::new("smart-update-switch").checked(on).on_click(
                            cx.listener(|this, _: &bool, _, cx| this.toggle_smart_update(cx)),
                        ),
                        cx,
                    )
                }
                SettingKey::Export => feel::gloss(
                    button("export-all")
                        .label(say!("エクスポート"))
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.export(window, cx))),
                )
                .into_any_element(),
                SettingKey::Import => feel::gloss(
                    button("import-all")
                        .label(say!("インポート"))
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.import(window, cx))),
                )
                .into_any_element(),
                SettingKey::BrowserData => {
                    let size = crate::term::shared(cx).read(cx).usage;
                    row()
                        .gap_3()
                        .child(
                            div()
                                .id("browser-usage")
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(match size {
                                    Some(size) => view::format_bytes(size),
                                    None => "…".to_owned(),
                                })
                                .test_support(),
                        )
                        .child(feel::gloss(
                            button("browser-clear")
                                .label(say!("消す"))
                                .outline()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sub_modal = Some(SubModal::ClearBrowser);
                                    cx.notify();
                                })),
                        ))
                        .into_any_element()
                }
            };
        setting_line(
            item.name, item.note, control, false, first, narrow, tight, &theme,
        )
    }

    fn due_alert_row(&self, item: &Setting, timed: bool, cx: &mut Context<Self>) -> Div {
        use malakt_core::alert;
        let standard = self.due_alert_standard(cx);
        let (choices, label) = alert_kind(timed);
        let (chosen, base, prefix, reset_id) = if timed {
            (
                standard.timed,
                alert::STANDARD_TIMED,
                "alert-timed",
                "alert-timed-reset",
            )
        } else {
            (
                standard.date,
                alert::STANDARD_DATE,
                "alert-date",
                "alert-date-reset",
            )
        };
        let changed = chosen != base;
        let chips = row()
            .gap_1()
            .flex_wrap()
            .children(choices.iter().copied().enumerate().map(|(ix, value)| {
                chip((prefix, ix), label(value), chosen.contains(&value), cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if timed {
                            this.toggle_due_alert_timed(value, cx);
                        } else {
                            this.toggle_due_alert_date(value, cx);
                        }
                    }))
                    .test_support()
            }));
        let reset = feel::gloss_when(
            changed,
            button(reset_id)
                .icon(app_icon("rotate-ccw"))
                .ghost()
                .small()
                .tooltip(say!("標準に戻す"))
                .when(!changed, |b| b.invisible().disabled(true))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if timed {
                        this.set_due_alert_timed(base, cx);
                    } else {
                        this.set_due_alert_date(base, cx);
                    }
                })),
        );
        self.titled_chips(item.name, reset, chips)
    }

    fn due_hour_row(&self, item: &Setting, cx: &mut Context<Self>) -> Div {
        use malakt_core::alert;
        let hour = self.due_alert_standard(cx).hour;
        let changed = hour != alert::STANDARD_HOUR;
        let chips =
            row()
                .gap_1()
                .flex_wrap()
                .children(alert::HOUR_CHOICES.into_iter().enumerate().map(|(ix, h)| {
                    chip(("alert-hour", ix), alert::hour_label(h), hour == h, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_due_alert_hour(h, cx);
                        }))
                        .test_support()
                }));
        let reset = feel::gloss_when(
            changed,
            button("alert-hour-reset")
                .icon(app_icon("rotate-ccw"))
                .ghost()
                .small()
                .tooltip(say!("標準に戻す"))
                .when(!changed, |b| b.invisible().disabled(true))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_due_alert_hour(alert::STANDARD_HOUR, cx);
                })),
        );
        self.titled_chips(item.name, reset, chips)
    }

    fn titled_chips(&self, name: &'static str, reset: impl IntoElement, chips: Div) -> Div {
        col()
            .map(|d| {
                if self.settings_arrange == Arrange::Columns {
                    d.py_2()
                } else {
                    d.py_4()
                }
            })
            .gap_2()
            .child(
                row()
                    .gap_4()
                    .child(div().flex_1().min_w_0().text_sm().child(name))
                    .child(reset),
            )
            .child(chips)
    }

    fn preset_tiles(&self, own: bool, cx: &mut Context<Self>) -> Div {
        use crate::theme::{Preset, Scene};
        let theme = cx.theme().clone();
        let now = crate::theme::current("", cx);
        let frame = |id: ElementId, selected: bool| {
            col()
                .id(id)
                .w(PRESET_WIDTH)
                .gap_1()
                .p_1()
                .rounded(feel::lg())
                .cursor_pointer()
                .border_2()
                .border_color(if selected {
                    theme.primary
                } else {
                    theme.transparent
                })
                .lit(theme.accent, cx)
                .sunk(theme.primary.opacity(0.4), cx)
        };
        let picture = |preset: &Preset| {
            let dark = preset.dark(theme.is_dark());
            let (accent, page) = preset.swatch(dark);
            let (accent, page) = (crate::theme::hsla_of(accent), crate::theme::hsla_of(page));
            let ink = if dark {
                gpui_kit::white()
            } else {
                gpui_kit::black()
            };
            let image = scene_thumbnail(&preset.scene, dark);
            let seen = image.is_some() || matches!(preset.scene, Scene::File(_));
            let panel = if seen {
                page.opacity(1. - f32::from(preset.clear) / 100.)
            } else {
                page.blend(ink.opacity(0.06))
            };
            let inset = if preset.floating { px(6.) } else { px(0.) };
            let radius = if preset.floating { px(4.) } else { px(0.) };
            let part = |fill: Hsla| div().rounded(radius).bg(fill);
            div()
                .relative()
                .h(px(56.))
                .rounded(feel::md())
                .overflow_hidden()
                .border_1()
                .border_color(theme.border)
                .bg(page)
                .children(image.map(|image| {
                    img(image)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                }))
                .when(matches!(preset.scene, Scene::File(_)), |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(app_icon("image").text_color(ink.opacity(0.5))),
                    )
                })
                .child(
                    row()
                        .absolute()
                        .inset(inset)
                        .items_stretch()
                        .gap(inset.min(px(3.)).max(px(1.)))
                        .child(part(panel).w(px(22.)))
                        .child(
                            part(panel).flex_1().p(px(5.)).child(
                                col()
                                    .gap(px(4.))
                                    .child(div().w(px(26.)).h(px(5.)).rounded_full().bg(accent))
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(3.))
                                            .rounded_full()
                                            .bg(ink.opacity(0.45)),
                                    )
                                    .child(
                                        div()
                                            .w(relative(0.6))
                                            .h(px(3.))
                                            .rounded_full()
                                            .bg(ink.opacity(0.3)),
                                    ),
                            ),
                        ),
                )
        };
        let name = |text: SharedString| div().h_6().px_1().text_sm().truncate().child(text);
        let mut tiles = row().w_full().flex_none().flex_wrap().items_start().gap_1();
        for (ix, preset) in Preset::recommended_with(&self.fonts)
            .into_iter()
            .enumerate()
        {
            let selected = preset.same_look(&now);
            tiles = tiles.child(
                frame(("preset", ix).into(), selected)
                    .child(picture(&preset))
                    .child(name(preset.name.clone().into()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.apply_preset(&preset, window, cx)
                    }))
                    .test_support(),
            );
        }
        if !own {
            return tiles;
        }
        for (ix, preset) in self.own_presets.iter().enumerate() {
            let group = SharedString::from(format!("own-preset-{ix}"));
            let label = if self.preset_naming == Some(ix) {
                div()
                    .h_6()
                    .on_mouse_down_out(
                        cx.listener(|this, _, window, cx| this.save_preset_name(window, cx)),
                    )
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Input::new(&self.inputs.preset_name)
                            .id("preset-input")
                            .aria_label(say!("テーマの名前"))
                            .text_sm()
                            .h_6()
                            .bg(theme.background)
                            .border_color(theme.ring)
                            .px_1(),
                    )
                    .into_any_element()
            } else {
                name(preset.name.clone().into())
                    .id(("own-preset-name", ix))
                    .rounded_sm()
                    .lit(theme.muted, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.rename_preset(ix, window, cx)
                    }))
                    .test_support()
                    .into_any_element()
            };
            let chosen = preset.clone();
            tiles = tiles.child(
                frame(("own-preset", ix).into(), preset.same_look(&now))
                    .group(group.clone())
                    .relative()
                    .child(picture(preset))
                    .child(label)
                    .child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .right(px(6.))
                            .rounded(feel::md())
                            .bg(theme.background)
                            .opacity(0.)
                            .group_hover(group, |s| s.opacity(1.))
                            .child(feel::gloss(
                                button(("own-preset-delete", ix))
                                    .icon(app_icon("trash"))
                                    .ghost()
                                    .small()
                                    .tooltip(say!("削除"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.delete_preset(ix, cx)
                                    })),
                            )),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.apply_preset(&chosen, window, cx)
                    }))
                    .test_support(),
            );
        }
        tiles.child(
            frame("preset-save".into(), false)
                .child(
                    div()
                        .h(px(56.))
                        .rounded(feel::md())
                        .border_1()
                        .border_dashed()
                        .border_color(theme.input)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(app_icon("plus").text_color(theme.muted_foreground)),
                )
                .child(name(say!("今のテーマを保存").into()))
                .on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.save_preset(window, cx)),
                )
                .test_support(),
        )
    }

    fn layout_tiles(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let chat = self.ai_docked(cx);
        let line = |width: f32| {
            div()
                .w(relative(width))
                .h(px(3.))
                .rounded_full()
                .bg(theme.muted_foreground.opacity(0.5))
        };
        let part = |round: bool| {
            col()
                .p(px(4.))
                .gap(px(3.))
                .bg(theme.background)
                .border_1()
                .border_color(theme.border)
                .when(round, |d| d.rounded(px(4.)))
        };
        let picture = |layout: &crate::theme::Layout| {
            let float = layout.floating;
            let list = if layout.cards {
                col()
                    .flex_1()
                    .p(px(3.))
                    .gap(px(3.))
                    .children((0..3).map(|_| part(true).child(line(0.7))))
            } else {
                part(float)
                    .flex_1()
                    .child(line(0.8))
                    .child(line(0.6))
                    .child(line(0.7))
                    .child(line(0.5))
            };
            let side = |accent: bool| {
                part(float)
                    .w(px(30.))
                    .child(
                        div()
                            .w(relative(0.7))
                            .h(px(4.))
                            .rounded_full()
                            .bg(if accent {
                                theme.primary
                            } else {
                                theme.muted_foreground.opacity(0.5)
                            }),
                    )
                    .child(line(1.))
                    .child(line(0.8))
            };
            row()
                .relative()
                .h(px(56.))
                .items_stretch()
                .rounded(feel::md())
                .overflow_hidden()
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted)
                .when(float, |d| d.p(px(5.)).gap(px(4.)))
                .child(list)
                .when(!layout.overlay, |d| d.child(side(true)))
                .when(layout.chat == Some(true), |d| d.child(side(false)))
                .when(layout.overlay, |d| {
                    d.child(
                        side(true)
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right_0()
                            .w(px(44.))
                            .elevate(Elevation::High, cx),
                    )
                })
        };
        let mut tiles = row().w_full().flex_none().flex_wrap().items_start().gap_1();
        for (ix, layout) in crate::theme::Layout::PATTERNS.into_iter().enumerate() {
            tiles = tiles.child(
                col()
                    .id(("layout", ix))
                    .w(PRESET_WIDTH)
                    .gap_1()
                    .p_1()
                    .rounded(feel::lg())
                    .cursor_pointer()
                    .border_2()
                    .border_color(if layout.shown(chat, cx) {
                        theme.primary
                    } else {
                        theme.transparent
                    })
                    .lit(theme.accent, cx)
                    .sunk(theme.primary.opacity(0.4), cx)
                    .child(picture(&layout))
                    .child(
                        div()
                            .h_6()
                            .px_1()
                            .text_sm()
                            .truncate()
                            .child(malakt_words::tell(layout.name)),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.apply_layout(&layout, window, cx)
                    }))
                    .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                        this.preview_hover(crate::state::PreviewPick::Layout(ix), *on, cx)
                    }))
                    .test_support(),
            );
        }
        tiles
    }

    fn font_picker(&self, mono: bool, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let chosen = self.font_list(mono, cx);
        let only = chosen.len() == 1;
        let drag = self.font_drag.clone().filter(|d| d.mono == mono);
        let mut chain = col().id("font-chain").gap_1();
        for (ix, name) in chosen.iter().enumerate() {
            let missing = !crate::fonts::is_installed(name, cx);
            let dragged = drag.as_ref().is_some_and(|d| d.moved && d.from == ix);
            let mark = drag
                .as_ref()
                .filter(|d| d.moved && d.over == Some(ix) && d.from != ix)
                .map(|d| d.from < ix);
            let row_name = name.clone();
            let line = |below: bool| {
                div()
                    .absolute()
                    .left_2()
                    .right_2()
                    .h(px(2.))
                    .rounded_full()
                    .bg(theme.ring)
                    .when(below, |d| d.bottom(px(-3.)))
                    .when(!below, |d| d.top(px(-3.)))
            };
            let item = row()
                .id(("font-chain-row", ix))
                .relative()
                .w_full()
                .h(px(40.))
                .pl_2()
                .pr_1()
                .gap_2()
                .rounded(feel::md())
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .cursor_grab()
                .when(dragged, |d| d.opacity(0.4))
                .lit(theme.accent.opacity(0.6), cx)
                .child(
                    app_icon("grip-vertical")
                        .small()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .w(px(16.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child((ix + 1).to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(name.clone())
                        .when(missing, |d| {
                            d.text_color(theme.muted_foreground).line_through()
                        })
                        .child(name.clone()),
                )
                .when(missing, |d| {
                    d.child(
                        div()
                            .id(("font-missing", ix))
                            .child(
                                app_icon("triangle-exclamation-point")
                                    .small()
                                    .text_color(theme.warning),
                            )
                            .tooltip(|window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(say!(
                                    "この PC にありません"
                                ))
                                .build(window, cx)
                            }),
                    )
                })
                .when(!only, |d| {
                    d.child(
                        remove_x(
                            ("font-remove", ix),
                            say!("外す"),
                            cx.listener(move |this, _, _, cx| this.remove_font(mono, ix, cx)),
                            cx,
                        )
                        .test_support(),
                    )
                })
                .when_some(mark, |d, below| d.child(line(below)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        this.font_drag = Some(crate::state::FontDrag {
                            mono,
                            from: ix,
                            start_y: f32::from(event.position.y),
                            moved: false,
                            over: None,
                        });
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                    if let Some(drag) = &mut this.font_drag {
                        if drag.moved && drag.over != Some(ix) {
                            drag.over = Some(ix);
                            cx.notify();
                        }
                    }
                }))
                .test_support();
            chain = chain.child(item.with_animation(
                SharedString::from(format!("font-in-{row_name}")),
                appear(200),
                |d, t| d.opacity(t).top(px(-6. * (1. - t))),
            ));
        }
        let chain = chain.when(drag.is_some(), |d| {
            d.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    this.finish_font_drag(cx);
                } else if let Some(drag) = &mut this.font_drag {
                    if !drag.moved && (f32::from(event.position.y) - drag.start_y).abs() > 6. {
                        drag.moved = true;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_font_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_font_drag(cx)),
            )
        });
        let found = self.found_fonts(cx);
        let none_found = found.is_empty();
        let count = found.len();
        let list = uniform_list(
            "font-list",
            count,
            cx.processor(move |_, range: Range<usize>, _, cx| {
                let theme = cx.theme().clone();
                range
                    .map(|ix| {
                        let name = found[ix].clone();
                        let selected = chosen.contains(&name);
                        row()
                            .id(("font", ix))
                            .group("font-row")
                            .w_full()
                            .h(px(40.))
                            .px_3()
                            .gap_2()
                            .rounded(feel::md())
                            .cursor_pointer()
                            .lit(theme.accent.opacity(0.6), cx)
                            .sunk(theme.primary.opacity(0.4), cx)
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .font_family(name.clone())
                                    .child(name.clone()),
                            )
                            .child(if selected {
                                app_icon("check").small().text_color(theme.primary)
                            } else {
                                app_icon("plus").small().text_color(theme.muted_foreground)
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.toggle_font(mono, &name, cx)
                            }))
                            .test_support()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.font_scroll)
        .pr_4()
        .size_full();
        col()
            .gap_3()
            .child(chain)
            .child(div().h(px(1.)).bg(theme.border))
            .child(
                Input::new(&self.inputs.font_search)
                    .id("font-search")
                    .aria_label(say!("フォントを検索"))
                    .prefix(app_icon("search").small())
                    .cleanable(true),
            )
            .child(
                div()
                    .relative()
                    .h(px(300.))
                    .child(crate::scroll::area("font-list", &self.font_scroll, list))
                    .vertical_scrollbar(&self.font_scroll)
                    .when(none_found, |d| {
                        d.child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(say!("見つかりません。")),
                        )
                    }),
            )
    }

    fn done_picker(&self, people: bool, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let notices = self.done_notices(cx);
        let items: Vec<(Id, String, usize, bool)> = if people {
            self.people
                .iter()
                .filter(|p| !p.is_self)
                .map(|p| {
                    let on = !notices.muted_people.contains(&p.id);
                    (p.id.clone(), p.name.clone(), 0, on)
                })
                .collect()
        } else {
            crate::state::build_tree(&self.workspaces, &std::collections::HashSet::new())
                .into_iter()
                .map(|r| {
                    let w = &self.workspaces[r.index];
                    let mut on = true;
                    let mut at = Some(w);
                    while let Some(here) = at {
                        if notices.muted_workspaces.contains(&here.id) {
                            on = false;
                            break;
                        }
                        at = here
                            .parent_id
                            .as_deref()
                            .and_then(|p| self.workspaces.iter().find(|w| w.id == p));
                    }
                    (w.id.clone(), w.name.clone(), r.depth, on)
                })
                .collect()
        };
        let empty = items.is_empty();
        let list = col()
            .id("done-pick-list")
            .gap_0p5()
            .children(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(ix, (id, name, depth, on))| {
                        row()
                            .id(("done-pick", ix))
                            .w_full()
                            .h(px(36.))
                            .pl(px(12. + 16. * depth as f32))
                            .pr_3()
                            .gap_2()
                            .rounded(feel::md())
                            .cursor_pointer()
                            .lit(theme.accent.opacity(0.6), cx)
                            .sunk(theme.primary.opacity(0.4), cx)
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .child(
                                app_icon("check")
                                    .small()
                                    .text_color(theme.primary)
                                    .when(!on, |i| i.invisible()),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if people {
                                    this.toggle_done_person(&id, cx);
                                } else {
                                    this.toggle_done_workspace(&id, cx);
                                }
                            }))
                            .test_support()
                    }),
            )
            .max_h(px(400.))
            .overflow_y_scrollbar();
        col().gap_3().child(list).when(empty, |d| {
            d.child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(if people {
                        say!("ほかの担当者はいません。")
                    } else {
                        say!("ワークスペースはありません。")
                    }),
            )
        })
    }

    fn scene_picker(&self, cx: &mut Context<Self>) -> Div {
        use crate::theme::Scene;
        let theme = cx.theme().clone();
        let dark = theme.is_dark();
        let current = crate::theme::scene(cx);
        let tile = |id: ElementId, selected: bool, picture: AnyElement, label: String| {
            col()
                .id(id)
                .w(px(152.))
                .gap_1()
                .p_1()
                .rounded(feel::lg())
                .cursor_pointer()
                .border_2()
                .border_color(if selected {
                    theme.primary
                } else {
                    theme.transparent
                })
                .lit(theme.accent, cx)
                .sunk(theme.primary.opacity(0.4), cx)
                .child(
                    div()
                        .h(px(80.))
                        .rounded(feel::md())
                        .overflow_hidden()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.muted)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(picture),
                )
                .child(div().text_sm().truncate().child(label))
        };
        let mut tiles = row().flex_wrap().items_start().gap_2();
        for (ix, scene) in Scene::BUNDLED.into_iter().enumerate() {
            let picture = match scene_thumbnail(&scene, dark) {
                Some(image) => img(image)
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => app_icon("x")
                    .text_color(theme.muted_foreground)
                    .into_any_element(),
            };
            let chosen = scene.clone();
            tiles = tiles.child(
                tile(
                    ("scene", ix).into(),
                    current == scene,
                    picture,
                    scene.label(),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.set_scene(chosen.clone(), window, cx)
                }))
                .test_support(),
            );
        }
        let own = matches!(current, Scene::File(_));
        let label = if own {
            current.label()
        } else {
            say!("画像を選ぶ").to_owned()
        };
        let picture = match (own, crate::theme::backdrop(cx)) {
            (true, Some(backdrop)) => img(backdrop.image.clone())
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            _ => app_icon("upload")
                .text_color(theme.muted_foreground)
                .into_any_element(),
        };
        tiles =
            tiles.child(
                tile("scene-file".into(), own, picture, label)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.pick_scene_file(window, cx)
                    }))
                    .test_support(),
            );
        col()
            .gap_3()
            .rounded(feel::md())
            .drag_over::<ExternalPaths>(drop_tint)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths.paths().first() {
                    this.set_scene(Scene::File(path.clone()), window, cx);
                }
            }))
            .child(tiles)
            .when_some(self.error.clone(), |d, error| {
                d.child(div().text_sm().text_color(theme.danger).child(error))
            })
    }

    fn workspace_options(&self, cx: &mut Context<Self>) -> Div {
        let mut list = col().gap_1().child(
            chip("move-unfiled", say!("未所属"), false, cx)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.move_tasks_to(None, cx)))
                .test_support(),
        );
        let all = crate::state::build_tree(&self.workspaces, &Default::default());
        for (ix, node) in all.iter().enumerate() {
            let ws = &self.workspaces[node.index];
            let id = ws.id.clone();
            list = list.child(
                div().pl(px(14.) * node.depth as f32).child(
                    chip(("move-to", ix), ws.name.clone(), false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.move_tasks_to(Some(id.clone()), cx)
                        }))
                        .test_support(),
                ),
            );
        }
        div().child(
            div()
                .id("move-options")
                .max_h(px(320.))
                .overflow_y_scrollbar()
                .child(list),
        )
    }

    fn place_modal(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.modal != Modal::None).then(|| {
            self.parts
                .place(PART_MODAL, draw_modal, over_everything(), cx)
        })
    }

    fn language_control(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let chosen = crate::language::chosen(cx);
        let grown = malakt_words::grown();
        let query = if grown {
            let typed = self.inputs.language_search.read(cx).value();
            typed.trim().to_lowercase()
        } else {
            String::new()
        };
        let system = (None, say!("システムに合わせる").to_owned());
        let each = malakt_words::languages()
            .into_iter()
            .map(|l| (Some(l.code), l.name));
        let found = std::iter::once(system)
            .chain(each)
            .enumerate()
            .filter(|(_, (_, name))| name.to_lowercase().contains(&query));
        let mut list = col().w_full();
        for (at, (ix, (code, name))) in found.enumerate() {
            let active = chosen == code;
            let line = row()
                .id(("language", ix))
                .aria_selected(active)
                .w_full()
                .min_h(px(36.))
                .px_2()
                .gap_2()
                .justify_between()
                .rounded(feel::md())
                .text_sm()
                .cursor_pointer()
                .when(active, |d| {
                    d.bg(theme.primary.opacity(0.14)).text_color(theme.primary)
                })
                .when(!active, |d| d.lit(theme.secondary_hover, cx))
                .child(div().min_w_0().child(name))
                .when(active, |d| d.child(app_icon("check").small()))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.set_language(code.as_deref(), cx)
                }))
                .test_support();
            if at > 0 {
                list = list.child(div().w_full().h(px(1.)).bg(theme.border.opacity(0.6)));
            }
            list = list.child(line);
        }
        let search = grown.then(|| {
            Input::new(&self.inputs.language_search)
                .id("language-search")
                .aria_label(say!("検索"))
                .prefix(app_icon("search").small())
                .cleanable(true)
        });
        let add = button("language-add")
            .icon(app_icon("plus"))
            .framed(cx)
            .label(say!("言語を追加する"))
            .on_click(cx.listener(|this, _, window, cx| this.ask_for_a_language(window, cx)));
        row()
            .max_w_full()
            .items_start()
            .gap_1()
            .pb_1p5()
            .child(
                col()
                    .w(px(240.))
                    .max_w_full()
                    .min_w_0()
                    .items_end()
                    .gap_2()
                    .children(search)
                    .child(list)
                    .child(add),
            )
            .child(
                button("language-reset")
                    .icon(app_icon("rotate-ccw"))
                    .ghost()
                    .small()
                    .invisible()
                    .disabled(true)
                    .placeholder(),
            )
            .into_any_element()
    }

    pub(crate) fn redraw_settings(&mut self, cx: &mut Context<Self>) {
        if self.modal != Modal::Appearance {
            cx.notify();
            return;
        }
        for part in [PART_MODAL, PART_SETTINGS_NAV, PART_SETTINGS_LIST] {
            self.parts.redraw_part(part, cx);
        }
    }

    pub(crate) fn redraw_settings_preview(&mut self, cx: &mut Context<Self>) {
        if self.modal != Modal::Appearance {
            cx.notify();
            return;
        }
        self.parts.redraw_part(PART_SETTINGS_PREVIEW, cx);
    }

    fn render_modal(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let modal = self.modal.clone();
        self.render_modal_of(&modal, cx)
    }

    fn tick_dialog_motion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::motion::Shown;
        let shown = ((self.modal != Modal::None && !self.artifacts_page_alone())
            || self.pane_overlay.is_some())
        .then(|| (self.modal.clone(), self.pane_overlay));
        let now = cx.background_executor().now();
        self.motion_now = now;
        for clock in [
            self.modal_opened.as_mut(),
            self.modal_closing.as_mut().map(|(c, ..)| c),
            self.sub_opened.as_mut(),
            self.sub_closing.as_mut().map(|(c, _)| c),
            self.list_opened.as_mut(),
            self.list_closing.as_mut().map(|(c, _)| c),
            self.dialog_refused.as_mut(),
        ]
        .into_iter()
        .flatten()
        {
            clock.tick(now);
        }
        match (self.modal_seen.take(), &shown) {
            (None, Some(_)) => {
                self.modal_opened = Some(Shown::start(now));
                self.modal_closing = None;
            }
            (Some((modal, overlay)), None) => {
                self.modal_opened = None;
                self.modal_closing = Some((Shown::start(now), modal, overlay));
            }
            _ => {}
        }
        self.modal_seen = shown;
        match (self.sub_seen.take(), self.sub_modal) {
            (Some(last), None) if self.modal != Modal::None => {
                self.sub_opened = None;
                self.sub_closing = Some((Shown::start(now), last));
            }
            (last, Some(sub)) => {
                self.sub_closing = None;
                if last != Some(sub) {
                    self.sub_opened = Some(Shown::start(now));
                }
            }
            _ => {}
        }
        self.sub_seen = self.sub_modal;
        if self.modal != Modal::Appearance {
            self.settings_list = None;
            self.list_seen = None;
            self.list_opened = None;
            self.list_closing = None;
        }
        match (self.list_seen.take(), self.settings_list) {
            (Some(last), None) => {
                self.list_opened = None;
                self.list_closing = Some((Shown::start(now), last));
            }
            (last, Some(key)) => {
                self.list_closing = None;
                if last != Some(key) {
                    self.list_opened = Some(Shown::start(now));
                }
            }
            _ => {}
        }
        self.list_seen = self.settings_list;
        if self.modal == Modal::None {
            self.sub_opened = None;
            self.sub_closing = None;
        }
        self.dialog_t.set(1.);
        if self
            .dialog_refused
            .is_some_and(|c| c.progress(DIALOG_SHAKE) >= 1.)
        {
            self.dialog_refused = None;
        }
        if !self.motion {
            self.dialog_refused = None;
            self.modal_opened = None;
            self.modal_closing = None;
            self.sub_opened = None;
            self.sub_closing = None;
            self.list_opened = None;
            self.list_closing = None;
            return;
        }
        if self.sub_opened.is_some_and(|c| c.progress(SUB_OPEN) >= 1.) {
            self.sub_opened = None;
        }
        if self
            .sub_closing
            .is_some_and(|(c, _)| c.progress(DIALOG_CLOSE) >= 1.)
        {
            self.sub_closing = None;
        }
        if self.list_opened.is_some_and(|c| c.progress(SUB_OPEN) >= 1.) {
            self.list_opened = None;
        }
        if self
            .list_closing
            .is_some_and(|(c, _)| c.progress(DIALOG_CLOSE) >= 1.)
        {
            self.list_closing = None;
        }
        if let Some(clock) = self.modal_opened {
            let progress = clock.progress(DIALOG_OPEN);
            if progress < 1. {
                self.dialog_t.set(ease_out_quint()(progress));
            } else {
                self.modal_opened = None;
            }
        }
        if self
            .modal_closing
            .as_ref()
            .is_some_and(|(c, ..)| c.progress(DIALOG_CLOSE) >= 1.)
        {
            self.modal_closing = None;
        }
        if self.dialog_moving() {
            self.ask_motion_frame(window, cx);
        }
    }

    pub(crate) fn dialog_moving(&self) -> bool {
        self.modal_opened.is_some()
            || self.modal_closing.is_some()
            || self.sub_opened.is_some()
            || self.sub_closing.is_some()
            || self.list_opened.is_some()
            || self.list_closing.is_some()
            || self.dialog_refused.is_some()
    }

    fn ask_motion_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.motion_frame_asked, true) {
            return;
        }
        let view = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| {
            let _ = view.update(cx, |this, cx| {
                this.motion_frame_asked = false;
                this.motion_frame = true;
                this.parts.redraw_part(PART_MODAL, cx);
                cx.notify();
            });
        });
    }

    fn sub_shown(&self) -> Option<(SubModal, f32)> {
        if let Some(sub) = self.sub_modal {
            let fade = self
                .sub_opened
                .map_or(1., |c| ease_out_quint()(c.progress(SUB_OPEN)));
            return Some((sub, fade));
        }
        let (clock, sub) = self.sub_closing?;
        let progress = clock.progress(DIALOG_CLOSE);
        (progress < 1.).then(|| (sub, 1. - ease_out_quint()(progress)))
    }

    fn sub_motion(&self, over: Div) -> AnyElement {
        if !self.motion {
            return over.into_any_element();
        }
        match self.sub_shown() {
            Some((_, fade)) if self.sub_modal.is_none() => over
                .opacity(fade)
                .child(
                    div()
                        .id("sub-modal-closing")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .test_support(),
                )
                .into_any_element(),
            Some((_, fade)) if fade < 1. => over.opacity(fade).into_any_element(),
            _ => over.into_any_element(),
        }
    }

    fn render_closing_dialog(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (clock, modal, overlay) = self.modal_closing.clone()?;
        let progress = clock.progress(DIALOG_CLOSE);
        let open = self.dialog_t.replace(1. - ease_out_quint()(progress));
        let dialog = match overlay {
            Some(overlay) => Some(self.pane_overlay_dialog(overlay, cx)),
            None => self
                .render_modal_of(&modal, cx)
                .map(IntoElement::into_any_element),
        };
        self.dialog_t.set(open);
        Some(
            div()
                .id("dialog-closing")
                .absolute()
                .inset_0()
                .child(dialog?)
                .child(div().absolute().inset_0().occlude())
                .test_support()
                .into_any_element(),
        )
    }

    fn render_modal_of(&mut self, modal: &Modal, cx: &mut Context<Self>) -> Option<Div> {
        let theme = cx.theme().clone();
        let muted = |text: String| {
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let cancel = |cx: &mut Context<Self>| {
            feel::gloss(
                button("modal-cancel")
                    .label(say!("キャンセル"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_modal(cx);
                        this.issued_ticket = None;
                        cx.notify();
                    })),
            )
        };
        Some(match modal {
            Modal::None => return None,
            Modal::WorkspaceIcon(id) => {
                let theme = cx.theme().clone();
                let current = self.workspaces.iter().find(|w| &w.id == id);
                let icon = current.and_then(|w| w.icon.clone());
                let color = current.and_then(|w| w.color.clone());
                let chosen = icon
                    .clone()
                    .unwrap_or_else(|| crate::state::DEFAULT_WORKSPACE_ICON.to_owned());
                let mut colors = row().gap_1().flex_wrap();
                let all = std::iter::once(None).chain(WORKSPACE_COLORS.iter().copied().map(Some));
                for (ix, key) in all.enumerate() {
                    let (ws, icon) = (id.clone(), icon.clone());
                    let selected = color.as_deref() == key;
                    colors = colors.child(
                        div()
                            .id(("ws-color", ix))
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
                                    .bg(workspace_color(key).unwrap_or(theme.foreground)),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.set_workspace_icon(&ws, icon.as_deref(), key, cx)
                            }))
                            .test_support(),
                    );
                }
                let query = self.inputs.icon_search.read(cx).value().to_string();
                let found = crate::icons::search(
                    &query,
                    self.icon_category,
                    &crate::state::WORKSPACE_ICONS,
                    ICONS_SHOWN,
                );
                let mut categories = row().gap_1();
                for (ix, category) in crate::icons::Category::ALL.into_iter().enumerate() {
                    let active = self.icon_category == Some(category);
                    categories = categories.child(
                        div()
                            .rounded(feel::md())
                            .when(active, |d| d.bg(theme.secondary_hover))
                            .child(feel::gloss(
                                button(("icon-category", ix))
                                    .icon(app_icon(category.icon()))
                                    .ghost()
                                    .large()
                                    .tooltip(category.label())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.icon_category = (!active).then_some(category);
                                        cx.notify();
                                    })),
                            )),
                    );
                }
                categories = categories.child(div().flex_1()).child({
                    let ws = id.clone();
                    feel::gloss(
                        button("icon-add-image")
                            .icon(app_icon("image-plus"))
                            .ghost()
                            .large()
                            .tooltip(say!("画像を追加"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.add_icon_image(ws.clone(), window, cx)
                            })),
                    )
                });
                let (custom, custom_error) =
                    if query.trim().is_empty() && self.icon_category.is_none() {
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
                for (ix, name) in custom.into_iter().enumerate() {
                    let (ws, color) = (id.clone(), color.clone());
                    let selected = chosen == name;
                    icons = icons.child(
                        div()
                            .id(("ws-custom-icon", ix))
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
                            .child(workspace_icon(Some(&name), None, PICKER_ICON_SIZE, cx))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.set_workspace_icon(&ws, Some(&name), color.as_deref(), cx)
                            }))
                            .test_support(),
                    );
                }
                for (ix, name) in found.into_iter().enumerate() {
                    let (ws, color) = (id.clone(), color.clone());
                    let selected = chosen == name;
                    icons = icons.child(
                        div()
                            .id(("ws-icon", ix))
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
                            .child(workspace_icon(
                                Some(name),
                                color.as_deref(),
                                PICKER_ICON_SIZE,
                                cx,
                            ))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.set_workspace_icon(&ws, Some(name), color.as_deref(), cx)
                            }))
                            .test_support(),
                    );
                }
                let body = col()
                    .gap_3()
                    .rounded(feel::md())
                    .drag_over::<ExternalPaths>(drop_tint)
                    .on_drop(cx.listener({
                        let ws = id.clone();
                        move |this, paths: &ExternalPaths, _, cx| {
                            if let Some(path) = paths.paths().first() {
                                this.add_icon_file(&ws, path, cx);
                            }
                        }
                    }))
                    .child(colors)
                    .child(
                        Input::new(&self.inputs.icon_search)
                            .id("icon-search")
                            .aria_label(say!("アイコンを検索"))
                            .prefix(app_icon("search").small())
                            .cleanable(true),
                    )
                    .child(categories)
                    .child(
                        div()
                            .id((
                                "icon-list",
                                self.icon_category
                                    .map_or(0, |category| category as usize + 1),
                            ))
                            .h(px(320.))
                            .overflow_y_scrollbar()
                            .child(icons)
                            .when(none_found, |d| {
                                d.child(muted(say!("見つかりません。").to_owned()))
                            }),
                    )
                    .when_some(custom_error, |d, error| {
                        d.child(div().text_sm().text_color(theme.danger).child(error))
                    })
                    .when_some(self.error.clone(), |d, error| {
                        d.child(div().text_sm().text_color(theme.danger).child(error))
                    });
                let title = say!("「{name}」のアイコン", name = self.workspace_name(Some(id)));
                self.dialog(title, body, cx)
            }
            Modal::Appearance => self.render_appearance(cx),
            Modal::Section(section) => self.section_dialog(*section, cx),
            Modal::AiEditor(editor) => self.ai_editor_dialog(*editor, cx),
            Modal::PluginApproval => {
                let (title, approval) = self.plugin_approval(cx);
                self.dialog(title, approval, cx)
            }
            Modal::Stats(scope) => self.stats_dialog(scope.as_deref(), cx),
            Modal::ProfileIcon(id) => {
                let (title, body) = self.profile_icon_body(id, cx)?;
                self.dialog(title, body, cx)
            }
            Modal::RemoveProfile(id) => {
                let (list, _) = crate::profiles::global(cx).list();
                let name = list
                    .iter()
                    .find(|p| &p.id == id)
                    .map(|p| p.label().to_owned())?;
                let body = col()
                    .gap_3()
                    .child(muted(
                        say!("タスク・bot・設定がすべて消えます。元に戻せません。").to_owned(),
                    ))
                    .when_some(self.error.clone(), |d, error| {
                        d.child(div().text_sm().text_color(theme.danger).child(error))
                    })
                    .child(
                        row()
                            .gap_2()
                            .justify_end()
                            .child(feel::gloss(
                                button("remove-profile-no")
                                    .label(say!("キャンセル"))
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.modal = Modal::None;
                                        this.error = None;
                                        cx.notify();
                                    })),
                            ))
                            .child(feel::gloss(
                                button("remove-profile-yes")
                                    .label(say!("削除"))
                                    .danger()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.confirm_remove_profile(cx)
                                    })),
                            )),
                    );
                self.dialog(
                    say!("「{name}」を本当に削除していいですか？", name),
                    body,
                    cx,
                )
            }
            Modal::FirstLook => {
                let body = col()
                    .min_h_0()
                    .gap_4()
                    .child(
                        div()
                            .id("first-look-themes")
                            .min_h_0()
                            .max_h(px(360.))
                            .overflow_y_scrollbar()
                            .child(self.preset_tiles(false, cx)),
                    )
                    .child(
                        row().flex_none().justify_end().child(feel::gloss(
                            button("first-look-done")
                                .label(say!("始める"))
                                .primary()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_top_dialog(window, cx)
                                })),
                        )),
                    );
                self.dialog_as("dialog", px(680.), say!("見た目を選ぶ"), body, cx)
            }
            Modal::AiPromo => {
                let about = row()
                    .gap_3()
                    .child(
                        div().flex_none().text_color(theme.primary).child(
                            app_icon("bot").size_8().timed_transform(
                                TimedTransformation::new(std::time::Duration::from_millis(1600))
                                    .from(Transformation::alpha(0.55))
                                    .to(Transformation::alpha(1.))
                                    .alternate()
                                    .with_easing(Easing::EaseInOut),
                            ),
                        ),
                    )
                    .child(muted(
                        say!("bot がタスクを追加・管理・更新します。").to_owned(),
                    ));
                let scroll = self.ai_promo_scroll.clone();
                let body = col()
                    .min_h_0()
                    .gap_4()
                    .child(
                        col()
                            .relative()
                            .min_h_0()
                            .child(
                                col()
                                    .id("ai-promo-scroll")
                                    .min_h_0()
                                    .gap_4()
                                    .track_scroll(&scroll)
                                    .overflow_y_scroll()
                                    .child(about.flex_none())
                                    .child(self.promo_services(cx)),
                            )
                            .child(crate::scroll::bar("ai-promo", &scroll)),
                    )
                    .child(
                        row()
                            .flex_none()
                            .gap_2()
                            .justify_end()
                            .child(feel::gloss(
                                button("ai-promo-never")
                                    .label(say!("二度と表示しない"))
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| this.hide_ai_promo(cx))),
                            ))
                            .child(cancel(cx))
                            .child(feel::gloss(
                                button("ai-promo-open")
                                    .icon(app_icon("bot"))
                                    .label(say!("botsを開く"))
                                    .primary()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_ai_from_promo(window, cx)
                                    })),
                            )),
                    );
                self.dialog(say!("AI bot"), body, cx)
            }
            Modal::DeleteWorkspace(id) => {
                let name = self.workspace_name(Some(id));
                let body = col()
                    .gap_3()
                    .child(muted(say!("「{name}」と、そのサブワークスペースとタスクをすべて削除します。元に戻せません。", name)))
                    .child(
                        row().gap_2().justify_end().child(cancel(cx)).child(
                            feel::gloss(button("confirm-delete-workspace")
                                .label(say!("削除する"))
                                .danger()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm_delete_workspace(cx)
                                }))),
                        ),
                    );
                self.dialog(say!("ワークスペースを削除"), body, cx)
            }
            Modal::DeleteTasks(ids) => {
                let here = self.current_workspace();
                let shared = here.is_some()
                    && self
                        .tasks
                        .iter()
                        .map(|t| &**t)
                        .chain(self.detail.as_ref().map(|d| &d.task))
                        .any(|t| ids.contains(&t.id) && !t.linked_workspace_ids.is_empty());
                let body = col()
                    .gap_3()
                    .child(muted(say!("{n} 件のタスクを削除します。元に戻せません。", n = ids.len())))
                    .when(shared, |d| {
                        d.child(muted(
                            say!("ほかのワークスペースと同期しているタスクがあります。削除すると、すべてのワークスペースから消えます。")
                                .to_owned(),
                        ))
                    })
                    .child(
                        row().gap_2().justify_end().child(cancel(cx)).when(shared, |d| {
                            d.child(
                                feel::gloss(button("unlink-here")
                                    .label(say!("このワークスペースから外す"))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.unlink_selected_here(cx)),
                                    )),
                            )
                        }).child(
                            feel::gloss(button("confirm-delete-tasks")
                                .label(say!("削除する"))
                                .danger()
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.confirm_delete_tasks(cx)),
                                )),
                        ),
                    );
                self.dialog(say!("タスクを削除"), body, cx)
            }
            Modal::ConfirmUndo(redo, ask) => {
                let title = if *redo {
                    say!("やり直す")
                } else {
                    say!("元に戻す")
                };
                let body = col().gap_3().child(muted(ask.question.clone())).child(
                    row()
                        .gap_2()
                        .justify_end()
                        .child(cancel(cx))
                        .child(feel::gloss(
                            button("confirm-undo")
                                .label(title)
                                .danger()
                                .on_click(cx.listener(|this, _, _, cx| this.confirm_undo(cx))),
                        )),
                );
                self.dialog(title, body, cx)
            }
            Modal::ConfirmTrackUndo(id) => {
                let task = self.db.read(cx).store.task(id).ok()?;
                let tracked = self.ai_session.read(cx).tracked_for(&task)?;
                let question = say!(
                    "「{name}」の AI の更新（{tracked}）を元に戻しますか？",
                    name = task.title,
                    tracked
                );
                let id = id.clone();
                let body = col().gap_3().child(muted(question)).child(
                    row()
                        .gap_2()
                        .justify_end()
                        .child(cancel(cx))
                        .child(feel::gloss(
                            button("confirm-undo")
                                .label(say!("元に戻す"))
                                .danger()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.modal = Modal::None;
                                    this.ai_session.update(cx, |s, cx| s.undo_track(&id, cx));
                                    cx.notify();
                                })),
                        )),
                );
                self.dialog(say!("元に戻す"), body, cx)
            }
            Modal::MoveTasks(_) => {
                let body = col().gap_3().child(self.workspace_options(cx));
                self.dialog(say!("タスクを移動"), body, cx)
            }
            Modal::History => {
                let body = self.render_history(cx);
                self.dialog_as("dialog", px(600.), say!("変更履歴"), body, cx)
            }
            Modal::Status(id, next) => {
                let (id, next) = (id.clone(), *next);
                let report = next == Status::Completed;
                let mut options = row().gap_1().flex_wrap();
                for (i, s) in Status::ALL.into_iter().enumerate() {
                    let id = id.clone();
                    options = options.child(
                        chip(("st-opt", i), s.label(), s == next, cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.modal = Modal::Status(id.clone(), s);
                                cx.notify();
                            }))
                            .test_support(),
                    );
                }
                let body = col()
                    .gap_3()
                    .child(section_title(say!("新しい状態")))
                    .child(options)
                    .child(section_title(if report {
                        say!("完了報告（任意）")
                    } else {
                        say!("コメント（任意）")
                    }))
                    .child(self.compose(Compose::Status, &self.inputs.status_comment, cx))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(say!("Ctrl / ⌘ + Enter で送信")),
                            )
                            .child(cancel(cx))
                            .child(feel::gloss(
                                button("status-submit")
                                    .label(say!("{status}にする", status = next.label()))
                                    .primary()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_status(window, cx)
                                    })),
                            )),
                    );
                self.dialog(say!("状態を変更"), body, cx)
            }
            Modal::Ticket(id) => {
                let theme = cx.theme().clone();
                let task = self
                    .detail
                    .as_ref()
                    .map(|d| &d.task)
                    .filter(|t| &t.id == id);
                let mut who = row().gap_1().flex_wrap();
                let mut options: Vec<(Option<malakt_core::Id>, String)> = Vec::new();
                match self.people.iter().find(|p| p.is_self) {
                    Some(me) => {
                        options.push((Some(me.id.clone()), say!("{name}（自分）", name = me.name)))
                    }
                    None => options.push((None, say!("自分").to_owned())),
                }
                for p in &self.people {
                    if !p.is_self && task.is_some_and(|t| t.roles_of(&p.id).is_some()) {
                        options.push((Some(p.id.clone()), p.name.clone()));
                    }
                }
                for (ix, (person, name)) in options.into_iter().enumerate() {
                    let active = self.ticket_person == person;
                    who = who.child(
                        chip(("ticket-who", ix), name, active, cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.ticket_person = person.clone();
                                this.issued_ticket = None;
                                cx.notify();
                            }))
                            .test_support(),
                    );
                }
                let active = self.active_tickets(id, cx);
                let body = col()
                    .gap_3()
                    .child(
                        col()
                            .gap_1()
                            .child(div().text_sm().child(say!("完了にする担当者")))
                            .child(who),
                    )
                    .when_some(self.issued_ticket.as_ref(), |d, ticket| {
                        d.child(
                            col()
                                .gap_1()
                                .p_2()
                                .rounded(feel::md())
                                .bg(theme.secondary)
                                .child(
                                    div()
                                        .text_sm()
                                        .child(say!("発行しました。チケットは今だけ表示されます。")),
                                )
                                .child(
                                    div()
                                        .id("ticket-secret")
                                        .text_sm()
                                        .mono_font(cx)
                                        .child(ticket.secret.clone()),
                                )
                                .child(muted(say!(
                                    "使い方: malakt-mahoz redeem <チケット> --message \"完了報告\"　（{until} まで有効）",
                                    until = view::format_datetime(ticket.expires_at)
                                )))
                                .child(
                                    row().child(
                                        feel::gloss(button("ticket-copy")
                                            .label(say!("コピー"))
                                            .small()
                                            .on_click(cx.listener(|this, _, _, cx| this.copy_ticket(cx)))),
                                    ),
                                ),
                        )
                    })
                    .when_some(self.error.clone(), |d, error| {
                        d.child(div().text_sm().text_color(theme.danger).child(error))
                    })
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .child(muted(say!("未使用のチケット: {n} 枚", n = active)))
                            .child(div().flex_1())
                            .when(active > 0, |d| {
                                d.child(
                                    feel::gloss(button("ticket-revoke")
                                        .label(say!("すべて取り消す"))
                                        .small()
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.revoke_tickets(cx)),
                                        )),
                                )
                            })
                            .child(
                                feel::gloss(button("ticket-issue")
                                    .label(say!("発行"))
                                    .primary()
                                    .on_click(cx.listener(|this, _, _, cx| this.issue_ticket(cx)))),
                            ),
                    );
                self.dialog(say!("完了チケット"), body, cx)
            }
            Modal::Artifacts => {
                let body = self.artifacts_dialog(cx);
                self.dialog_as(
                    "dialog",
                    px(crate::artifact_list::LIST_WIDTH) * crate::UI_SCALE,
                    say!("アーティファクト"; "page"),
                    body,
                    cx,
                )
            }
            Modal::ArtifactEdit => {
                let body = self.artifact_editor(cx);
                self.dialog_as(
                    "dialog",
                    px(crate::artifact_list::EDIT_WIDTH) * crate::UI_SCALE,
                    say!("アーティファクトを編集"),
                    body,
                    cx,
                )
            }
            Modal::Notices => {
                let body = self.notices_dialog(cx);
                self.dialog(say!("通知"), body, cx)
            }
            Modal::BulkDue => {
                let body = col()
                    .gap_3()
                    .w(px(340.))
                    .child(self.date_inline(cx))
                    .when_some(self.error.clone(), |d, error| {
                        d.child(div().text_sm().text_color(cx.theme().danger).child(error))
                    })
                    .child(
                        row()
                            .gap_2()
                            .justify_end()
                            .child(cancel(cx))
                            .child(feel::gloss(
                                button("bulk-due-clear")
                                    .label(say!("期限なしにする"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_bulk_due(true, window, cx)
                                    })),
                            ))
                            .child(feel::gloss(
                                button("bulk-due-submit")
                                    .label(say!("変更する"))
                                    .primary()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_bulk_due(false, window, cx)
                                    })),
                            )),
                    );
                self.dialog(say!("期限をまとめて変更"), body, cx)
            }
            Modal::BulkAssignees => {
                let mut modes = row().gap_1();
                for (ix, mode) in ListMode::ALL.into_iter().enumerate() {
                    modes = modes.child(
                        chip(("bulk-mode", ix), mode.label(), self.bulk_mode == mode, cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.bulk_mode = mode;
                                cx.notify();
                            }))
                            .test_support(),
                    );
                }
                let mut people = row().gap_1().flex_wrap();
                for (ix, p) in self.people_here().into_iter().enumerate() {
                    let pid = p.id.clone();
                    people = people.child(
                        chip(
                            ("bulk-person", ix),
                            p.name.clone(),
                            self.bulk_people.contains(&p.id),
                            cx,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.toggle_bulk_person(&pid, cx)
                        }))
                        .test_support(),
                    );
                }
                let body =
                    col()
                        .gap_3()
                        .child(modes)
                        .child(people)
                        .when_some(self.error.clone(), |d, error| {
                            d.child(div().text_sm().text_color(cx.theme().danger).child(error))
                        })
                        .child(
                            row()
                                .gap_2()
                                .justify_end()
                                .child(cancel(cx))
                                .child(feel::gloss(
                                    button("bulk-assignees-submit")
                                        .label(say!("変更する"))
                                        .primary()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.submit_bulk_assignees(cx)
                                        })),
                                )),
                        );
                self.dialog(say!("担当者をまとめて変更"), body, cx)
            }
            Modal::BulkCategories => {
                let mut modes = row().gap_1();
                for (ix, (text, add)) in [(say!("追加"), true), (say!("外す"), false)]
                    .into_iter()
                    .enumerate()
                {
                    modes = modes.child(
                        chip(
                            ("bulk-cat-mode", ix),
                            text,
                            self.bulk_category_add == add,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.bulk_category_add = add;
                            cx.notify();
                        }))
                        .test_support(),
                    );
                }
                let body = col()
                    .gap_3()
                    .child(modes)
                    .child(
                        Input::new(&self.inputs.bulk_categories)
                            .id("bulk-categories-input")
                            .aria_label(say!("ラベル")),
                    )
                    .when_some(self.error.clone(), |d, error| {
                        d.child(div().text_sm().text_color(cx.theme().danger).child(error))
                    })
                    .child(
                        row()
                            .gap_2()
                            .justify_end()
                            .child(cancel(cx))
                            .child(feel::gloss(
                                button("bulk-categories-submit")
                                    .label(say!("変更する"))
                                    .primary()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.submit_bulk_categories(cx)
                                    })),
                            )),
                    );
                self.dialog(say!("ラベルをまとめて変更"), body, cx)
            }
            Modal::LinkTask(id) => {
                let task = self
                    .detail
                    .as_ref()
                    .map(|d| &d.task)
                    .filter(|t| &t.id == id);
                let date_of = |ws: Option<&str>| {
                    self.workspaces
                        .iter()
                        .find(|w| Some(w.id.as_str()) == ws)
                        .and_then(|w| w.date.clone())
                };
                let home_date = date_of(task.and_then(|t| t.workspace_id.as_deref()));
                let mut same = col().gap_1();
                let mut others = col().gap_1();
                let (mut any_same, mut any_other) = (false, false);
                for (ix, ws) in self.workspaces.iter().enumerate() {
                    if task.is_none_or(|t| t.is_in(&ws.id)) {
                        continue;
                    }
                    let target = ws.id.clone();
                    let item = chip(("link-to", ix), ws.name.clone(), false, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.link_task_to(&target, cx)
                        }))
                        .test_support();
                    if home_date.is_some() && ws.date == home_date {
                        any_same = true;
                        same = same.child(item);
                    } else {
                        any_other = true;
                        others = others.child(item);
                    }
                }
                let body = col()
                    .gap_3()
                    .when(!any_same && !any_other, |d| {
                        d.child(muted(
                            say!("同期できるワークスペースがありません。").to_owned(),
                        ))
                    })
                    .child(
                        div()
                            .id("link-options")
                            .max_h(px(320.))
                            .overflow_y_scrollbar()
                            .child(
                                col()
                                    .gap_2()
                                    .when(any_same, |d| {
                                        d.child(muted(say!("基準日が同じ").to_owned())).child(same)
                                    })
                                    .when(any_same && any_other, |d| {
                                        d.child(muted(say!("その他").to_owned()))
                                    })
                                    .child(others),
                            ),
                    );
                self.dialog(say!("ほかのワークスペースと同期"), body, cx)
            }
            Modal::WorkspaceSettings(id) => {
                let theme = cx.theme().clone();
                let draft = &self.defaults_draft;
                let label = |text: &'static str| div().text_sm().child(text);
                let mut assignees = row().gap_1().flex_wrap();
                for (ix, p) in self.people_in(Some(id.as_str())).into_iter().enumerate() {
                    let pid = p.id.clone();
                    assignees = assignees.child(
                        chip(
                            ("def-as", ix),
                            p.name.clone(),
                            draft.assignee_ids.contains(&p.id),
                            cx,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.toggle_default_assignee(&pid, cx)
                        }))
                        .test_support(),
                    );
                }
                if self.people.is_empty() {
                    assignees = assignees.child(muted(say!("担当者はまだいません。").to_owned()));
                }
                let due_kinds = [
                    ("def-due-none", say!("なし"), DueRule::None),
                    (
                        "def-due-relative",
                        say!("基準日からの日数"),
                        DueRule::Relative { days: 0 },
                    ),
                    (
                        "def-due-fixed",
                        say!("日付を指定"),
                        DueRule::Fixed {
                            date: String::new(),
                        },
                    ),
                ];
                let mut due = row().gap_1().flex_wrap();
                for (chip_id, text, rule) in due_kinds {
                    let active =
                        std::mem::discriminant(&draft.due) == std::mem::discriminant(&rule);
                    due = due.child(
                        chip(chip_id, text, active, cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.set_default_due(rule.clone(), window, cx)
                            }))
                            .test_support(),
                    );
                }
                let due_detail = match &draft.due {
                    DueRule::None => col(),
                    DueRule::Relative { .. } => col()
                        .gap_1()
                        .child(muted(say!("基準日からの日数と時刻").to_owned()))
                        .child(
                            Input::new(&self.inputs.def_days)
                                .id("def-days")
                                .aria_label(say!("日数")),
                        )
                        .child(
                            Input::new(&self.inputs.def_time)
                                .id("def-time")
                                .aria_label(say!("時刻")),
                        ),
                    DueRule::Fixed { .. } => col().child(self.date_trigger(
                        "def-date",
                        crate::date_pick::DateTarget::DefaultDue,
                        self.date_shown(&crate::date_pick::DateTarget::DefaultDue, cx),
                        cx,
                    )),
                };
                let mut priority = row().gap_1().flex_wrap();
                for (ix, (text, value)) in [
                    (say!("指定しない"), None),
                    (say!("高"), Some(1u8)),
                    (say!("中"), Some(5)),
                    (say!("低"), Some(9)),
                ]
                .into_iter()
                .enumerate()
                {
                    priority = priority.child(
                        chip(("def-prio", ix), text, draft.priority == value, cx)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.set_default_priority(value, cx)
                            }))
                            .test_support(),
                    );
                }
                let mut links = row().gap_1().flex_wrap();
                let mut any_link = false;
                for (ix, w) in self.workspaces.iter().enumerate() {
                    if &w.id == id {
                        continue;
                    }
                    any_link = true;
                    let wid = w.id.clone();
                    links = links.child(
                        chip(
                            ("def-link", ix),
                            w.name.clone(),
                            draft.link_workspace_ids.contains(&w.id),
                            cx,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.toggle_default_link(&wid, cx)
                        }))
                        .test_support(),
                    );
                }
                let new_tasks = col()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .child(muted(say!("新しいタスク").to_owned()))
                    .child(
                        col()
                            .gap_1()
                            .child(label(say!("基準日")))
                            .child(self.date_trigger(
                                "ws-date",
                                crate::date_pick::DateTarget::BaseDate,
                                self.date_shown(&crate::date_pick::DateTarget::BaseDate, cx),
                                cx,
                            )),
                    )
                    .child(col().gap_1().child(label(say!("担当者"))).child(assignees))
                    .child(
                        col()
                            .gap_1()
                            .child(label(say!("期限")))
                            .child(due)
                            .child(due_detail),
                    )
                    .child(col().gap_1().child(label(say!("優先度"))).child(priority))
                    .child(
                        col().gap_1().child(label(say!("ラベル"))).child(
                            Input::new(&self.inputs.def_categories)
                                .id("def-categories")
                                .aria_label(say!("ラベル")),
                        ),
                    )
                    .child(
                        col()
                            .gap_1()
                            .child(label(say!("説明の雛形")))
                            .child(Textarea::new(&self.inputs.def_description).h(px(96.))),
                    );
                let workspace = col()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .child(muted(say!("ワークスペース").to_owned()))
                    .child(
                        col()
                            .gap_1()
                            .child(label(say!("スキル")))
                            .child(self.skills_opener(id, cx)),
                    )
                    .child(
                        col()
                            .gap_1()
                            .child(label(say!("ルーティン")))
                            .child(self.routines_opener(id, cx)),
                    )
                    .child(
                        col()
                            .gap_1()
                            .child(label(say!("定時タスク")))
                            .child(self.schedules_opener(id, cx)),
                    )
                    .child(self.workspace_basis_setting(id, cx))
                    .child(
                        col()
                            .gap_1()
                            .child(label(say!("ターミナルのフォルダー")))
                            .child(
                                Input::new(&self.inputs.ws_term_dir)
                                    .id("ws-term-dir")
                                    .aria_label(say!("ターミナルのフォルダー")),
                            ),
                    )
                    .when(any_link, |d| {
                        d.child(
                            col()
                                .gap_1()
                                .child(label(say!("同期するワークスペース")))
                                .child(links),
                        )
                    });
                let wide = self.viewport_width * 0.94 >= WS_SETTINGS_WIDTH;
                let width = if wide { WS_SETTINGS_WIDTH } else { px(460.) };
                let form = if wide {
                    row()
                        .items_start()
                        .gap_6()
                        .child(new_tasks)
                        .child(div().w(px(1.)).flex_none().self_stretch().bg(theme.border))
                        .child(workspace)
                } else {
                    col().gap_4().child(new_tasks).child(workspace)
                };
                let body = col()
                    .gap_3()
                    .min_h_0()
                    .child(
                        div()
                            .id("ws-settings-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .child(form),
                    )
                    .when_some(self.error.clone(), |d, error| {
                        d.child(div().text_sm().text_color(theme.danger).child(error))
                    })
                    .child(
                        row()
                            .gap_2()
                            .justify_end()
                            .child(cancel(cx))
                            .child(feel::gloss(
                                button("ws-settings-save")
                                    .label(say!("保存"))
                                    .primary()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_workspace_settings(cx)
                                    })),
                            )),
                    );
                let title = say!("「{name}」の設定", name = self.workspace_name(Some(id)));
                let name = self.workspace_name(Some(id));
                let (over_title, over_body) = match self.sub_shown().map(|(sub, _)| sub) {
                    Some(SubModal::Skills) => (
                        say!("「{name}」の スキル", name),
                        self.ai_settings
                            .update(cx, |s, cx| s.skills_editor(false, cx)),
                    ),
                    Some(SubModal::Routines) => (
                        say!("「{name}」のルーティン", name),
                        self.ai_settings.update(cx, |s, cx| {
                            col()
                                .gap_2()
                                .child(s.routines_editor(false, cx))
                                .children(s.wanting(false, cx))
                                .into_any_element()
                        }),
                    ),
                    Some(SubModal::Schedules) => (
                        say!("「{name}」の定時タスク", name),
                        self.ai_settings
                            .update(cx, |s, cx| s.schedules_editor(false, cx)),
                    ),
                    _ => return Some(self.dialog_as("dialog", width, title, body, cx)),
                };
                let over =
                    self.dialog_as("dialog", px(560.), over_title, col().child(over_body), cx);
                let over = self.sub_motion(over);
                div()
                    .absolute()
                    .inset_0()
                    .child(self.dialog_as("dialog-under", width, title, body, cx))
                    .child(over)
            }
        })
    }

    fn skills_opener(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let skills = self.db.read(cx).store.ai_skills(Some(id));
        let shown = enabled_summary(&skills, |r| r.enabled, say!("使う"; "count"));
        opener_row("ws-skills", "scroll-text", shown, cx)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_skills_over_settings(cx)))
            .test_support()
            .into_any_element()
    }

    fn routines_opener(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let list = self.db.read(cx).store.routines(Some(id));
        let shown = enabled_summary(&list, |r| r.enabled, say!("動かす"; "count"));
        opener_row("ws-routines", "calendar-clock", shown, cx)
            .on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| this.open_routines_over_settings(cx)),
            )
            .test_support()
            .into_any_element()
    }

    fn schedules_opener(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let list = self.db.read(cx).store.schedules(Some(id));
        let shown = enabled_summary(&list, |s| s.enabled, say!("動かす"; "count"));
        opener_row("ws-schedules", "alarm-clock", shown, cx)
            .on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| this.open_schedules_over_settings(cx)),
            )
            .test_support()
            .into_any_element()
    }

    fn lock_face(&self, cx: &App) -> AnyElement {
        match self.db.read(cx).store.main_ai_bot() {
            Ok(bot) => div()
                .id("lock-face")
                .child(crate::bot_look::face(
                    "lock-face-look",
                    &bot,
                    LOCK_FACE,
                    true,
                    cx,
                ))
                .test_support()
                .into_any_element(),
            Err(_) => lock_bot(cx.theme().primary, cx.reduce_motion()),
        }
    }

    fn render_lock_screen(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        col()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .bg(theme.background)
            .text_color(theme.foreground)
            .when(self.lock_screen_bot(cx), |d| {
                d.child(self.lock_face(cx)).child(
                    svg()
                        .path(crate::state::icon_path("lock-shadow"))
                        .w(px(58.))
                        .h(px(6.))
                        .flex_none()
                        .text_color(theme.foreground.opacity(0.1)),
                )
            })
            .child(
                div()
                    .px_4()
                    .text_center()
                    .text_size(rems(1.6))
                    .font_weight(FontWeight::BOLD)
                    .child(crate::db::greeting(cx)),
            )
            .child(feel::gloss_when(
                !(self.verifying(cx)),
                button("unlock")
                    .icon(app_icon("fingerprint-pattern"))
                    .label(say!("ロックを解除して続ける"))
                    .primary()
                    .loading(self.verifying(cx))
                    .on_click(cx.listener(|this, _, window, cx| this.request_unlock(window, cx))),
            ))
            .when_some(self.error.clone(), |d, error| {
                d.child(div().text_sm().text_color(theme.danger).child(error))
            })
    }
}

const LOCK_FACE: Pixels = px(102.);

fn lock_bot(color: Hsla, still: bool) -> AnyElement {
    let size = LOCK_FACE;
    let bot = svg()
        .path(crate::state::icon_path("lock-bot"))
        .size(size)
        .flex_none()
        .text_color(color);
    if still {
        bot.into_any_element()
    } else {
        bot.with_timed_transformation(crate::bot_look::bob(size))
            .into_any_element()
    }
}

impl MainView {
    fn panel_split(&self, own_width: Pixels) -> Option<Pixels> {
        let least = px(crate::state::PANEL_MIN);
        if own_width < least + px(LIST_MIN) {
            return None;
        }
        Some(
            px(self.panel_width)
                .min((own_width - px(LIST_ROOM)).max(least))
                .min(own_width - px(LIST_MIN)),
        )
    }

    fn panel_drag_layer(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.panel_resize?;
        Some(
            div()
                .id("panel-drag")
                .absolute()
                .inset_0()
                .occlude()
                .cursor_col_resize()
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.drag_panel(f32::from(event.position.x), cx);
                    } else {
                        this.finish_panel_resize(cx);
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.finish_panel_resize(cx)),
                ),
        )
    }

    fn compose_drag_layer(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.compose_drag?;
        Some(
            div()
                .id("compose-drag")
                .absolute()
                .inset_0()
                .occlude()
                .cursor_row_resize()
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.drag_compose(event.position.y, cx);
                    } else {
                        this.finish_compose_drag(cx);
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.finish_compose_drag(cx)),
                ),
        )
    }

    fn with_drags(&self, d: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        d.when(self.border_drag.is_some(), |d| {
            d.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.drag_pane_border(event.position, cx);
                } else {
                    this.border_drag = None;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.border_drag = None;
                    cx.notify();
                }),
            )
        })
        .when(self.sidebar_resizing, |d| {
            d.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.drag_sidebar(f32::from(event.position.x) / crate::UI_SCALE, cx);
                } else {
                    this.finish_sidebar_drag(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_sidebar_drag(cx)),
            )
        })
        .when(self.column_resize.is_some(), |d| {
            d.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.drag_column(f32::from(event.position.x), cx);
                } else {
                    this.finish_column_resize(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_column_resize(cx)),
            )
        })
        .when(self.column_drag.is_some(), |d| {
            d.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    this.finish_column_drag(cx);
                } else if let Some(drag) = &mut this.column_drag {
                    if !drag.moved && (f32::from(event.position.x) - drag.start_x).abs() > 6. {
                        drag.moved = true;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_column_drag(cx)),
            )
        })
    }

    fn finish_notice_pan(&mut self, cx: &mut Context<Self>) {
        if let Some((id, distance)) = self.notice_pan.take() {
            if distance.x <= -px(72.) {
                self.remove_notice(&id, cx);
            }
        }
    }

    fn pan_notice(&mut self, id: &str, event: &ScrollEvent, cx: &mut Context<Self>) {
        let previous = self.notice_pan.take();
        self.notice_press = None;
        const LINUX_WHEEL_LINES: f32 = 3.;
        let ongoing = self.notice_pan_idle.take().is_some();
        let unphased = cfg!(target_os = "linux")
            && event.source == ScrollSource::Pointer
            && event.touch_phase == TouchPhase::Moved
            && (ongoing || previous.is_none());
        if unphased {
            self.notice_pan_idle = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(180))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.notice_pan_idle = None;
                    this.finish_notice_pan(cx);
                });
            }));
        }
        if event.touch_phase == TouchPhase::Cancelled || event.modifiers != Modifiers::default() {
            return;
        }
        let delta = match event.delta {
            ScrollDelta::Pixels(delta) => delta,
            ScrollDelta::Lines(lines)
                if unphased
                    && (lines.x % LINUX_WHEEL_LINES != 0. || lines.y % LINUX_WHEEL_LINES != 0.) =>
            {
                event.delta.pixel_delta(px(16.))
            }
            ScrollDelta::Lines(_) => return,
        };
        let (target, mut distance) =
            if event.touch_phase == TouchPhase::Started || (unphased && !ongoing) {
                (id.to_owned(), Point::<Pixels>::default())
            } else if let Some(previous) = previous {
                previous
            } else {
                return;
            };
        if target != id {
            return;
        }
        distance.x += delta.x;
        distance.y += delta.y.abs();
        if distance.y > px(16.)
            || distance.x > px(8.)
            || (distance.y > px(6.) && distance.y >= distance.x.abs())
        {
            return;
        }
        if distance.x < -px(8.) {
            cx.stop_propagation();
        }
        self.notice_pan = Some((target, distance));
        if event.touch_phase == TouchPhase::Ended {
            self.finish_notice_pan(cx);
        }
    }

    fn notices_dialog(&self, cx: &mut Context<Self>) -> Div {
        use malakt_core::notice::NoticeKind;
        let theme = cx.theme().clone();
        let now = malakt_core::now_ms();
        let mut list = col().pr(px(NOTICES_BAR_GUTTER));
        let mut heading = String::new();
        for (ix, n) in self.notices.iter().enumerate() {
            let id = n.id.clone();
            let view = cx.weak_entity();
            let menu_id = id.clone();
            let pan_id = id.clone();
            let press_id = id.clone();
            let fresh = n.is_new(&self.fresh_notices);
            let section = n.section(&self.fresh_notices, now);
            if section != heading {
                heading.clone_from(&section);
                list = list.child(
                    div()
                        .px_2()
                        .pt_2()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(section),
                );
            }
            let lead = div().w_6().flex_none().flex().justify_center().child(
                app_icon(n.icon()).text_color(if n.kind == NoticeKind::Fault {
                    theme.danger
                } else {
                    theme.muted_foreground
                }),
            );
            let summary = n.summary();
            let place = n.failure().and_then(|failure| failure.place);
            let opened = self.opened_notice.as_deref() == Some(n.id.as_str());
            let mut words = col().flex_1().min_w_0().child(
                row()
                    .gap_2()
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .when(!opened, |d| d.truncate())
                            .child(n.title()),
                    )
                    .children(n.many().and_then(|count| {
                        count_bubble(("notice-count", ix), count, Bubble::Nav, None, cx)
                    }))
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(n.when(&self.fresh_notices, now)),
                    ),
            );
            if opened {
                let copied = n.text.clone();
                words = words
                    .child(div().text_sm().child(n.body().to_owned()))
                    .child(
                        row()
                            .justify_end()
                            .gap_1()
                            .when_some(place, |d, place| {
                                d.child(feel::gloss(
                                    button(("notice-place", ix))
                                        .icon(app_icon("settings"))
                                        .label(place.label())
                                        .ghost()
                                        .xsmall()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_section(place_section(place), window, cx)
                                        })),
                                ))
                            })
                            .child(feel::gloss(
                                button(("notice-copy", ix))
                                    .icon(app_icon("copy"))
                                    .tooltip(say!("コピー"))
                                    .ghost()
                                    .xsmall()
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            copied.clone(),
                                        ))
                                    }),
                            )),
                    );
            } else if !summary.is_empty() {
                words = words.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .truncate()
                        .child(summary),
                );
            }
            list = list.child(
                row()
                    .id(("notice", ix))
                    .gap_2()
                    .items_start()
                    .px_2()
                    .py_1()
                    .rounded(feel::md())
                    .cursor_pointer()
                    .lit(theme.secondary_hover, cx)
                    .when(!fresh, |d| d.text_color(theme.muted_foreground))
                    .child(
                        div()
                            .flex_none()
                            .size(px(6.))
                            .mt(px(7.))
                            .rounded_full()
                            .when(fresh, |d| d.bg(theme.primary)),
                    )
                    .child(lead)
                    .child(words)
                    .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                        this.pan_notice(&pan_id, event, cx)
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, _| {
                            this.notice_pan = None;
                            this.notice_press = Some((press_id.clone(), std::time::Instant::now()));
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _, _, _| {
                            this.notice_press = None;
                            this.notice_pan = None;
                        }),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if let ClickEvent::Mouse(click) = event {
                            let press = this.notice_press.take();
                            let delta = click.up.position - click.down.position;
                            if delta.x.abs() > px(6.) || delta.y.abs() > px(6.) {
                                if delta.x <= -px(72.)
                                    && delta.y.abs() <= px(16.)
                                    && click.up.button == MouseButton::Left
                                    && click.down.modifiers == Modifiers::default()
                                    && press.is_some_and(|(target, start)| {
                                        target == id
                                            && start.elapsed()
                                                < std::time::Duration::from_millis(450)
                                    })
                                {
                                    this.remove_notice(&id, cx);
                                }
                                return;
                            }
                        }
                        this.open_notice(&id, window, cx)
                    }))
                    .test_support()
                    .right_menu(move |menu, _, _| {
                        let view = view.clone();
                        let id = menu_id.clone();
                        menu.item(PopupMenuItem::new(say!("削除")).on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| this.remove_notice(&id, cx));
                        }))
                    }),
            );
        }
        col()
            .gap_3()
            .min_h_0()
            .when(self.notices.is_empty(), |d| {
                d.child(
                    div()
                        .text_color(theme.muted_foreground)
                        .child(say!("通知はまだありません。")),
                )
            })
            .child(
                div()
                    .id("notices-scroll")
                    .flex_1()
                    .min_h_0()
                    .max_h(px(420.))
                    .overflow_y_scrollbar()
                    .child(list.id("notices-list").test_support()),
            )
    }

    fn fault_card(&self, top: Pixels, cx: &mut Context<Self>) -> Option<AnyElement> {
        let faults = self.shown_faults();
        let latest = faults.last().filter(|_| self.unlocked(cx))?.clone();
        let theme = cx.theme().clone();
        let close = feel::gloss(
            button("fault-close")
                .icon(app_icon("x"))
                .tooltip(say!("閉じる"))
                .ghost()
                .xsmall()
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_faults(cx);
                })),
        );
        let more = faults.len() - 1;
        let body = if self.faults_open {
            let all: Vec<SharedString> = faults.into_iter().rev().collect();
            let copied = all.join("\n");
            col()
                .gap_2()
                .child(
                    div()
                        .id("fault-detail")
                        .max_h(px(320.))
                        .child(
                            col()
                                .gap_2()
                                .children(all.into_iter().map(|text| div().child(text)))
                                .overflow_y_scrollbar(),
                        )
                        .test_support(),
                )
                .child(
                    row()
                        .justify_end()
                        .gap_1()
                        .child(feel::gloss(
                            button("fault-copy")
                                .icon(app_icon("copy"))
                                .tooltip(say!("コピー"))
                                .ghost()
                                .xsmall()
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                                }),
                        ))
                        .child(close),
                )
        } else {
            row()
                .gap_2()
                .child(div().flex_1().min_w_0().line_clamp(2).child(latest))
                .when(more > 0, |d| {
                    d.child(div().text_xs().child(format!("+{more}")))
                })
                .child(close)
        };
        let card = div()
            .id("fault-card")
            .occlude()
            .w(px(520.))
            .max_w_full()
            .px_3()
            .py_2()
            .rounded(feel::md())
            .overflow_hidden()
            .border_1()
            .border_color(theme.danger)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .elevate(Elevation::High, cx)
            .text_sm()
            .cursor_pointer()
            .child(body)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.faults_open = true;
                this.focus.focus(window, cx);
                cx.notify();
            }))
            .test_support();
        Some(
            div()
                .absolute()
                .top(top)
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px_4()
                .child(card)
                .into_any_element(),
        )
    }

    fn render_embedded(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(pane) = &self.bot_pane {
            self.drops.clear();
            return bot_pane_frame(cx)
                .id("pane-view")
                .child(pane.clone())
                .into_any_element();
        }
        if let Some(pane) = &self.chats_pane {
            self.drops.clear();
            return bot_pane_frame(cx)
                .id("pane-view")
                .child(pane.clone())
                .into_any_element();
        }
        self.hold_fault(cx);
        self.drops.begin(crate::drops::PANE);
        let theme = cx.theme().clone();
        let bounds = self.pane_bounds.unwrap_or_default();
        let width = bounds.size.width;
        if self.pane_bounds.is_some() {
            self.detail_area = width;
        }
        let panel_width = self.panel_split(width);
        let beside = panel_width.filter(|_| self.detail.is_some() && !crate::theme::overlay(cx));
        let list_width = match self.task_pane {
            true => width,
            false => width - beside.unwrap_or(px(0.)),
        };
        let table = list_width >= px(880.) && !crate::theme::cards(cx);
        self.list_width = f32::from(list_width) / crate::UI_SCALE;
        self.ensure_plugin_views(table, cx);
        if self.row_density != crate::theme::rows(cx) {
            self.size_rows(cx);
        }
        let main = match self.nav {
            _ if self.task_pane => self.render_task_pane(cx),
            Nav::Home => self
                .render_home(table, list_width < NARROW, cx)
                .into_any_element(),
            _ => self.render_list(table, cx).into_any_element(),
        };
        let panel = match self.task_pane {
            true => None,
            false => self.render_panel_motion(panel_width, window, cx),
        };
        div()
            .id("pane-view")
            .track_focus(&self.focus)
            .when(self.beside_browser, |d| self.with_shortcuts(d, cx))
            .when(self.beside_browser, |d| {
                d.key_context("MainView")
                    .on_action(
                        cx.listener(|this, _: &Dismiss, window, cx| {
                            this.dismiss_beside(window, cx)
                        }),
                    )
                    .on_action(cx.listener(
                        |this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                            this.dismiss_beside(window, cx)
                        },
                    ))
            })
            .map(|d| self.with_drags(d, cx))
            .size_full()
            .relative()
            .when(
                crate::theme::backdrop(cx).is_none() && !crate::theme::floating(cx),
                |d| d.bg(theme.background),
            )
            .text_color(theme.foreground)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom(page_bottom(cx))
                    .left_0()
                    .w(list_width)
                    .child(main),
            )
            .children(panel)
            .children(self.panel_drag_layer(cx))
            .children(self.task_drag_listener(cx))
            .children(self.render_modal(cx))
            .children(self.render_closing_dialog(cx))
            .children(self.compose_drag_layer(cx))
            .children(crate::image_view::overlay(window, cx))
            .children(self.fault_card(px(8.), cx))
            .into_any_element()
    }
}

impl MainView {
    fn render_hosted(
        &mut self,
        pane: Entity<crate::AiPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.hold_fault(cx);
        self.return_from_keys(window, cx);
        let reuse = self.parts.begin(window, cx);
        let theme = cx.theme().clone();
        let unlocked = self.unlocked(cx);
        let width = window.viewport_size().width;
        self.frame.wide = width >= TASKS_MIN;
        let header = self
            .parts
            .place(PART_HEADER, draw_header, crate::part::full(), cx);
        let content = if unlocked {
            self.parts.watch(&pane, cx);
            self.parts.view(pane, crate::part::full())
        } else {
            self.panel_closing = None;
            self.render_lock_screen(cx).into_any_element()
        };
        let panel = if unlocked {
            let panel_width = self.panel_split(width);
            self.render_panel_motion(panel_width, window, cx)
        } else {
            None
        };
        let covered = !matches!(self.modal, Modal::None)
            || self.sub_modal.is_some()
            || self.pane_overlay.is_some()
            || self.faults_open
            || !unlocked
            || crate::keys_help::is_open(window, cx)
            || crate::image_view::is_open(window, cx);
        col()
            .id("main-view")
            .key_context(crate::FRAME_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if this.dismiss_profile_menu(window, cx) {
                    return;
                }
                if this.frame_open() {
                    this.dismiss_in(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::shortcuts::OpenSettings, window, cx| {
                    if this.modal != Modal::None || this.sub_modal.is_some() {
                        cx.propagate();
                        return;
                    }
                    this.open_appearance(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleAi, window, cx| this.toggle_ai(window, cx)))
            .size_full()
            .relative()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(div().flex_none().w_full().h(HEADER_HEIGHT).child(header))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(content)
                    .children(panel),
            )
            .children(unlocked.then(|| self.place_modal(cx)).flatten())
            .children(self.render_closing_dialog(cx))
            .children(self.compose_drag_layer(cx))
            .children(self.fault_card(HEADER_HEIGHT + px(8.), cx))
            .child(crate::browser::frame_end_kept(covered, reuse, window, cx))
            .into_any_element()
    }

    fn split_right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let split = malakt_core::panes::Action::Split(malakt_core::panes::Dir::Right);
        let Some(pane) = self.hosted.clone() else {
            self.pane_action(split, window, cx);
            return;
        };
        let panes = pane.update(cx, |pane, cx| pane.window_panes(window, cx));
        panes.update(cx, |panes, cx| panes.pane_action(split, window, cx));
        pane.update(cx, |_, cx| cx.notify());
    }

    fn sidebar_button(&self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let base = button("toggle-sidebar")
            .icon(app_icon("menu"))
            .ghost()
            .small()
            .tooltip(say!("メニュー"));
        let pane = self.hosted.clone();
        let lists = pane
            .as_ref()
            .is_none_or(|pane| pane.read(cx).mode == PaneMode::ChatWindow);
        if lists {
            return feel::gloss(base.on_click(cx.listener(move |this, _, window, cx| {
                match this.hosted.clone() {
                    Some(pane) => pane.update(cx, |pane, cx| pane.toggle_chats(window, cx)),
                    None => this.toggle_sidebar(wide, cx),
                }
            })))
            .into_any_element();
        }
        let view = cx.entity().downgrade();
        let pane = pane.map(|pane| pane.downgrade());
        base.pop_menu_at(Anchor::TopLeft, move |menu, window, cx| {
            let panes = pane
                .as_ref()
                .and_then(|pane| pane.upgrade())
                .and_then(|pane| pane.read(cx).panes())
                .map(|panes| panes.downgrade());
            window_menu(menu, Some(view.clone()), panes, window, cx)
        })
    }

    pub(crate) fn frame_open(&self) -> bool {
        self.modal != Modal::None
            || self.sub_modal.is_some()
            || self.detail.is_some()
            || self.pane_overlay.is_some()
            || self.faults_open
    }
}

const PART_HEADER: usize = 0;
const PART_SIDE: usize = 1;
const PART_PAGE: usize = 2;
const PART_PANEL: usize = 3;
const PART_MODAL: usize = 4;
const PART_SETTINGS_NAV: usize = 5;
const PART_SETTINGS_LIST: usize = 6;
const PART_SETTINGS_PREVIEW: usize = 7;

fn draw_settings_nav(
    this: &mut MainView,
    _: &mut Window,
    cx: &mut Context<MainView>,
) -> AnyElement {
    this.settings_nav(cx)
}

fn draw_settings_list(
    this: &mut MainView,
    _: &mut Window,
    cx: &mut Context<MainView>,
) -> AnyElement {
    this.settings_list(cx)
}

fn draw_settings_preview(
    this: &mut MainView,
    _: &mut Window,
    cx: &mut Context<MainView>,
) -> AnyElement {
    this.appearance_preview(cx).into_any_element()
}

fn beside_appearance(
    preview: AnyElement,
    scroll: ListState,
    shown: Vec<crate::state::CustomizeSection>,
) -> impl IntoElement {
    canvas(
        move |content, window, cx| {
            let (top, bottom) = appearance_span(&scroll, &shown)?;
            let seen = scroll.viewport_bounds();
            let height = PREVIEW_FRAME_HEIGHT + window.rem_size() * 2.;
            let left = content.right() - PREVIEW_WIDTH - PREVIEW_INSET;
            let clip = Bounds::from_corners(
                point(left, top.max(seen.top())),
                point(left + PREVIEW_WIDTH, bottom.min(seen.bottom())),
            );
            if clip.size.height <= px(0.) {
                return None;
            }
            let at = point(left, top.max(seen.top()).min(bottom - height));
            let mut preview = div()
                .w(PREVIEW_WIDTH)
                .h(height)
                .child(preview)
                .into_any_element();
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                preview.prepaint_as_root(at, size(PREVIEW_WIDTH, height).into(), window, cx)
            });
            Some((preview, clip))
        },
        |_, preview, window, cx| {
            if let Some((mut preview, clip)) = preview {
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    preview.paint(window, cx)
                });
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn appearance_span(
    scroll: &ListState,
    shown: &[crate::state::CustomizeSection],
) -> Option<(Pixels, Pixels)> {
    let own = |section: &crate::state::CustomizeSection| {
        section.page() == crate::state::SettingsPage::Appearance
    };
    let first = shown.iter().position(own)?;
    let last = shown.iter().rposition(own)?;
    let seen = scroll.viewport_bounds();
    let at = scroll.logical_scroll_top().item_ix;
    if at > last {
        return None;
    }
    let top = if at >= first {
        seen.top()
    } else {
        scroll.bounds_for_item(first)?.top()
    };
    let bottom = scroll
        .bounds_for_item(last)
        .map_or(seen.bottom(), |b| b.bottom());
    Some((top, bottom))
}

fn draw_modal(this: &mut MainView, _: &mut Window, cx: &mut Context<MainView>) -> AnyElement {
    div()
        .size_full()
        .children(this.render_modal(cx))
        .into_any_element()
}

fn over_everything() -> StyleRefinement {
    let mut style = crate::part::full();
    style.position = Some(Position::Absolute);
    style.inset.top = Some(px(0.).into());
    style.inset.left = Some(px(0.).into());
    style
}

fn draw_header(this: &mut MainView, window: &mut Window, cx: &mut Context<MainView>) -> AnyElement {
    let wide = this.frame.wide;
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(this.render_header(this.unlocked(cx), wide, window, cx))
        .into_any_element()
}

fn draw_side(this: &mut MainView, window: &mut Window, cx: &mut Context<MainView>) -> AnyElement {
    this.drops
        .begin_part(crate::drops::ROOT, crate::drops::RANK_SIDE);
    let side = if this.sidebar_hidden {
        this.render_rail(window.rem_size(), cx)
    } else {
        this.render_sidebar(true, window.rem_size(), cx)
            .into_any_element()
    };
    div().size_full().child(side).into_any_element()
}

fn draw_page(this: &mut MainView, window: &mut Window, cx: &mut Context<MainView>) -> AnyElement {
    this.drops
        .begin_part(crate::drops::ROOT, crate::drops::RANK_PAGE);
    let frame = this.frame;
    let main = if frame.menu_only {
        this.render_sidebar(false, window.rem_size(), cx)
            .w_full()
            .flex_1()
            .min_h_0()
            .into_any_element()
    } else if this.artifacts_shown() {
        this.artifacts_page(cx).into_any_element()
    } else {
        match this.nav {
            Nav::Home => this
                .render_home(frame.table, frame.narrow, cx)
                .into_any_element(),
            _ => this.render_list(frame.table, cx).into_any_element(),
        }
    };
    div().size_full().child(main).into_any_element()
}

fn draw_panel(this: &mut MainView, window: &mut Window, cx: &mut Context<MainView>) -> AnyElement {
    this.drops
        .begin_part(crate::drops::ROOT, crate::drops::RANK_PANEL);
    let width = this.frame.panel_width;
    div()
        .size_full()
        .relative()
        .children(this.render_panel_motion(width, window, cx))
        .into_any_element()
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.sub_seen == Some(SubModal::AddAccount)
            && self.sub_modal != Some(SubModal::AddAccount)
        {
            self.caldav_settings.update(cx, |s, cx| s.end_adding(cx));
        }
        self.tick_dialog_motion(window, cx);
        self.compose_focus = [
            Compose::Description,
            Compose::Comment,
            Compose::Status,
            Compose::Edit,
        ]
        .into_iter()
        .find(|which| {
            self.compose_input(*which)
                .focus_handle(cx)
                .is_focused(window)
        });
        self.viewport_width = window.viewport_size().width;
        self.viewport_height = window.viewport_size().height;
        if self.embedded {
            return self.render_embedded(window, cx);
        }
        if let Some(pane) = self.hosted.clone() {
            return self.render_hosted(pane, window, cx);
        }
        let (bot, pane) = crate::bot_focus::of_main(self, cx);
        crate::bot_focus::report(bot, pane, window, cx);
        self.hold_fault(cx);
        self.return_from_keys(window, cx);
        if std::mem::take(&mut self.dialog_focus) {
            self.focus.focus(window, cx);
        }
        let reuse = self.parts.begin(window, cx);
        self.drops
            .begin_part(crate::drops::ROOT, crate::drops::RANK_SHELL);
        if !reuse {
            self.forget_pane_drops(cx);
        }
        let theme = cx.theme().clone();
        let window_width = window.viewport_size().width;
        let ai = self.ai_docked(cx).then(|| self.ai_pane.clone()).flatten();
        let ai_width = ai.as_ref().and_then(|_| {
            let s = self.ai_session.read(cx);
            let shell = s.shell_place == ShellPlace::Docked;
            docked_width(window_width, shell, (s.chat_width, s.shell_width))
        });
        let width = window_width - ai_width.unwrap_or(px(0.));
        let unlocked = self.unlocked(cx);
        let wide = width >= TASKS_MIN;
        let side = wide && crate::session::keeps_sidebar(window.window_handle(), cx);
        let sidebar = if side {
            !self.sidebar_hidden
        } else {
            self.sidebar_open && self.panel.is_none()
        };
        if !unlocked {
            self.panel_closing = None;
            self.forget_hidden_parts();
            return col()
                .size_full()
                .bg(theme.background)
                .text_color(theme.foreground)
                .child(self.render_header(false, wide, window, cx))
                .child(div().flex_1().min_h_0().child(self.render_lock_screen(cx)))
                .child(crate::browser::frame_end(true, window, cx))
                .into_any_element();
        }
        let main_width = if side && sidebar {
            width - px(self.sidebar_width)
        } else if side {
            width - px(RAIL_WIDTH)
        } else {
            width
        };
        let area = Bounds::new(
            point(width - main_width, HEADER_HEIGHT),
            size(
                main_width,
                (window.viewport_size().height - HEADER_HEIGHT).max(px(0.)),
            ),
        );
        let own_width = self
            .layout
            .visible()
            .into_iter()
            .find(|(id, _)| *id == self.primary)
            .map_or(main_width, |(_, rect)| main_width * rect.w);
        self.detail_area = own_width;
        let panel_width = self.panel_split(own_width);
        let beside = panel_width.filter(|_| {
            self.detail.is_some() && !crate::theme::overlay(cx) && !self.artifacts_shown()
        });
        let list_width = own_width - beside.unwrap_or(px(0.));
        let chat_width = self.ai_session.read(cx).chat_width;
        let chat_over = px(chat_width.min(crate::ai::CHAT_MIN_WIDTH + 60.));
        let own_right = self
            .layout
            .visible()
            .into_iter()
            .find(|(id, _)| *id == self.primary)
            .map_or(1., |(_, rect)| rect.x + rect.w);
        let under_chat = match ai_width {
            None if ai.is_some() => (chat_over - main_width * (1. - own_right))
                .max(px(0.))
                .min(own_width),
            _ => px(0.),
        };
        let table = list_width >= px(880.) && !crate::theme::cards(cx);
        self.list_width = f32::from(list_width) / crate::UI_SCALE;
        self.ensure_plugin_views(table, cx);
        if self.row_density != crate::theme::rows(cx) {
            self.size_rows(cx);
        }

        self.frame = crate::state::PartFrame {
            wide,
            table,
            narrow: list_width < NARROW,
            menu_only: !side && sidebar,
            panel_width,
            preview_fits: list_width - under_chat >= NARROW,
            under_chat,
        };
        let main = self
            .parts
            .place(PART_PAGE, draw_page, crate::part::full(), cx);
        if !self.artifacts_shown() {
            self.close_artifact_preview(cx);
        }
        let shows_panel = self.detail.is_some() || self.panel_closing.is_some();
        let panel = (shows_panel && !self.artifacts_shown()).then(|| {
            div()
                .absolute()
                .inset_0()
                .child(
                    self.parts
                        .place(PART_PANEL, draw_panel, crate::part::full(), cx),
                )
                .into_any_element()
        });
        if let Some(ai) = &ai {
            self.parts.watch(ai, cx);
        }
        if let Some(pane) = self.bot_pane.clone() {
            self.parts.watch(&pane, cx);
        }
        self.watch_children(cx);
        let chat_browser = ai.as_ref().map(|ai| ai.read(cx).browser_id());
        let ai = ai.map(|ai| self.parts.view(ai, crate::part::full()));
        let (ai_beside, ai_over) = match ai_width {
            Some(w) => (ai.map(|ai| div().flex_none().h_full().w(w).child(ai)), None),
            None => (
                None,
                ai.map(|ai| {
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(chat_over)
                        .max_w_full()
                        .children(chat_browser.map(crate::browser::lay_over))
                        .child(ai)
                }),
            ),
        };
        let page_fill = page_fill(&theme, cx);
        let body = div()
            .id("main-view")
            .key_context("MainView")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss_in(window, cx)))
            .on_action(
                cx.listener(|this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                    this.dismiss_in(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleAi, window, cx| this.toggle_ai(window, cx)))
            .on_action(cx.listener(|this, _: &PanePrefix, window, cx| {
                let holder = this.focus.clone();
                this.start_pane_prefix(holder, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::ClosePane, window, cx| {
                this.close_pane(this.layout.focus(), window, cx)
            }))
            .when(self.pane_prefix || self.pane_resize, |d| {
                d.capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if this.pane_key(&event.keystroke, window, cx) {
                        crate::caret::cancel(cx);
                        cx.stop_propagation();
                    }
                }))
            })
            .map(|d| self.with_shortcuts(d, cx))
            .map(|d| self.with_drags(d, cx))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(if crate::theme::floating(cx) {
                theme.muted
            } else {
                theme.background
            })
            .text_color(theme.foreground)
            .child(crate::autoscroll::layer(window, cx))
            .children(backdrop_layer(cx))
            .child(crate::db::input_watcher())
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .h(HEADER_HEIGHT)
                    .child(
                        self.parts
                            .place(PART_HEADER, draw_header, crate::part::full(), cx),
                    ),
            )
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .when(side, |d| d.child(self.render_side(cx)))
                    .child(
                        row()
                            .flex_1()
                            .min_h_0()
                            .relative()
                            .when(
                                !crate::theme::floating(cx) && crate::theme::backdrop(cx).is_some(),
                                |d| d.bg(page_fill),
                            )
                            .items_stretch()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .relative()
                                    .when(
                                        crate::theme::floating(cx)
                                            && self.layout.panes().len() == 1,
                                        |d| {
                                            let half = FLOAT_GAP / 2.;
                                            d.child(floating_card(
                                                page_fill,
                                                [half, FLOAT_GAP, FLOAT_GAP, half],
                                                cx,
                                            ))
                                        },
                                    )
                                    .child({
                                        let own = div()
                                            .size_full()
                                            .relative()
                                            .child(
                                                div()
                                                    .id("page")
                                                    .absolute()
                                                    .top_0()
                                                    .bottom(page_bottom(cx))
                                                    .left_0()
                                                    .right(beside.unwrap_or(px(0.)))
                                                    .child(main)
                                                    .test_support()
                                                    .with_animation(
                                                        ElementId::Name(
                                                            format!("page-{:?}", self.nav).into(),
                                                        ),
                                                        appear(160),
                                                        |page, t| {
                                                            page.top(px(8.) * (1. - t)).opacity(t)
                                                        },
                                                    ),
                                            )
                                            .children(panel)
                                            .into_any_element();
                                        let artifacts = self.artifacts_shown();
                                        let own = match (
                                            self.bot_pane.clone().filter(|_| !artifacts),
                                            self.chats_pane.clone().filter(|_| !artifacts),
                                        ) {
                                            (Some(pane), _) => bot_pane_frame(cx)
                                                .child(self.parts.view(pane, crate::part::full()))
                                                .into_any_element(),
                                            (None, Some(pane)) => bot_pane_frame(cx)
                                                .child(self.parts.view(pane, crate::part::full()))
                                                .into_any_element(),
                                            (None, None) if self.task_pane && !artifacts => {
                                                self.render_task_pane(cx)
                                            }
                                            (None, None) => own,
                                        };
                                        let framed = !artifacts
                                            && (self.bot_pane.is_some()
                                                || self.chats_pane.is_some()
                                                || self.task_pane);
                                        let own = if framed
                                            && crate::theme::floating(cx)
                                            && self.layout.panes().len() == 1
                                        {
                                            div()
                                                .size_full()
                                                .pt(FLOAT_GAP / 2. + CARD_LINE)
                                                .child(own)
                                                .into_any_element()
                                        } else {
                                            own
                                        };
                                        self.render_panes(own, area, cx)
                                    }),
                            )
                            .children(ai_beside)
                            .children(ai_over),
                    ),
            )
            .children(self.task_drag_listener(cx))
            .children(self.ws_drag_listener(cx))
            .children(self.panel_drag_layer(cx))
            .children(self.render_update_note(cx))
            .children(self.render_tutorial_card(cx))
            .children(
                (!self.artifacts_page_alone())
                    .then(|| self.place_modal(cx))
                    .flatten(),
            )
            .children(self.render_pane_overlay(cx))
            .children(self.render_closing_dialog(cx))
            .children(self.compose_drag_layer(cx))
            .children(crate::image_view::overlay(window, cx))
            .children(self.fault_card(HEADER_HEIGHT + px(8.), cx))
            .child(crate::browser::frame_end_kept(
                !matches!(self.modal, Modal::None | Modal::Artifacts)
                    || self.sub_modal.is_some()
                    || self.pane_overlay.is_some()
                    || self.column_menu.is_some()
                    || self.faults_open
                    || crate::image_view::is_open(window, cx),
                reuse,
                window,
                cx,
            ))
            .into_any_element();
        self.forget_hidden_parts();
        body
    }
}

impl MainView {
    fn forget_hidden_parts(&self) {
        use crate::drops::{RANK_PAGE, RANK_PANEL, RANK_SIDE};
        for (ix, rank) in [
            (PART_SIDE, RANK_SIDE),
            (PART_PAGE, RANK_PAGE),
            (PART_PANEL, RANK_PANEL),
        ] {
            if !self.parts.placed(ix) {
                self.drops.forget(rank);
            }
        }
    }
}

fn paste_item(view: &WeakEntity<MainView>, cx: &App) -> PopupMenuItem {
    let filled = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .is_some_and(|text| !text.trim().is_empty());
    let view = view.clone();
    PopupMenuItem::new(say!("貼り付け"))
        .disabled(!filled)
        .on_click(move |_, _, cx| {
            let _ = view.update(cx, |this, cx| this.paste_here(cx));
        })
}

fn auto_lock_label(minutes: Option<u32>) -> String {
    match minutes {
        None => say!("しない").to_owned(),
        Some(m) if m % 60 == 0 => say!("{n} 時間", n = m / 60),
        Some(m) => say!("{n} 分", n = m),
    }
}

trait MentionKeys: InteractiveElement + Sized {
    fn mention_keys(self, cx: &mut Context<MainView>) -> Self {
        use gpui_kit::component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp};
        fn take(this: &mut MainView, key: &str, window: &mut Window, cx: &mut Context<MainView>) {
            if this.mention_key(key, window, cx) {
                crate::caret::cancel(cx);
                cx.stop_propagation();
            }
        }
        self.capture_action(
            cx.listener(|this, _: &MoveUp, window, cx| take(this, "up", window, cx)),
        )
        .capture_action(
            cx.listener(|this, _: &MoveDown, window, cx| take(this, "down", window, cx)),
        )
        .capture_action(cx.listener(|this, action: &Enter, window, cx| {
            if !action.secondary && !action.shift {
                take(this, "enter", window, cx)
            }
        }))
        .capture_action(
            cx.listener(|this, _: &IndentInline, window, cx| take(this, "tab", window, cx)),
        )
        .capture_action(
            cx.listener(|this, _: &Escape, window, cx| take(this, "escape", window, cx)),
        )
    }
}

impl<T: InteractiveElement> MentionKeys for T {}

trait DropsFiles: InteractiveElement + Sized {
    fn drops_files_into(self, which: Compose, cx: &mut Context<MainView>) -> Self {
        self.drag_over::<ExternalPaths>(drop_tint)
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                let incoming = crate::state::Incoming::Paths(paths.paths().to_vec());
                this.attach_into(which, incoming, window, cx);
            }))
    }
}

impl<T: InteractiveElement> DropsFiles for T {}

fn shows_images(view: TextView, images: std::collections::HashMap<Id, Arc<Image>>) -> TextView {
    if images.is_empty() {
        return view;
    }
    view.image_source(move |uri| {
        match malakt_core::attachmentlink::id_of(uri.as_ref()).and_then(|id| images.get(id)) {
            Some(image) => ImageSource::Image(image.clone()),
            None => ImageSource::from(uri.clone()),
        }
    })
}

pub fn drop_tint(
    style: StyleRefinement,
    _: &ExternalPaths,
    _: &mut Window,
    cx: &mut App,
) -> StyleRefinement {
    style.bg(cx.theme().primary.opacity(0.15))
}

pub fn text_tint(
    style: StyleRefinement,
    text: &ExternalText,
    _: &mut Window,
    cx: &mut App,
) -> StyleRefinement {
    if malakt_core::weblink::found(text.text()).is_empty() {
        style
    } else {
        style.bg(cx.theme().primary.opacity(0.15))
    }
}

#[derive(Default)]
struct OverlayPressed(Rc<Cell<bool>>);

impl gpui_kit::Global for OverlayPressed {}

pub(crate) fn overlay_grip(id: &'static str, cx: &mut App) -> Stateful<Div> {
    let pressed = cx.default_global::<OverlayPressed>().0.clone();
    window_grip(id, pressed)
}

pub(crate) fn dialog_title(title: SharedString, cx: &mut App) -> Div {
    div()
        .flex_1()
        .relative()
        .text_lg()
        .child(
            overlay_grip("dialog-title-grip", cx)
                .absolute()
                .top(rems(-1.))
                .left(rems(-1.))
                .right_0()
                .bottom_0()
                .test_support(),
        )
        .child(title)
}

pub(crate) fn window_grip(id: impl Into<ElementId>, pressed: Rc<Cell<bool>>) -> Stateful<Div> {
    let released = pressed.clone();
    let moving = pressed.clone();
    div()
        .id(id)
        .window_control_area(WindowControlArea::Drag)
        .when(!cfg!(target_os = "windows"), |d| {
            d.on_mouse_down(MouseButton::Left, move |event, window, _| {
                if event.click_count == 2 {
                    pressed.set(false);
                    if cfg!(target_os = "macos") {
                        window.titlebar_double_click();
                    } else {
                        window.zoom_window();
                    }
                    return;
                }
                pressed.set(true);
            })
            .on_mouse_up(MouseButton::Left, move |_, _, _| released.set(false))
            .on_mouse_move(move |event: &MouseMoveEvent, window, _| {
                if !moving.replace(false) {
                    return;
                }
                if event.pressed_button == Some(MouseButton::Left) {
                    window.start_window_move();
                }
            })
        })
}

fn task_chip(title: SharedString, at: Point<Pixels>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .absolute()
        .left(at.x + px(10.))
        .top(at.y + px(10.))
        .max_w(px(320.))
        .px_3()
        .py_2()
        .rounded(feel::md())
        .border_1()
        .border_color(theme.primary)
        .bg(theme.popover)
        .elevate(Elevation::High, cx)
        .text_sm()
        .truncate()
        .child(title)
}

fn url_chip(url: &str, at: Point<Pixels>, cx: &App) -> Div {
    let theme = cx.theme();
    let shown = malakt_ai::link::shown(url);
    row()
        .absolute()
        .left(at.x + px(10.))
        .top(at.y + px(10.))
        .max_w(px(320.))
        .gap_1()
        .px_3()
        .py_2()
        .rounded(feel::md())
        .border_1()
        .border_color(theme.primary)
        .bg(theme.popover)
        .elevate(Elevation::High, cx)
        .text_sm()
        .child(app_icon(shown.icon).small().flex_none())
        .child(div().min_w_0().truncate().child(shown.label))
}

fn workspace_chip(carried: &crate::far_drag::Carried, at: Point<Pixels>, cx: &App) -> Option<Div> {
    let crate::far_drag::Carried::Workspace {
        name, icon, color, ..
    } = carried
    else {
        return None;
    };
    let theme = cx.theme();
    Some(
        row()
            .absolute()
            .left(at.x + px(10.))
            .top(at.y + px(10.))
            .max_w(px(280.))
            .gap_2()
            .px_3()
            .py_2()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.primary)
            .bg(theme.popover)
            .elevate(Elevation::High, cx)
            .text_sm()
            .child(workspace_icon(
                icon.as_deref(),
                color.as_deref(),
                NAV_ICON_SIZE,
                cx,
            ))
            .child(div().min_w_0().truncate().child(name.clone())),
    )
}

fn tab_chip(name: SharedString, at: Point<Pixels>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .absolute()
        .left(at.x + px(12.))
        .top(at.y + px(12.))
        .px_2()
        .py_1()
        .rounded(px(7.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .text_xs()
        .text_color(theme.foreground)
        .child(name)
}

pub(crate) fn carried_chip(
    carried: &crate::far_drag::Carried,
    at: Point<Pixels>,
    cx: &App,
) -> AnyElement {
    use crate::far_drag::Carried;
    match carried {
        Carried::Task { title, .. } => task_chip(title.clone().into(), at, cx).into_any_element(),
        Carried::Tab { name } => tab_chip(name.clone().into(), at, cx).into_any_element(),
        Carried::Workspace { .. } => match workspace_chip(carried, at, cx) {
            Some(chip) => chip.into_any_element(),
            None => Empty.into_any_element(),
        },
        Carried::Url { url } => url_chip(url, at, cx).into_any_element(),
    }
}

fn enabled_summary<T>(
    list: &malakt_core::Result<Vec<T>>,
    enabled: impl Fn(&T) -> bool,
    verb: &str,
) -> SharedString {
    match list {
        Ok(list) => {
            let on = list.iter().filter(|item| enabled(item)).count();
            view::enabled_summary(list.len(), on, verb).into()
        }
        Err(error) => say!("読めませんでした: {error}", error).into(),
    }
}

fn opener_row(
    id: &'static str,
    icon: &'static str,
    shown: SharedString,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    row()
        .id(id)
        .h_8()
        .px_3()
        .gap_2()
        .rounded(feel::md())
        .border_1()
        .border_color(theme.input)
        .cursor_pointer()
        .text_sm()
        .lit(theme.muted, cx)
        .child(app_icon(icon).small().text_color(theme.muted_foreground))
        .child(div().flex_1().min_w_0().truncate().child(shown))
        .child(
            app_icon("chevron-right")
                .small()
                .text_color(theme.muted_foreground),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn bubble_text_caps_at_99() {
        assert_eq!(bubble_text(0), None);
        assert_eq!(bubble_text(1).as_deref(), Some("1"));
        assert_eq!(bubble_text(99).as_deref(), Some("99"));
        assert_eq!(bubble_text(100).as_deref(), Some("99+"));
    }

    #[::core::prelude::v1::test]
    fn one_digit_fits_in_a_circle() {
        for size in [Bubble::Bell, Bubble::Nav] {
            assert!(
                size.pad() * 2. + size.text() * 0.6 <= size.height(),
                "{size:?}"
            );
            assert!(size.text() < size.height(), "{size:?}");
        }
    }
}
