use malakt_words::{mark, say, tell};
use std::ops::Range;
use std::time::Duration;

use crate::fonts::MonoFont;
use crate::press::{button, Unpressed};
use gpui_kit::base::{ElementExt as _, TestSupportExt, TestTextExt, TextSelection};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonRounded, ButtonVariants};
use gpui_kit::component::input::{
    Copy as CopyText, Enter, Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MoveUp,
    Textarea, TextareaState,
};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Placement, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::ansi::{self, Color};

use crate::ai::{
    self, AgentBatch, AttachedFile, Decision, Item, JobState, KeyState, LineKind, RefKind, Run,
    Session, ShellPlace, ShownFile, ShownRef, ToolState,
};
use crate::ai_pick::{AiPicker, Kind, PickerEvent};
use crate::bubbles::{Bubble, BubbleColors};
use crate::chat_spot::Spot;
use crate::db::{self, Db};
use crate::feel::{self, Grip, Lit, TabLook};
use crate::fit_row::{fit_row, Tight};
use crate::render::{app_icon, file_icon, remove_x, workspace_icon, Framed};
use crate::scroll::{self, Menus};
use crate::shadow::{Elevate, Elevation};
use crate::shell_keys;
use crate::state::{DropTarget, MainView};
use crate::term::{self, TermPane};
use crate::{ClearShell, CloseChats, StopAi};
use malakt_core::bots::{AiBot, Speaker};
use malakt_core::carried;
use malakt_core::mention;
use malakt_core::tutorial::Step;

pub fn chat_help() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Enter", say!("送信")),
        (SEND_NOW_KEY, say!("動いている bot を止めて送信")),
        ("Shift+Enter", say!("改行")),
        ("↑", say!("最後の発言を編集（入力欄が空のとき）")),
        ("Ctrl+C", say!("止める（文字を選んでいればコピー）")),
    ]
}

const SEND_NOW_TIP: &str = if cfg!(target_os = "macos") {
    mark!("止めて送信（⌘Enter）")
} else {
    mark!("止めて送信（Ctrl+Enter）")
};

const SEND_NOW_KEY: &str = if cfg!(target_os = "macos") {
    "⌘Enter"
} else {
    "Ctrl+Enter"
};

pub fn shell_help() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Enter", say!("実行")),
        ("↑ ↓", say!("前に入力したコマンド")),
        ("Ctrl+C", say!("止める（文字を選んでいればコピー）")),
        ("Ctrl+L", say!("画面を消す")),
    ]
}

const EDIT_LINE_HEIGHT: f32 = 1.625;

const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

const TITLE_BAR_HEIGHT: Pixels = px(30.);
const TERM_PAD: Pixels = px(12.);
fn copy_chat_selection(window: &mut Window, cx: &mut App) -> bool {
    crate::md_copy::copy_selection(window, cx)
}

fn copy_menu(
    menu: PopupMenu,
    whole: &'static str,
    text: &SharedString,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let picked = crate::md_copy::selected(window, cx);
    let text = text.clone();
    menu.when(!picked.is_empty(), |menu| {
        menu.item(
            PopupMenuItem::new(say!("選択をコピー")).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(picked.clone()))
            }),
        )
    })
    .item(PopupMenuItem::new(whole).on_click(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()))
    }))
}

fn ask_again_here(pane: &WeakEntity<AiPane>, cx: &mut App) {
    let _ = pane.update(cx, |pane, cx| {
        pane.session.update(cx, |s, cx| s.ask_again(cx))
    });
}

fn ask_elsewhere_here(pane: &WeakEntity<AiPane>, window: &mut Window, cx: &mut App) {
    let _ = pane.update(cx, |pane, cx| {
        pane.picker
            .update(cx, |picker, cx| picker.show_to_resend(window, cx))
    });
}

fn again_icons(ix: usize, pane: &WeakEntity<AiPane>, cx: &App) -> Div {
    let (again, elsewhere) = (pane.clone(), pane.clone());
    row()
        .flex_none()
        .items_center()
        .gap_1()
        .child(div().w(px(1.)).h_3().mx_1().bg(cx.theme().border))
        .child(
            button(("ai-again", ix))
                .ghost()
                .xsmall()
                .icon(app_icon("refresh-cw"))
                .accessibility_label(say!("もう一度"))
                .tooltip(say!("もう一度"))
                .on_click(move |_, _, cx| ask_again_here(&again, cx)),
        )
        .child(
            button(("ai-again-else", ix))
                .ghost()
                .xsmall()
                .icon(app_icon("arrow-left-right"))
                .accessibility_label(say!("別のサービスで"))
                .tooltip(say!("別のサービスで"))
                .on_click(move |_, window, cx| ask_elsewhere_here(&elsewhere, window, cx)),
        )
}

fn again_buttons(
    ix: usize,
    signed_out: Option<&'static str>,
    pane: &WeakEntity<AiPane>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let (ink, red) = (theme.danger_foreground, theme.danger);
    let (again, elsewhere) = (pane.clone(), pane.clone());
    let outlined = move |b: Button| {
        b.custom(
            ButtonCustomVariant::new(cx)
                .color(gpui_kit::transparent_black())
                .foreground(ink)
                .hover(ink.opacity(0.16))
                .active(ink.opacity(0.28)),
        )
        .flex_1()
        .border_1()
        .border_color(ink.opacity(0.5))
    };
    let buttons = row()
        .gap_2()
        .child(
            button(("ai-again", ix))
                .icon(app_icon("refresh-cw"))
                .label(say!("もう一度"))
                .map_button(outlined)
                .small()
                .on_click(move |_, _, cx| ask_again_here(&again, cx)),
        )
        .child(
            button(("ai-again-else", ix))
                .icon(app_icon("arrow-left-right"))
                .label(say!("別のサービスで"))
                .map_button(|b| {
                    b.custom(
                        ButtonCustomVariant::new(cx)
                            .color(ink)
                            .foreground(red)
                            .hover(ink.blend(red.opacity(0.14)))
                            .active(ink.blend(red.opacity(0.3))),
                    )
                    .bg(ink)
                    .flex_1()
                })
                .small()
                .on_click(move |_, window, cx| ask_elsewhere_here(&elsewhere, window, cx)),
        );
    col()
        .gap_2()
        .py_1()
        .child(buttons)
        .children(signed_out.map(|service| {
            let pane = pane.clone();
            row().child(
                button(("ai-sign-in", ix))
                    .icon(app_icon("terminal"))
                    .label(say!("ターミナルでサインイン"))
                    .map_button(outlined)
                    .small()
                    .on_click(move |_, window, cx| {
                        let _ = pane.update(cx, |pane, cx| {
                            pane.session.update(cx, |s, cx| s.sign_in(service, cx));
                            pane.show_terminal_here(window, cx);
                        });
                    }),
            )
        }))
}

fn tool_line(item: &Item) -> Option<String> {
    let Item::Tool { summary, state, .. } = item else {
        return None;
    };
    Some(match state {
        ToolState::Failed(why) => format!("{summary}\n{why}"),
        ToolState::Denied => format!("{summary}\n{}", say!("拒否しました")),
        ToolState::Running | ToolState::Done => summary.to_string(),
    })
}

fn tool_menu(
    menu: PopupMenu,
    text: &SharedString,
    link_from: &str,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let menu = copy_menu(menu, say!("コピー"), text, window, cx);
    match malakt_core::markdown::first_url(link_from) {
        Some(url) => crate::browser::link_items(menu.separator(), url, None, cx),
        None => menu,
    }
}

fn term_font(cx: &App) -> Pixels {
    cx.theme().font_size * (13. / 16.)
}
fn shell_row(cx: &App) -> Pixels {
    cx.theme().font_size * (20. / 16.)
}
const TERM_BG: u32 = 0x0f1115;
const TERM_FG: u32 = 0xd4d7dd;
const TERM_DIM: u32 = 0x7d8590;
const TERM_PROMPT: u32 = 0x7ee787;
const TERM_SELECTION: u32 = malakt_term::SELECTION;

fn term_color(color: Color) -> Hsla {
    rgb(match color {
        Color::Black => 0x484f58,
        Color::Red => 0xff7b72,
        Color::Green => 0x7ee787,
        Color::Yellow => 0xe3b341,
        Color::Blue => 0x79c0ff,
        Color::Magenta => 0xd2a8ff,
        Color::Cyan => 0x76e3ea,
        Color::White => 0xd4d7dd,
        Color::BrightBlack => 0x7d8590,
        Color::BrightRed => 0xffa198,
        Color::BrightGreen => 0xaff5b4,
        Color::BrightYellow => 0xf2cc60,
        Color::BrightBlue => 0xa5d6ff,
        Color::BrightMagenta => 0xe2c5ff,
        Color::BrightCyan => 0xb3f0ff,
        Color::BrightWhite => 0xffffff,
    })
    .into()
}

fn short_path(path: &str) -> String {
    if path.chars().count() <= 24 {
        return path.to_owned();
    }
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let tail = &parts[parts.len().saturating_sub(2)..];
    let short = format!("…/{}", tail.join("/"));
    if short.chars().count() <= 24 {
        short
    } else {
        let name: Vec<char> = parts.last().copied().unwrap_or(path).chars().collect();
        let keep = &name[name.len().saturating_sub(22)..];
        format!("…{}", keep.iter().collect::<String>())
    }
}

pub(crate) fn appear() -> Animation {
    Animation::new(APPEAR).with_easing(ease_out_quint())
}

const APPEAR: Duration = Duration::from_millis(160);

const NAME_SLACK: f32 = 240.;
const LOOKS_WIDTH: f32 = 388.;

pub const CHATS_COLUMN_FROM: f32 = 720.;
const CHATS_WIDTH: f32 = 260.;
const CHATS_MOTION_MS: u64 = 200;

fn chats_motion() -> Animation {
    Animation::new(Duration::from_millis(CHATS_MOTION_MS)).with_easing(ease_out_quint())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Runs,
}

pub fn fail_label(
    title: impl Into<SharedString>,
    error: &str,
    theme: &gpui_kit::component::Theme,
) -> Div {
    let title = title.into();
    let reason = crate::ai::brief_note(error);
    col()
        .flex_1()
        .min_w_0()
        .child(div().truncate().child(title.clone()).test_text(title))
        .child(
            div()
                .text_color(theme.danger)
                .child(reason.clone())
                .test_text(reason),
        )
}

pub fn run_details(run: &Run, theme: &gpui_kit::component::Theme, cx: &App) -> Div {
    let mut body = col().gap_1().px_3().pb_2().text_xs();
    if let (Some(error), true) = (&run.error, run.detail.is_empty()) {
        body = body.child(div().text_color(theme.danger).child(error.clone()));
    }
    for (ix, item) in run.items.iter().enumerate() {
        let (text, color) = match item {
            Item::Tool { summary, state, .. } => (
                match state {
                    ToolState::Failed(why) => format!("{summary}: {why}").into(),
                    _ => summary.clone(),
                },
                theme.muted_foreground,
            ),
            Item::Error(text) if run.error.as_ref() == Some(text) || !run.detail.is_empty() => {
                continue
            }
            Item::Error(text) => (crate::ai::brief_note(text), theme.danger),
            Item::User(text) | Item::Assistant(text) | Item::Notice(text) => {
                (text.clone(), theme.foreground)
            }
            Item::Agent(run) | Item::AgentTalk { run, .. } => (
                say!("{agent} の会話: {id}", agent = run.cli, id = run.id).into(),
                theme.muted_foreground,
            ),
            Item::Thread(_) => continue,
            Item::Agents(batch) => (
                say!(
                    "エージェントに並列で頼んだ作業: {n} 件",
                    n = batch.jobs.len()
                )
                .into(),
                theme.muted_foreground,
            ),
            Item::Choices(options) => (
                options
                    .iter()
                    .map(|o| o.as_ref())
                    .collect::<Vec<_>>()
                    .join(" / ")
                    .into(),
                theme.muted_foreground,
            ),
            Item::Refs(refs) => (
                refs.iter()
                    .map(|r| say!("「{name}」", name = r.name))
                    .collect::<String>()
                    .into(),
                theme.foreground,
            ),
            Item::Files(files) | Item::Made(files) => (
                files
                    .iter()
                    .map(|f| say!("「{name}」", name = f.name))
                    .collect::<String>()
                    .into(),
                theme.foreground,
            ),
        };
        let line = div().text_color(color).child(text);
        body = body.child(match tool_line(item) {
            Some(copied) => {
                let copied: SharedString = copied.into();
                line.id(SharedString::from(format!("run-line-{}-{ix}", run.id)))
                    .test_support()
                    .right_menu(move |menu, window, cx| {
                        tool_menu(menu, &copied, &copied, window, cx)
                    })
                    .into_any_element()
            }
            None => line.into_any_element(),
        });
    }
    if !run.detail.is_empty() {
        let detail = run.detail.clone();
        body = body.child(
            row()
                .gap_1()
                .items_start()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .rounded(feel::md())
                        .overflow_hidden()
                        .bg(theme.muted)
                        .child(
                            div()
                                .id(SharedString::from(format!("run-detail-{}", run.id)))
                                .max_h(px(RUN_DETAIL_HEIGHT))
                                .p_2()
                                .text_color(theme.muted_foreground)
                                .mono_font(cx)
                                .child(
                                    div()
                                        .child(run.detail.clone())
                                        .test_text(run.detail.clone()),
                                )
                                .overflow_y_scrollbar(),
                        ),
                )
                .child(feel::gloss(
                    button(SharedString::from(format!("run-copy-{}", run.id)))
                        .icon(app_icon("copy"))
                        .ghost()
                        .xsmall()
                        .tooltip(say!("コピー"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(detail.to_string()))
                        }),
                )),
        );
    }
    body
}

const RUN_DETAIL_HEIGHT: f32 = 160.;

fn paste_files(session: &WeakEntity<Session>, item: &ClipboardItem, cx: &mut App) -> bool {
    let Some((paths, images)) = pasted_files(item) else {
        return false;
    };
    session
        .update(cx, |s, cx| {
            if !paths.is_empty() {
                s.attach_paths(paths, cx);
            } else {
                for (name, bytes) in images {
                    s.attach_bytes(&name, bytes, cx);
                }
            }
        })
        .is_ok()
}

pub(crate) type Pasted = (Vec<std::path::PathBuf>, Vec<(String, Vec<u8>)>);

pub(crate) fn pasted_files(item: &ClipboardItem) -> Option<Pasted> {
    let mut paths: Vec<std::path::PathBuf> = Vec::new();
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    let mut text = false;
    for entry in item.entries() {
        match entry {
            ClipboardEntry::ExternalPaths(p) => paths.extend(p.paths().iter().cloned()),
            ClipboardEntry::Image(image) => {
                let ext = match image.format {
                    ImageFormat::Jpeg => "jpg",
                    ImageFormat::Webp => "webp",
                    ImageFormat::Gif => "gif",
                    ImageFormat::Svg => "svg",
                    ImageFormat::Bmp => "bmp",
                    ImageFormat::Tiff => "tiff",
                    ImageFormat::Ico => "ico",
                    _ => "png",
                };
                images.push((say!("貼り付けた画像.{ext}", ext), image.bytes.clone()));
            }
            ClipboardEntry::String(s) => text |= !s.text().trim().is_empty(),
        }
    }
    if paths.is_empty() && (images.is_empty() || text) {
        return None;
    }
    if !paths.is_empty() {
        images.clear();
    }
    Some((paths, images))
}

const CHIP_PICTURE: f32 = 44.;
const SENT_PICTURE: f32 = 160.;

fn file_chip(ix: usize, file: &AttachedFile, cx: &mut Context<AiPane>) -> AnyElement {
    let theme = cx.theme().clone();
    let id = file.id;
    let picture = file
        .part
        .as_ref()
        .filter(|part| part.is_image())
        .map(|part| part.path.clone());
    let lead: AnyElement = match &file.part {
        None => Spinner::new().xsmall().into_any_element(),
        Some(part) if part.is_image() => img(part.path.clone())
            .size(px(CHIP_PICTURE) * crate::UI_SCALE)
            .flex_none()
            .rounded(feel::md())
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        Some(_) => app_icon(file_icon(&file.name))
            .size_3()
            .flex_none()
            .into_any_element(),
    };
    let body = row()
        .id(("ai-file-open", ix))
        .min_w_0()
        .gap_1p5()
        .items_center()
        .child(lead)
        .child(div().min_w_0().truncate().child(file.name.clone()))
        .when_some(picture.clone(), |d, path| {
            let name = file.name.clone();
            d.cursor_pointer().on_click(move |_, window, cx| {
                crate::image_view::open(path.clone(), name.clone(), window, cx)
            })
        })
        .test_support();
    row()
        .id(("ai-file", ix))
        .max_w_full()
        .gap_1()
        .pr_0p5()
        .items_center()
        .rounded(feel::md())
        .bg(theme.secondary)
        .text_xs()
        .map(|d| match picture {
            Some(_) => d.p_0p5().hover(|s| s.bg(theme.secondary_hover)),
            None => d.pl_2().h_6(),
        })
        .child(body)
        .child(
            remove_x(
                ("ai-file-remove", ix),
                say!("ファイルを外す"),
                cx.listener(move |this, _, _, cx| {
                    this.session.update(cx, |s, cx| s.detach_file(id, cx));
                }),
                cx,
            )
            .test_support(),
        )
        .test_support()
        .into_any_element()
}

fn sent_file(n: usize, file: &ShownFile, session: &Entity<Session>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (path, name, session) = (file.path.clone(), file.name.clone(), session.downgrade());
    let open = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
        if path.exists() {
            cx.open_with_system(&path);
        } else {
            let _ = session.update(cx, |s, cx| s.file_gone(&name, cx));
        }
    };
    let tip = file.name.clone();
    let tooltip = move |window: &mut Window, cx: &mut App| {
        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
    };
    if file.image && file.path.exists() {
        let (path, name) = (file.path.clone(), file.name.clone());
        return div()
            .id(("ai-sent-file", n))
            .size(px(SENT_PICTURE) * crate::UI_SCALE)
            .rounded(feel::lg())
            .overflow_hidden()
            .border_1()
            .border_color(theme.border)
            .cursor_pointer()
            .hover(|s| s.border_color(theme.primary))
            .child(
                img(file.path.clone())
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
            .tooltip(tooltip)
            .on_click(move |_, window, cx| {
                crate::image_view::open(path.clone(), name.clone(), window, cx)
            })
            .test_support()
            .into_any_element();
    }
    row()
        .id(("ai-sent-file", n))
        .max_w(relative(0.9))
        .gap_1p5()
        .px_2()
        .h_8()
        .items_center()
        .rounded(feel::lg())
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .cursor_pointer()
        .hover(|s| s.border_color(theme.primary))
        .text_sm()
        .child(app_icon(file_icon(&file.name)).size_4().flex_none())
        .child(div().min_w_0().truncate().child(file.name.clone()))
        .tooltip(tooltip)
        .on_click(open)
        .test_support()
        .into_any_element()
}

fn made_file_row(n: usize, file: &ShownFile, session: &Entity<Session>, cx: &App) -> AnyElement {
    let shown = sent_file(n, file, session, cx);
    if !crate::playback::plays(&file.path) {
        return shown;
    }
    let playing = crate::playback::is_playing(&file.path, cx);
    let (icon, tip) = if playing {
        ("square", say!("停止"))
    } else {
        ("play", say!("再生"))
    };
    let (path, name, session) = (file.path.clone(), file.name.clone(), session.downgrade());
    row()
        .gap_1()
        .items_center()
        .child(
            button(("ai-made-play", n))
                .icon(app_icon(icon))
                .tooltip(tip)
                .ghost()
                .small()
                .on_click(move |_, window, cx| {
                    if !path.exists() {
                        let _ = session.update(cx, |s, cx| s.file_gone(&name, cx));
                        return;
                    }
                    let (shown, name) = (window.window_handle(), name.clone());
                    crate::playback::toggle(path.clone(), cx, move |why, cx| {
                        let text = say!("「{name}」を再生できませんでした: {why}", name, why);
                        let _ = shown.update(cx, |_, window, cx| {
                            crate::artifact_save::tell(Err(text), window, cx)
                        });
                    });
                }),
        )
        .child(shown)
        .into_any_element()
}

pub(crate) fn icon_button(id: &'static str, icon: &str, tip: &'static str) -> Unpressed {
    button(id).icon(app_icon(icon)).tooltip(tip).ghost().small()
}

pub fn ask_placeholder(name: &str) -> SharedString {
    let gap = if name.ends_with(|c: char| c.is_ascii_alphanumeric()) {
        " "
    } else {
        ""
    };
    let name = format!("{name}{gap}");
    say!("{name}に聞く", name).trim_end().to_owned().into()
}

const BUBBLE: Pixels = px(18.);
const COMPOSER: Pixels = px(21.);

const ROUND: Pixels = px(32.);
const ROUND_GAP: Pixels = px(4.);
const BAR: Pixels = px(48.);

fn round_row(items: usize) -> Pixels {
    let n = items as f32;
    ROUND * n + ROUND_GAP * (n - 1.).max(0.)
}

fn round_button(id: &'static str, icon: &str, tip: &'static str, cx: &App) -> Unpressed {
    let theme = cx.theme();
    icon_button(id, icon, tip)
        .size(ROUND)
        .flex_none()
        .rounded_full()
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary)
}

pub const TASKS_MIN: Pixels = px(860.);
const CHAT_MIN: Pixels = px(320.);

pub fn docked_width(
    window_width: Pixels,
    shell_docked: bool,
    (chat, shell): (f32, f32),
) -> Option<Pixels> {
    let room = window_width - TASKS_MIN;
    if room < CHAT_MIN {
        None
    } else if side_by_side(window_width, shell_docked, shell) {
        Some(room.min(px(chat) + px(shell)))
    } else {
        Some(room.min(px(chat)))
    }
}

fn docked_chat_width(window_width: Pixels, shell_docked: bool, widths: (f32, f32)) -> f32 {
    match docked_width(window_width, shell_docked, widths) {
        Some(docked) => {
            let docked = f32::from(docked) / crate::UI_SCALE;
            if side_by_side(window_width, shell_docked, widths.1) {
                docked - widths.1
            } else {
                docked
            }
        }
        None => widths.0.min(ai::CHAT_MIN_WIDTH + 60.),
    }
}

fn side_by_side(window_width: Pixels, shell_docked: bool, shell: f32) -> bool {
    shell_docked && window_width - TASKS_MIN >= CHAT_MIN + px(shell)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneMode {
    Docked,
    ChatWindow,
    ShellWindow,
    Threads,
    Pane,
    ShellPane,
}

pub struct Pulse;

impl Render for Pulse {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().absolute().size_0()
    }
}

#[derive(Default, PartialEq)]
struct ChatSeen {
    items: Vec<ItemSeen>,
    rest: ChatRest,
}

type ItemSeen = (
    Item,
    Option<i64>,
    Option<(i64, Option<i64>)>,
    Option<ai::Waiting>,
);

#[derive(Default, PartialEq)]
struct ChatRest {
    conversation: String,
    bot: Option<String>,
    busy: bool,
    open_choices: Option<usize>,
    reactions: Vec<(usize, Vec<ai::Reaction>)>,
    edited: Vec<usize>,
    asked: Vec<(usize, SharedString)>,
}

impl ChatSeen {
    fn of(session: &Session, cx: &App) -> Self {
        let items = session
            .shown_items()
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                (
                    item.clone(),
                    session.item_times.get(&ix).copied(),
                    session.tool_spans.get(&ix).copied(),
                    matches!(item, Item::User(_))
                        .then(|| session.waiting_at(ix, cx))
                        .flatten(),
                )
            })
            .collect();
        fn sorted<T>(mut v: Vec<(usize, T)>) -> Vec<(usize, T)> {
            v.sort_by_key(|(ix, _)| *ix);
            v
        }
        let mut edited: Vec<usize> = session.edited.iter().copied().collect();
        edited.sort_unstable();
        Self {
            items,
            rest: ChatRest {
                conversation: session.chat_id().to_string(),
                bot: session.bot.clone(),
                busy: session.busy,
                open_choices: session.open_choices(),
                reactions: sorted(
                    session
                        .reactions
                        .iter()
                        .map(|(ix, r)| (*ix, r.clone()))
                        .collect(),
                ),
                edited,
                asked: sorted(
                    session
                        .asked
                        .iter()
                        .map(|(ix, by)| (*ix, by.clone()))
                        .collect(),
                ),
            },
        }
    }

    fn changed_from(&self, now: &Self) -> Option<usize> {
        if self.rest != now.rest || now.items.len() < self.items.len() {
            return None;
        }
        Some(
            self.items
                .iter()
                .zip(&now.items)
                .position(|(a, b)| a != b)
                .unwrap_or(self.items.len()),
        )
    }
}

thread_local! {
    static STREAM_DRAWN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn stream_draws() -> u64 {
    STREAM_DRAWN.with(std::cell::Cell::get)
}

pub struct Streaming {
    pane: WeakEntity<AiPane>,
}

impl Render for Streaming {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        STREAM_DRAWN.with(|drawn| drawn.set(drawn.get() + 1));
        self.pane
            .update(cx, |pane, cx| pane.render_streaming(cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

pub struct AiPane {
    pub(crate) panes: Option<Entity<MainView>>,
    pub(crate) session: Entity<Session>,
    pub(crate) db: Entity<Db>,
    pub mode: PaneMode,
    main: Option<WeakEntity<MainView>>,
    pub hosted: bool,
    dock_back: bool,
    face_edit: bool,
    draft_bot: Option<String>,
    left_texts: std::collections::HashMap<String, SharedString>,
    left_carried: std::collections::HashMap<String, Entity<Session>>,
    naming: Option<(String, String)>,
    bot_name: Entity<InputState>,
    bot_edit_focus: FocusHandle,
    pub drops: std::rc::Rc<crate::drops::Surface>,
    focus: FocusHandle,
    shell_focus: FocusHandle,
    prefix_focus: FocusHandle,
    term: Entity<TermPane>,
    browser: Entity<crate::browser::BrowserPane>,
    pub shell_wide: bool,
    bar_pressed: bool,
    strip_pressed: std::rc::Rc<std::cell::Cell<bool>>,
    window_title: SharedString,
    asking: SharedString,
    reacting: Option<usize>,
    react_query: Entity<InputState>,
    editing: Option<usize>,
    held_message: Option<ai::ThreadOf>,
    editing_said: Option<u64>,
    edit_input: Entity<TextareaState>,
    input: Entity<TextareaState>,
    call_active: usize,
    calls_closed: Option<SharedString>,
    calls_scroll: ScrollHandle,
    pub settings: Entity<crate::ai_settings::AiSettings>,
    pub settings_open: bool,
    pub picker: Entity<AiPicker>,
    pub side: Option<Side>,
    pub chats_drawer: bool,
    chats_closing: bool,
    branch: Option<Entity<AiPane>>,
    branch_open: bool,
    branch_turns: usize,
    branch_host: Option<WeakEntity<AiPane>>,
    branch_marks: Vec<(usize, ai::ThreadMark)>,
    drop_over: bool,
    chats_turns: usize,
    column_turns: usize,
    chats_fit: bool,
    chats_focus: FocusHandle,
    chats_search: Entity<InputState>,
    run_open: Option<String>,
    resize: Option<Resize>,
    open_tools: std::collections::HashSet<usize>,
    talk: Option<(String, String)>,
    clock: Option<Task<()>>,
    pulse: Entity<Pulse>,
    streaming: Entity<Streaming>,
    stream_text: Entity<gpui_kit::component::text::TextViewState>,
    stream_seen: ((bool, bool), (Option<String>, Option<String>)),
    rows: std::cell::RefCell<crate::part::Rows<AiPane>>,
    row_times: std::cell::RefCell<std::collections::HashMap<usize, i64>>,
    held_rows: std::cell::RefCell<Vec<usize>>,
    row_shown: std::cell::RefCell<std::collections::HashMap<usize, std::time::Instant>>,
    row_bot: std::cell::RefCell<SharedString>,
    row_colors: std::cell::RefCell<Option<(BubbleColors, BubbleColors)>>,
    row_setting: std::cell::RefCell<Option<(malakt_core::localpath::Kinds, String)>>,
    chat_seen: ChatSeen,
    seen_outside: Option<(Option<String>, Option<String>, bool)>,
    notices_chat: Option<String>,
    thread_watch: Vec<Subscription>,
    thread_scroll: ScrollHandle,
    chat_scroll: ScrollHandle,
    chat_bar: Entity<crate::scroll::Bar>,
    tab_scroll: ScrollHandle,
    tab_area: std::rc::Rc<std::cell::Cell<Pixels>>,
    tab_shown: std::cell::Cell<Option<TabView>>,
    tab_reveal: std::rc::Rc<std::cell::Cell<bool>>,
    group_edit: Option<GroupEdit>,
    shell_scroll: UniformListScrollHandle,
    shell_input: Entity<InputState>,
    history_at: Option<usize>,
    history_draft: String,
    shell_rows: ansi::Rows,
    rows_key: (EntityId, u64),
    shell_cols: usize,
    shell_cell: Pixels,
    shell_left: Pixels,
    shell_sel: Option<(ShellPos, ShellPos)>,
    shell_dragging: bool,
    copied: bool,
    seen: usize,
    seen_tail: (usize, bool),
    seen_streamed: usize,
    stream_follow: Option<Pixels>,
    spot: crate::chat_spot::Held,
    md_cache:
        std::cell::RefCell<std::collections::HashMap<usize, (SharedString, SharedString, bool)>>,
    md_paths: std::cell::Cell<Option<malakt_core::localpath::Kinds>>,
    tray_mark: u64,
    _subscriptions: Vec<Subscription>,
}

pub(crate) fn keep_dropped(pane: Entity<AiPane>, cx: &mut App) {
    let window = pane.read(cx).settings.read(cx).window();
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            pane.update(cx, |pane, cx| pane.keep_typed(window, cx))
        });
    });
}

pub const THREADS_TITLE: &str = mark!("並列の会話");

fn now_ms() -> i64 {
    malakt_core::now_ms()
}

fn thread_state(done: bool, failed: bool, theme: &gpui_kit::component::Theme) -> AnyElement {
    if !done {
        return Spinner::new().small().into_any_element();
    }
    div()
        .flex_none()
        .text_color(if failed { theme.danger } else { theme.success })
        .child(app_icon(if failed { "circle-x" } else { "circle-check" }).size_3p5())
        .into_any_element()
}

fn row() -> Div {
    div().flex().flex_row().items_center()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ShellPos {
    pub line: usize,
    pub byte: usize,
}

fn ordered(sel: (ShellPos, ShellPos)) -> (ShellPos, ShellPos) {
    if sel.0 <= sel.1 {
        sel
    } else {
        (sel.1, sel.0)
    }
}

fn byte_at(text: &str, range: Range<usize>, x: Pixels, cell: Pixels) -> usize {
    let mut left = px(0.);
    for (ix, c) in text[range.clone()].char_indices() {
        let width = cell * ansi::width(c) as f32;
        if x < left + width / 2. {
            return range.start + ix;
        }
        left += width;
    }
    range.end
}

fn selected_text(lines: &[&str], dropped: usize, sel: (ShellPos, ShellPos)) -> String {
    let (from, to) = ordered(sel);
    let mut out = Vec::new();
    for line in from.line..=to.line {
        let Some(text) = line.checked_sub(dropped).and_then(|ix| lines.get(ix)) else {
            continue;
        };
        let start = if line == from.line {
            from.byte.min(text.len())
        } else {
            0
        };
        let end = if line == to.line {
            to.byte.min(text.len())
        } else {
            text.len()
        };
        out.push(text.get(start..end.max(start)).unwrap_or_default());
    }
    out.join("\n")
}

fn mark_end(text: &str) -> usize {
    ["$ ", "> "]
        .iter()
        .filter_map(|mark| text.find(mark).map(|ix| ix + 1))
        .min()
        .unwrap_or(0)
}

fn col() -> Div {
    div().flex().flex_col()
}

pub(crate) fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    div()
        .id(id)
        .h_7()
        .px_2p5()
        .gap_1()
        .flex()
        .flex_none()
        .items_center()
        .rounded(feel::md())
        .border_1()
        .text_xs()
        .cursor_pointer()
        .active(|s| s.opacity(0.6))
        .when(active, |d| {
            d.bg(theme.primary)
                .text_color(theme.primary_foreground)
                .border_color(theme.primary)
                .child(app_icon("check").size_3())
        })
        .when(!active, |d| {
            d.border_color(theme.input)
                .bg(theme.background)
                .hover(|s| s.bg(theme.secondary_hover).border_color(theme.primary))
        })
        .child(label.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolShell {
    Term(Option<u64>),
    Page(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resize {
    Chat,
    Shell,
}

pub fn show_drop_over(
    old: Option<WeakEntity<AiPane>>,
    new: Option<WeakEntity<AiPane>>,
    cx: &mut App,
) {
    for (pane, on) in [
        (old.filter(|o| Some(o) != new.as_ref()), false),
        (new, true),
    ] {
        let Some(pane) = pane else {
            continue;
        };
        let _ = pane.update(cx, |pane, cx| {
            if pane.drop_over != on {
                pane.drop_over = on;
                cx.notify();
            }
        });
    }
}

const TAB_FULL: f32 = 220.;
const TAB_SELECTED: f32 = 180.;
const TAB_NAMED: f32 = 80.;
const TAB_CLOSABLE: f32 = 150.;
const TAB_ICON: f32 = 36.;
const TAB_CHIP: f32 = 84.;
const TAB_GROUP_EDGE: f32 = 6.;
const TAB_GRIP: f32 = 24.;
const TAB_COLUMN: f32 = 220.;
const TAB_BAR_GUTTER: f32 = 16.;

type TabView = (Option<u64>, usize, Pixels);

fn selected_tab_width(area: Pixels, taken: Pixels, others: f32) -> Pixels {
    let wide = px(TAB_SELECTED).min(area - px(90.)).max(px(96.));
    let fit = area - taken - px(TAB_ICON) * others;
    if fit < px(TAB_NAMED) {
        wide
    } else {
        wide.min(fit)
    }
}

struct ListedTab {
    id: Option<u64>,
    label: SharedString,
    icon: &'static str,
    favicon: Option<std::sync::Arc<RenderImage>>,
    loading: bool,
}

type ListedGroup = Option<(SharedString, Hsla)>;

impl AiPane {
    pub(crate) fn browser_id(&self) -> EntityId {
        self.browser.entity_id()
    }

    pub fn new(
        mode: PaneMode,
        main: Option<WeakEntity<MainView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = ai::shared(cx);
        let session = match mode {
            PaneMode::Threads => {
                let s = shared.read(cx);
                let wanted = s.threads_show.clone();
                s.parallel
                    .iter()
                    .rev()
                    .find(|p| {
                        wanted
                            .as_deref()
                            .is_none_or(|id| p.session.read(cx).chat_id() == id)
                    })
                    .or(s.parallel.last())
                    .map_or_else(|| shared.clone(), |p| p.session.clone())
            }
            _ => shared.clone(),
        };
        let db = db::shared(cx);
        let drops = std::rc::Rc::new(crate::drops::Surface::default());
        crate::drops::register(&drops, window.window_handle(), None, cx);
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .submit_on_enter(true)
                .auto_grow(1, 8)
                .placeholder(ask_placeholder("AI bot"))
        });
        let edit_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .submit_on_enter(true)
                .auto_grow(1, usize::MAX)
        });
        let settings = cx.new(|cx| crate::ai_settings::AiSettings::new(window, cx));
        settings.update(cx, |settings, cx| settings.follow(session.clone(), cx));
        let bot_name = cx.new(|cx| InputState::new(window, cx));
        let shell_input = cx.new(|cx| InputState::new(window, cx));
        let chats_search = cx.new(|cx| InputState::new(window, cx).placeholder(mark!("検索")));
        let react_query = cx.new(|cx| InputState::new(window, cx).placeholder(mark!("検索")));
        let picker = cx.new(|cx| AiPicker::new(session.clone(), "ai-pick-row", window, cx).whole());
        term::shared(cx).update(cx, |terms, cx| terms.load_profiles(cx));

        let stream_text = cx.new(|cx| {
            gpui_kit::component::text::TextViewState::markdown("", cx).cull_far_blocks(true)
        });
        let mut subscriptions =
            vec![
                cx.observe_self(|this, _| this.rows.borrow_mut().redraw()),
                cx.observe(&stream_text, |this, _, cx| this.catch_up(cx)),
                cx.observe(&session, |this, _, cx| this.sync(cx)),
                cx.subscribe(&session, |this, _, _: &ai::TextChanged, cx| {
                    this.text_changed(cx)
                }),
                cx.observe(&picker, |this, _, cx| {
                    crate::part::quiet_redraw(&this.pulse, cx)
                }),
                cx.subscribe_in(
                    &picker,
                    window,
                    |this, _, event: &PickerEvent, window, cx| {
                        if *event == PickerEvent::Resend {
                            this.session.update(cx, |s, cx| s.ask_again(cx));
                            return;
                        }
                        if *event != PickerEvent::Picked {
                            this.open_settings(window, cx);
                        }
                        this.settings.update(cx, |s, cx| match event {
                            PickerEvent::Added => {
                                s.stop_fitting(cx);
                                s.focus_custom(window, cx)
                            }
                            PickerEvent::Picked | PickerEvent::Resend => {
                                s.stop_fitting(cx);
                            }
                            PickerEvent::Unset(provider) => s.fit(*provider, cx),
                        });
                        cx.notify();
                    },
                ),
                cx.observe(&term::shared(cx), |this, _, cx| {
                    crate::part::quiet_redraw(&this.pulse, cx)
                }),
                cx.observe(&db, |this, db, cx| {
                    if db.read(cx).unlocked {
                        this.redraw_rows_reading_the_db(cx);
                    } else {
                        this.md_cache.take();
                        this.rows.borrow_mut().redraw();
                    }
                    crate::part::quiet_redraw(&this.pulse, cx)
                }),
                cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter {
                            secondary: true, ..
                        } => this.submit_now(window, cx),
                        InputEvent::PressEnter { shift: false, .. } => this.submit(window, cx),
                        InputEvent::Change => {
                            this.call_active = 0;
                            this.calls_closed = None;
                            this.calls_scroll.scroll_to_item(0);
                            this.absorb_task_links(window, cx);
                            crate::part::quiet_redraw(&this.pulse, cx);
                        }
                        _ => {}
                    }
                }),
                cx.subscribe_in(
                    &edit_input,
                    window,
                    |this, _, event: &InputEvent, window, cx| match event {
                        InputEvent::PressEnter { shift: false, .. } | InputEvent::Blur => {
                            this.commit_edit(window, cx)
                        }
                        InputEvent::Change => this.redraw_row(this.editing, cx),
                        _ => {}
                    },
                ),
                cx.observe(&settings, |this, _, cx| {
                    crate::part::quiet_redraw(&this.pulse, cx)
                }),
                cx.subscribe(&chats_search, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        crate::part::quiet_redraw(&this.pulse, cx);
                    }
                }),
                cx.subscribe(
                    &react_query,
                    |this, _, event: &InputEvent, cx| match event {
                        InputEvent::Change => this.redraw_row(this.reacting, cx),
                        InputEvent::PressEnter { .. } => this.react_with_first_found(cx),
                        _ => {}
                    },
                ),
                cx.subscribe_in(
                    &bot_name,
                    window,
                    |this, _, event: &InputEvent, window, cx| match event {
                        InputEvent::PressEnter { .. } => {
                            this.save_bot_name(cx);
                            this.focus_input(window, cx);
                        }
                        InputEvent::Blur => this.save_bot_name(cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    },
                ),
                cx.subscribe_in(
                    &shell_input,
                    window,
                    |this, _, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::PressEnter { .. }) {
                            this.run_line(window, cx);
                        }
                    },
                ),
                cx.on_release(|this, cx| this.keep_spot(cx)),
                cx.on_app_quit(|this, cx| {
                    this.keep_spot(cx);
                    async {}
                }),
                cx.on_release({
                    let me = cx.entity_id();
                    let here = crate::ipc::win_ref(window.window_handle(), cx);
                    move |this, cx| {
                        if crate::session::is_quitting(cx) {
                            return;
                        }
                        let (session, mode, dock_back) =
                            (this.session.clone(), this.mode, this.dock_back);
                        cx.defer(move |cx| {
                            let held = match mode {
                                PaneMode::ChatWindow => session.clone(),
                                _ => ai::shared(cx),
                            };
                            held.update(cx, |s, cx| match mode {
                                PaneMode::ShellPane => {
                                    let place = ShellPlace::Pane(crate::ipc::view_ref(me, cx));
                                    s.leave_shell(place, dock_back, cx)
                                }
                                PaneMode::ShellWindow => {
                                    s.leave_shell(ShellPlace::Window(here), dock_back, cx)
                                }
                                PaneMode::Pane => s.release_guest(&session, cx),
                                PaneMode::Threads => s.set_threads(None, None, None, cx),
                                PaneMode::ChatWindow => s.set_chat_window(None, cx),
                                PaneMode::Docked => {}
                            })
                        });
                    }
                }),
            ];
        if mode == PaneMode::Threads {
            subscriptions.push(cx.observe(&shared, |_, _, cx| cx.notify()));
        }
        if let Some(usage) = crate::usage::present(cx) {
            subscriptions.push(cx.observe(&usage, |this, _, cx| {
                crate::part::quiet_redraw(&this.pulse, cx)
            }));
        }
        subscriptions.push(cx.observe(&shared, |this, _, cx| this.follow_shell_owner(cx)));
        subscriptions.push(cx.observe(&shared, |this, _, cx| this.sync_branch_marks(cx)));
        if mode == PaneMode::Pane {
            subscriptions.push(cx.observe(&shared, |this, shared, cx| {
                let mark = shared.read(cx).tray_mark(cx);
                if mark != this.tray_mark {
                    this.tray_mark = mark;
                    cx.notify();
                }
            }));
        }
        let slot = match mode {
            PaneMode::ChatWindow => Some(0),
            PaneMode::ShellWindow => Some(1),
            PaneMode::Docked | PaneMode::Threads | PaneMode::Pane | PaneMode::ShellPane => None,
        };
        if let Some(slot) = slot {
            if slot == 0 {
                subscriptions.push(cx.observe_in(&shared, window, |this, _, window, cx| {
                    this.type_asked(window, cx)
                }));
                cx.defer_in(window, |this, window, cx| this.type_asked(window, cx));
            }
            cx.observe_window_bounds(window, move |_, window, cx| {
                let b = window.bounds();
                let now = Some([
                    f32::from(b.origin.x),
                    f32::from(b.origin.y),
                    f32::from(b.size.width),
                    f32::from(b.size.height),
                ]);
                let moved = ai::shared(cx).update(cx, |s, cx| s.set_window_bounds(slot, now, cx));
                if moved {
                    crate::session::save_soon(cx);
                }
            })
            .detach();
        }
        if !matches!(mode, PaneMode::ShellWindow | PaneMode::ShellPane)
            && session.read(cx).key == KeyState::Unknown
        {
            session.update(cx, |s, cx| s.refresh_key(cx));
        }
        let seen = session.read(cx).shown_items().len();
        if mode == PaneMode::ChatWindow && session.read(cx).window_panes.is_some() {
            cx.defer_in(window, |this, window, cx| this.restore_panes(window, cx));
        }
        let chat_scroll = ScrollHandle::new();
        let chat_bar = crate::scroll::Bar::new("ai-messages", &chat_scroll, cx);
        let shown_session = session.entity_id();
        let draft_bot = session.read(cx).draft_owner(cx);
        Self {
            session,
            db,
            mode,
            main,
            panes: None,
            face_edit: false,
            draft_bot,
            left_texts: Default::default(),
            left_carried: Default::default(),
            naming: None,
            bot_name,
            bot_edit_focus: cx.focus_handle(),
            drops,
            focus: cx.focus_handle(),
            shell_focus: cx.focus_handle(),
            prefix_focus: cx.focus_handle(),
            term: cx.new(TermPane::new),
            browser: cx.new(|cx| crate::browser::BrowserPane::new(window, cx)),
            shell_wide: false,
            input,
            call_active: 0,
            calls_closed: None,
            calls_scroll: ScrollHandle::new(),
            settings,
            settings_open: false,
            picker,
            side: None,
            chats_drawer: false,
            chats_closing: false,
            branch: None,
            branch_open: false,
            branch_turns: 0,
            branch_host: None,
            branch_marks: Vec::new(),
            drop_over: false,
            chats_turns: 0,
            column_turns: 0,
            chats_fit: false,
            chats_focus: cx.focus_handle(),
            run_open: None,
            resize: None,
            bar_pressed: false,
            strip_pressed: std::rc::Rc::default(),
            hosted: false,
            dock_back: false,
            window_title: SharedString::default(),
            asking: SharedString::default(),
            reacting: None,
            react_query,
            editing: None,
            held_message: None,
            editing_said: None,
            edit_input,
            open_tools: std::collections::HashSet::new(),
            talk: None,
            clock: None,
            pulse: cx.new(|_| Pulse),
            streaming: {
                let pane = cx.entity().downgrade();
                cx.new(|_| Streaming { pane })
            },
            stream_text,
            stream_seen: ((false, false), (None, None)),
            rows: {
                let mut rows = crate::part::Rows::default();
                rows.keep_through_full_redraws();
                rows.into()
            },
            chat_seen: ChatSeen::default(),
            seen_outside: None,
            notices_chat: None,
            row_times: Default::default(),
            held_rows: Default::default(),
            row_shown: Default::default(),
            row_bot: Default::default(),
            row_colors: Default::default(),
            row_setting: Default::default(),
            thread_watch: Vec::new(),
            thread_scroll: ScrollHandle::new(),
            chat_scroll,
            chat_bar,
            tab_scroll: ScrollHandle::new(),
            tab_area: Default::default(),
            tab_shown: std::cell::Cell::new(None),
            tab_reveal: Default::default(),
            group_edit: None,
            shell_scroll: UniformListScrollHandle::new(),
            shell_input,
            chats_search,
            history_at: None,
            history_draft: String::new(),
            shell_rows: ansi::Rows::default(),
            rows_key: (shown_session, u64::MAX),
            shell_cols: 80,
            shell_cell: px(8.),
            shell_left: px(0.),
            shell_sel: None,
            shell_dragging: false,
            copied: false,
            seen,
            seen_tail: (0, false),
            seen_streamed: 0,
            stream_follow: None,
            spot: Default::default(),
            md_cache: Default::default(),
            md_paths: Default::default(),
            tray_mark: 0,
            _subscriptions: subscriptions,
        }
    }

    fn set_thread(&mut self, session: Entity<Session>, cx: &mut Context<Self>) {
        if self.session == session {
            return;
        }
        self.thread_watch = vec![
            cx.observe(&session, |this, _, cx| this.sync(cx)),
            cx.subscribe(&session, |this, _, _: &ai::TextChanged, cx| {
                this.text_changed(cx)
            }),
        ];
        self.picker
            .update(cx, |picker, cx| picker.set_session(session.clone(), cx));
        self.settings
            .update(cx, |settings, cx| settings.follow(session.clone(), cx));
        self.session = session;
        self.open_tools.clear();
        self.talk = None;
        self.reacting = None;
        self.md_cache.borrow_mut().clear();
        self.seen = 0;
        self.rows.borrow_mut().redraw_every_row();
        self.sync(cx);
    }

    pub fn branch(&self) -> Option<Entity<AiPane>> {
        self.branch.clone().filter(|_| self.branch_open)
    }

    pub fn open_branch(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (of, bot) = {
            let s = self.session.read(cx);
            (ai::ThreadOf::new(s.chat_id(), at), s.draft_owner(cx))
        };
        let shown = self.branch().is_some_and(|b| {
            ai::shared(cx)
                .read(cx)
                .is_thread_of(&b.read(cx).session, &of, cx)
        });
        if shown {
            return;
        }
        let guest = ai::shared(cx).update(cx, |s, cx| s.thread_guest(of, bot, cx));
        let guest = match guest {
            Ok(guest) => guest,
            Err(error) => {
                self.session
                    .update(cx, |s, cx| s.set_error(Some(error.into()), cx));
                return;
            }
        };
        let (main, host) = (self.main.clone(), cx.weak_entity());
        let panel = cx.new(|cx| {
            let mut panel = AiPane::new(PaneMode::Pane, main, window, cx);
            panel.hosted = true;
            panel.branch_host = Some(host);
            panel.set_guest(guest, cx);
            panel
        });
        panel.update(cx, |panel, cx| panel.focus_input(window, cx));
        self.branch = Some(panel);
        self.branch_open = true;
        self.branch_turns += 1;
        cx.notify();
    }

    pub fn close_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.branch_open {
            return false;
        }
        self.branch_open = false;
        self.branch_turns += 1;
        let turn = self.branch_turns;
        self.focus_input(window, cx);
        cx.notify();
        if !self.motion(cx) {
            self.branch = None;
            return true;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(CHATS_MOTION_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.branch_turns == turn {
                    this.branch = None;
                    cx.notify();
                }
            });
        })
        .detach();
        true
    }

    fn sync_branch_marks(&mut self, cx: &mut Context<Self>) {
        let mut marks: Vec<(usize, ai::ThreadMark)> = ai::shared(cx)
            .read(cx)
            .thread_marks(self.session.read(cx).chat_id(), cx)
            .into_iter()
            .collect();
        marks.sort_by_key(|(at, _)| *at);
        if marks == self.branch_marks {
            return;
        }
        let from = marks
            .iter()
            .chain(&self.branch_marks)
            .map(|(at, _)| *at)
            .min()
            .unwrap_or(0);
        self.branch_marks = marks;
        self.rows.borrow_mut().redraw_from(from, cx);
    }

    fn drop_stale_branch(&mut self, cx: &mut Context<Self>) {
        let chat = self.session.read(cx).chat_id().to_owned();
        let stale = self.branch.as_ref().is_some_and(|b| {
            b.read(cx)
                .session
                .read(cx)
                .thread
                .as_ref()
                .is_none_or(|of| of.chat != chat)
        });
        if stale {
            self.branch = None;
            self.branch_open = false;
            cx.notify();
        }
    }

    fn set_guest(&mut self, next: Entity<Session>, cx: &mut Context<Self>) {
        let old = self.session.clone();
        self.leave_carried(&old, &next, cx);
        self.set_thread(next, cx);
        ai::shared(cx).update(cx, |s, cx| s.release_guest(&old, cx));
        self.chats_drawer = false;
        cx.notify();
    }

    fn leave_carried(
        &mut self,
        old: &Entity<Session>,
        next: &Entity<Session>,
        cx: &mut Context<Self>,
    ) {
        let owner = old.read(cx).draft_owner(cx);
        let Some(owner) = owner.filter(|owner| next.read(cx).left_behind(owner, cx)) else {
            return;
        };
        if old.read(cx).guest && old.read(cx).carried().is_some() {
            self.left_carried.insert(owner, old.clone());
        }
        let now = next.read(cx).draft_owner(cx);
        let own = now.and_then(|now| self.left_carried.remove(&now));
        let own = own.filter(|own| own != next);
        if let Some(carried) = own.and_then(|own| own.read(cx).carried()) {
            next.update(cx, |s, cx| s.carry(carried, cx));
        }
    }

    fn follow_draft_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.session.read(cx).draft_owner(cx);
        if now == self.draft_bot {
            return;
        }
        let Some(owner) = std::mem::replace(&mut self.draft_bot, now.clone()) else {
            return;
        };
        if !self.session.read(cx).left_behind(&owner, cx) {
            return;
        }
        let text = self.input.read(cx).value();
        let own = now.and_then(|now| self.left_texts.remove(&now));
        let own = own.unwrap_or_default();
        if text != own {
            self.input.update(cx, |s, cx| s.set_value(own, window, cx));
        }
        if !text.is_empty() {
            self.left_texts.insert(owner, text);
        }
    }

    pub fn show_bot(&mut self, bot: &str, cx: &mut Context<Self>) {
        let guest = ai::shared(cx).update(cx, |s, cx| s.bot_guest(bot, cx));
        self.set_guest(guest, cx);
    }

    pub fn show_chat(&mut self, chat: &str, cx: &mut Context<Self>) -> bool {
        match ai::shared(cx).update(cx, |s, cx| s.guest_chat(chat, cx)) {
            Ok(guest) => {
                self.set_guest(guest, cx);
                true
            }
            Err(error) => {
                self.session
                    .update(cx, |s, cx| s.set_error(Some(error.into()), cx));
                false
            }
        }
    }

    fn new_pane_chat(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.pane_bot(cx) else {
            return;
        };
        let guest = ai::shared(cx).update(cx, |s, cx| s.new_guest(&bot, cx));
        self.set_guest(guest, cx);
    }

    pub fn pane_bot(&self, cx: &App) -> Option<String> {
        if self.mode == PaneMode::ShellPane {
            return None;
        }
        self.session.read(cx).current_bot(cx).map(|b| b.id).ok()
    }

    pub fn shown_outside(&self, cx: &App) -> (Option<String>, Option<String>, bool) {
        let term = self.is_term();
        (self.pane_bot(cx), (!term).then(|| self.pane_chat(cx)), term)
    }

    pub fn is_term(&self) -> bool {
        matches!(self.mode, PaneMode::ShellPane | PaneMode::ShellWindow)
    }

    pub fn claim_shell(&mut self, cx: &mut Context<Self>) {
        let me = cx.entity_id();
        let shared = ai::shared(cx);
        let (place, of) = {
            let s = shared.read(cx);
            (s.shell_place, s.shell_of.clone())
        };
        if let ShellPlace::Window(handle) = place {
            crate::ipc::window_op(handle, crate::ipc::WinOp::Close, cx);
        }
        let me = crate::ipc::view_ref(me, cx);
        shared.update(cx, |s, cx| s.put_shell(ShellPlace::Pane(me), of, cx));
        term::shared(cx).update(cx, |terms, cx| {
            let (wanted, ai) = (terms.active_tab().is_some(), terms.active.is_none());
            terms.set_focus(wanted, ai, cx);
        });
    }

    pub fn pane_chat(&self, cx: &App) -> String {
        self.session.read(cx).chat_id().to_owned()
    }

    pub(crate) fn hand_over_guest(&mut self, cx: &mut Context<Self>) -> Option<Entity<Session>> {
        if !self.holds_own_chat(cx) {
            return None;
        }
        Some(std::mem::replace(&mut self.session, ai::shared(cx)))
    }

    fn holds_own_chat(&self, cx: &App) -> bool {
        self.session.read(cx).guest
    }

    fn pick_bot(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.session.read(cx).bot_gone(cx) {
            self.session.update(cx, |s, cx| s.choose_bot_again(id, cx));
            return;
        }
        if !self.holds_own_chat(cx) {
            self.session.update(cx, |s, cx| s.set_bot(id, cx));
        } else if self.pane_bot(cx).as_deref() != Some(id) {
            self.show_bot(id, cx);
        }
    }

    fn open_chat_here(&mut self, chat: &str, cx: &mut Context<Self>) {
        if self.holds_own_chat(cx) {
            self.show_chat(chat, cx);
        } else {
            self.session.update(cx, |s, cx| s.open_chat(chat, cx));
        }
    }

    fn open_parallel_here(&mut self, ix: usize, chat: &str, cx: &mut Context<Self>) {
        if self.holds_own_chat(cx) {
            self.show_chat(chat, cx);
        } else {
            self.session.update(cx, |s, cx| s.open_parallel(ix, cx));
        }
    }

    pub(crate) fn keep_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        self.save_bot_name(cx);
        self.commit_group_edit(cx);
        self.settings.update(cx, |s, cx| s.keep_typed(window, cx));
        if let Some(branch) = self.branch.clone() {
            branch.update(cx, |branch, cx| branch.keep_typed(window, cx));
        }
        if let Some(panes) = self.panes.clone() {
            panes.update(cx, |panes, cx| panes.keep_typed(window, cx));
        }
    }

    pub(crate) fn has_draft(&self, cx: &App) -> bool {
        let written = |text: SharedString| !text.trim().is_empty();
        written(self.input.read(cx).value())
            || written(self.shell_input.read(cx).value())
            || (self.editing.is_some() && written(self.edit_input.read(cx).value()))
            || !self.left_texts.is_empty()
            || self.session.read(cx).holds_picks()
            || self
                .left_carried
                .values()
                .any(|session| session.read(cx).holds_picks())
            || self
                .branch
                .as_ref()
                .is_some_and(|branch| branch.read(cx).has_draft(cx))
            || self
                .panes
                .as_ref()
                .is_some_and(|panes| panes.read(cx).has_draft(cx))
    }

    fn new_chat_here(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(window, cx);
        if self.holds_own_chat(cx) {
            self.new_pane_chat(cx);
        } else {
            self.session.update(cx, |s, cx| s.clear(cx));
        }
    }

    fn follow_thread(&mut self, cx: &mut Context<Self>) -> bool {
        let shared = ai::shared(cx);
        let wanted = shared.update(cx, |s, _| s.threads_show.take());
        let next = {
            let s = shared.read(cx);
            let find = |id: &str| {
                s.parallel
                    .iter()
                    .find(|p| p.session.read(cx).chat_id() == id)
                    .map(|p| p.session.clone())
            };
            let held = s.parallel.iter().any(|p| p.session == self.session);
            match wanted.as_deref().and_then(find) {
                Some(session) => Some(session),
                None if held => Some(self.session.clone()),
                None => s.parallel.last().map(|p| p.session.clone()),
            }
        };
        match next {
            Some(session) => {
                let id = session.read(cx).chat_id().to_owned();
                shared.update(cx, |s, cx| s.set_threads_open(Some(id), cx));
                self.set_thread(session, cx);
                true
            }
            None => false,
        }
    }

    fn open_thread(&mut self, chat: &str, cx: &mut Context<Self>) {
        if let Err(error) = crate::open_threads(chat, cx) {
            ai::shared(cx).update(cx, |s, cx| {
                s.set_error(
                    Some(say!("並列の会話のウィンドウを開けませんでした: {error}", error).into()),
                    cx,
                )
            });
        }
    }

    fn ticking(&self, cx: &App) -> bool {
        let session = self.session.read(cx);
        if session.busy {
            return true;
        }
        if ai::shared(cx).read(cx).running_parallel() == 0 {
            return false;
        }
        match self.mode {
            PaneMode::ShellWindow | PaneMode::ShellPane => false,
            PaneMode::Threads => true,
            PaneMode::Docked | PaneMode::ChatWindow | PaneMode::Pane => self
                .tray_host(cx)
                .read(cx)
                .parallel_shown_for(session.bot.as_deref(), cx)
                .iter()
                .any(|(_, p)| !p.done),
        }
    }

    fn tray_host(&self, cx: &App) -> Entity<Session> {
        let session = self.session.read(cx);
        if session.worker && !session.guest {
            self.session.clone()
        } else {
            ai::shared(cx)
        }
    }

    fn drag_resize(
        &mut self,
        what: Resize,
        from_right: f32,
        window_width: Pixels,
        cx: &mut Context<Self>,
    ) {
        self.session.update(cx, |s, cx| {
            let together = side_by_side(
                window_width,
                s.shell_place == ShellPlace::Docked,
                s.shell_width,
            );
            let room = f32::from(window_width - TASKS_MIN) / crate::UI_SCALE;
            match what {
                Resize::Chat => {
                    let shell = if together { s.shell_width } else { 0. };
                    let (chat, shell_width) = (from_right.min(room) - shell, s.shell_width);
                    s.set_widths(chat, shell_width, cx);
                }
                Resize::Shell => {
                    let total = s.chat_width + s.shell_width;
                    let shell = from_right.clamp(ai::SHELL_MIN_WIDTH, total - ai::CHAT_MIN_WIDTH);
                    s.set_widths(total - shell, shell, cx);
                }
            }
        });
    }

    fn finish_resize(&mut self, cx: &mut Context<Self>) {
        if self.resize.take().is_some() {
            self.session.update(cx, |s, cx| s.set_resizing(false, cx));
            cx.notify();
        }
    }

    fn redraw_row(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        self.rows.borrow().redraw_keys(|key| Some(key) == at, cx);
        crate::part::quiet_redraw(&self.pulse, cx);
    }

    fn redraw_rows_reading_the_db(&mut self, cx: &mut Context<Self>) {
        let mut reading: std::collections::HashSet<usize> = self
            .session
            .read(cx)
            .shown_items()
            .iter()
            .enumerate()
            .filter(|(_, item)| matches!(item, Item::Refs(_) | Item::Agents(_)))
            .map(|(ix, _)| ix)
            .collect();
        self.md_cache.borrow_mut().retain(|ix, (_, _, refs)| {
            if *refs {
                reading.insert(*ix);
            }
            !*refs
        });
        self.rows
            .borrow()
            .redraw_keys(|key| reading.contains(&key), cx);
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        self.follow_held_message(cx);
        self.drop_stale_branch(cx);
        self.sync_branch_marks(cx);
        let fed = self.feed_stream(cx);
        self.stream_seen = (fed, (None, None));
        self.catch_up(cx);
        let now = ChatSeen::of(self.session.read(cx), cx);
        let changed = self.chat_seen.changed_from(&now);
        self.chat_seen = now;
        let outside = self.shown_outside(cx);
        let outside_changed = self.seen_outside.as_ref() != Some(&outside);
        let displayed = outside.1.clone();
        self.seen_outside = Some(outside);
        if displayed != self.notices_chat {
            self.notices_chat = displayed.clone();
            if let Some(chat) = displayed {
                self.read_chat_notices(&chat, cx);
            }
        }
        if outside_changed {
            cx.notify();
            return;
        }
        match changed {
            Some(from) => self.rows.borrow_mut().redraw_from(from, cx),
            None => self.rows.borrow_mut().redraw(),
        }
        crate::part::quiet_redraw(&self.pulse, cx);
    }

    pub fn read_shown_notices(&mut self, cx: &mut Context<Self>) {
        if let Some(chat) = self.notices_chat.clone() {
            self.read_chat_notices(&chat, cx);
        }
    }

    fn read_chat_notices(&mut self, chat: &str, cx: &mut Context<Self>) {
        if let Err(error) = crate::db::mark_read(&self.db, cx, |s| s.mark_chat_notices_read(chat)) {
            self.session.update(cx, |s, cx| {
                s.set_error(
                    Some(say!("会話の通知を既読にできませんでした: {error}", error).into()),
                    cx,
                )
            });
        }
    }

    fn text_changed(&mut self, cx: &mut Context<Self>) {
        let fed = self.feed_stream(cx);
        let doing = self.session.read(cx).live_line();
        let seen = (fed, doing);
        if seen == self.stream_seen {
            if self.session.read(cx).shell_rev != self.rows_key.1 {
                self.follow_shell(cx);
                crate::part::quiet_redraw(&self.pulse, cx);
            }
            return;
        }
        self.stream_seen = seen;
        self.catch_up(cx);
        crate::part::quiet_redraw(&self.pulse, cx);
    }

    pub fn stream_blocks(&self, cx: &App) -> Vec<usize> {
        self.stream_text.read(cx).built_blocks()
    }

    fn feed_stream(&mut self, cx: &mut Context<Self>) -> (bool, bool) {
        let session = self.session.read(cx);
        let n = session.shown_items().len();
        let started = session.streaming.is_some();
        let text: Option<SharedString> = session
            .streaming
            .as_ref()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .map(|t| t.to_owned().into());
        let shown = text.is_some();
        let text = text.map_or(SharedString::default(), |t| self.md_text(n, &t, false, cx));
        self.stream_text
            .update(cx, |state, cx| state.set_text(&text, cx));
        (started, shown)
    }

    fn catch_up(&mut self, cx: &mut Context<Self>) {
        if let Some(panes) = self.panes.clone() {
            self.remember_panes(&panes, cx);
        }
        let session = self.session.read(cx);
        let items = session.shown_items().len();
        let tail = (
            session
                .items
                .len()
                .checked_sub(1)
                .and_then(|last| session.reactions.get(&last))
                .map_or(0, Vec::len),
            session.busy,
        );
        let grew = tail.0 > self.seen_tail.0 || (tail.1 && !self.seen_tail.1);
        self.seen_tail = tail;
        let streamed = session.streaming.as_ref().map_or(0, String::len);
        self.follow_chat(cx);
        let restoring = self.spot.restoring.is_some();
        let offset = self.chat_scroll.offset().y;
        let follow = match self.stream_follow {
            Some(before) => offset <= before + px(4.),
            None => offset + self.chat_scroll.max_offset().y <= px(4.),
        };
        let writing = streamed > self.seen_streamed && follow;
        self.seen_streamed = streamed;
        self.stream_follow = (streamed > 0 && follow).then_some(offset);
        if (items != self.seen && !restoring) || grew || writing {
            self.chat_scroll.scroll_to_bottom();
        }
        if streamed > 0 {
            self.rows.borrow().let_the_end_go();
        } else if (items != self.seen && !restoring) || grew {
            self.rows.borrow().keep_the_end_in_view();
        }
        if items < self.seen {
            self.open_tools.clear();
            self.talk = None;
            self.md_cache.borrow_mut().clear();
            self.row_shown.borrow_mut().clear();
        }
        if items > 0 {
            self.face_edit = false;
            self.naming = None;
        }
        self.seen = items;
        self.follow_shell(cx);
    }

    fn follow_chat(&mut self, cx: &mut Context<Self>) -> bool {
        let chat = self.session.read(cx).chat_id().to_owned();
        if chat == self.spot.chat {
            return false;
        }
        self.keep_spot(cx);
        let read = self
            .db
            .read(cx)
            .store
            .setting(&crate::chat_spot::key(&chat));
        let saved = match read {
            Ok(text) => text.map(|t| Spot::read(Some(&t))),
            Err(e) => {
                self.spot_error(
                    say!("チャットのスクロール位置を読めませんでした: {e}", e),
                    cx,
                );
                None
            }
        };
        self.spot = crate::chat_spot::Held {
            chat,
            saved,
            ..Default::default()
        };
        match saved.unwrap_or(Spot::Bottom) {
            Spot::Bottom => {
                self.chat_scroll.scroll_to_bottom();
                self.rows.borrow().keep_the_end_in_view();
            }
            Spot::Row { row, below, top } => {
                self.rows.borrow().let_the_end_go();
                self.chat_scroll
                    .set_offset(point(px(0.), gpui_kit::px(-top)));
                self.spot.restoring = Some(crate::chat_spot::Restore::new(row, below));
            }
        }
        true
    }

    fn spot_error(&self, error: String, cx: &mut App) {
        self.session
            .update(cx, |s, cx| s.set_error(Some(error.into()), cx));
    }

    pub fn chat_spot(&self, cx: &App) -> Option<Spot> {
        let size = self.chat_scroll.bounds().size;
        if size.width <= px(0.) || size.height <= px(0.) {
            return None;
        }
        let offset = self.chat_scroll.offset().y;
        if crate::chat_spot::at_bottom(offset, self.chat_scroll.max_offset().y) {
            return Some(Spot::Bottom);
        }
        let (row, below) = self.rows.borrow().anchor(offset, cx)?;
        Some(Spot::Row {
            row,
            below: below.into(),
            top: (-offset).into(),
        })
    }

    fn keep_spot(&mut self, cx: &mut App) {
        if self.spot.chat.is_empty() || self.spot.restoring.is_some() {
            return;
        }
        let Some(now) = self.chat_spot(cx) else {
            return;
        };
        if !self.spot.changed(now) {
            return;
        }
        let key = crate::chat_spot::key(&self.spot.chat);
        let result = self
            .db
            .update(cx, |db, _| db.store.set_setting(&key, Some(&now.json())));
        match result {
            Ok(()) => self.spot.saved = Some(now),
            Err(e) => self.spot_error(
                say!("チャットのスクロール位置を保存できませんでした: {e}", e),
                cx,
            ),
        }
    }

    fn place_spot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_chat(cx);
        let shown = !self.session.read(cx).shown_items().is_empty();
        if let Some(mut restore) = self.spot.restoring.filter(|_| shown) {
            let now = self.chat_scroll.offset().y;
            let found = self
                .rows
                .borrow()
                .offset_of(restore.row, gpui_kit::px(restore.below), cx);
            restore.clamped(now.into(), self.chat_scroll.max_offset().y.into());
            let (target, going) = restore.step(now.into(), found.map(f32::from));
            if let Some(y) = target {
                self.chat_scroll.set_offset(point(px(0.), gpui_kit::px(y)));
            }
            self.spot.restoring = going.then_some(restore);
            if going {
                window.request_animation_frame();
            }
        }
        let y = self.chat_scroll.offset().y;
        if self.spot.seen.replace(y).is_some_and(|seen| seen != y) {
            self.spot.moves += 1;
            self.wait_spot(cx);
        }
    }

    fn to_bottom_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let offset = self.chat_scroll.offset().y;
        if crate::chat_spot::at_bottom(offset, self.chat_scroll.max_offset().y) {
            return None;
        }
        let button = round_button("ai-to-bottom", "arrow-down", say!("一番下へ"), cx)
            .elevate(Elevation::Mid, cx)
            .on_click(cx.listener(|this, _, _, cx| this.chat_to_bottom(cx)));
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_3()
                .flex()
                .justify_center()
                .child(feel::gloss_round(button))
                .with_animation("ai-to-bottom-in", appear(), |el, delta| {
                    el.opacity(delta).mb(px(8. * (1. - delta)))
                })
                .into_any_element(),
        )
    }

    pub fn chat_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.chat_scroll.scroll_to_bottom();
        self.rows.borrow().keep_the_end_in_view();
        cx.notify();
    }

    fn wait_spot(&mut self, cx: &mut Context<Self>) {
        if self.spot.waiting.is_some() {
            return;
        }
        self.spot.waiting = Some(cx.spawn(async move |this, cx| loop {
            let Ok(before) = this.read_with(cx, |this, _| this.spot.moves) else {
                return;
            };
            cx.background_executor().timer(crate::chat_spot::REST).await;
            let rested = this.update(cx, |this, cx| {
                let rested = this.spot.moves == before;
                if rested {
                    this.spot.waiting = None;
                    this.keep_spot(cx);
                }
                rested
            });
            if rested.unwrap_or(true) {
                return;
            }
        }));
    }

    fn follow_shell(&mut self, cx: &App) {
        let follow = self.shell_at_bottom();
        if self.refresh_rows(cx) && follow {
            self.shell_to_bottom();
        }
    }

    fn shell_at_bottom(&self) -> bool {
        let state = self.shell_scroll.0.borrow();
        if state.deferred_scroll_to_item.is_some() {
            return true;
        }
        let handle = &state.base_handle;
        handle.offset().y + handle.max_offset().y <= px(4.)
    }

    fn shell_to_bottom(&self) {
        if !self.shell_rows.is_empty() {
            self.shell_scroll.scroll_to_bottom();
        }
    }

    fn refresh_rows(&mut self, cx: &App) -> bool {
        let session = self.session.read(cx);
        let key = (self.session.entity_id(), session.shell_rev);
        if key.0 != self.rows_key.0 {
            self.shell_rows.reset();
        }
        let synced = self.shell_rows.sync(
            session.shell_dropped,
            &session.shell,
            |line| line.text.as_ref(),
            self.shell_cols,
        );
        self.rows_key = key;
        if synced.dropped > 0 && !self.shell_at_bottom() {
            let handle = self.shell_scroll.0.borrow().base_handle.clone();
            let mut offset = handle.offset();
            let kept = offset.y + shell_row(cx) * synced.dropped as f32;
            if kept <= px(0.) {
                offset.y = kept;
                handle.set_offset(offset);
            }
        }
        synced.changed
    }

    fn shell_pos(&self, row: usize, x: Pixels, cx: &App) -> Option<ShellPos> {
        let session = self.session.read(cx);
        let (line, range) = self.shell_rows.get(row)?;
        let text = &session
            .shell
            .get(line.checked_sub(session.shell_dropped)?)?
            .text;
        let x = x - self.shell_left - TERM_PAD;
        Some(ShellPos {
            line,
            byte: byte_at(text, range, x, self.shell_cell),
        })
    }

    fn shell_press(&mut self, row: usize, x: Pixels, cx: &mut Context<Self>) {
        let pos = self.shell_pos(row, x, cx);
        self.shell_sel = pos.map(|pos| (pos, pos));
        self.shell_dragging = pos.is_some();
        cx.notify();
    }

    fn shell_drag(&mut self, row: usize, x: Pixels, cx: &mut Context<Self>) {
        if !self.shell_dragging {
            return;
        }
        if let (Some((from, _)), Some(to)) = (self.shell_sel, self.shell_pos(row, x, cx)) {
            if self.shell_sel != Some((from, to)) {
                self.shell_sel = Some((from, to));
                cx.notify();
            }
        }
    }

    pub fn shell_selection(&self, cx: &App) -> Option<String> {
        let sel = self.shell_sel.filter(|(a, b)| a != b)?;
        let session = self.session.read(cx);
        let lines: Vec<&str> = session.shell.iter().map(|l| l.text.as_ref()).collect();
        let text = selected_text(&lines, session.shell_dropped, sel);
        (!text.is_empty()).then_some(text)
    }

    fn leave_input_for_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shell_sel.take().is_some() {
            cx.notify();
        }
        if self.input.read(cx).focus_handle(cx).is_focused(window) {
            window.focus(&self.focus, cx);
        }
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        match self.shell_selection(cx) {
            Some(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                true
            }
            None => false,
        }
    }

    fn set_shell_width(&mut self, width: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let family = cx.theme().mono_font_family.clone();
        let size = term_font(cx);
        let text = window.text_system();
        let cell = text
            .ch_advance(text.resolve_font(&font(family)), size)
            .unwrap_or(size * 0.6);
        self.shell_cell = cell;
        let cols = (((width - TERM_PAD * 2.) / cell).floor() as usize)
            .saturating_sub(1)
            .max(20);
        if cols != self.shell_cols {
            let follow = self.shell_at_bottom();
            self.shell_cols = cols;
            self.refresh_rows(cx);
            if follow {
                self.shell_to_bottom();
            }
            cx.notify();
        }
    }

    fn run_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let line = self.shell_input.read(cx).value().to_string();
        if self
            .session
            .update(cx, |s, cx| s.run_user_command(&line, cx))
        {
            self.shell_input
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.history_at = None;
            self.history_draft.clear();
            self.refresh_rows(cx);
            self.shell_to_bottom();
        }
    }

    fn history_step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let history = self.session.read(cx).history.clone();
        let next = match (self.history_at, back) {
            (None, true) => history.len().checked_sub(1),
            (None, false) => return,
            (Some(at), true) => Some(at.saturating_sub(1)),
            (Some(at), false) => (at + 1 < history.len()).then_some(at + 1),
        };
        if self.history_at.is_none() {
            if next.is_none() {
                return;
            }
            self.history_draft = self.shell_input.read(cx).value().to_string();
        }
        self.history_at = next;
        let value = match next {
            Some(at) => history[at].to_string(),
            None => std::mem::take(&mut self.history_draft),
        };
        self.shell_input
            .update(cx, |s, cx| s.set_value(value, window, cx));
    }

    fn copy_shell(&mut self, cx: &mut Context<Self>) {
        let text = self
            .session
            .read(cx)
            .shell
            .iter()
            .map(|line| line.text.as_ref())
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1200))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn term_pane(&self) -> Entity<TermPane> {
        self.term.clone()
    }

    fn chats_column(&self, cx: &App) -> bool {
        self.chats_fit && self.session.read(cx).chats_shown
    }

    fn motion(&self, cx: &App) -> bool {
        self.main
            .as_ref()
            .and_then(|main| main.read_with(cx, |main, _| main.motion).ok())
            .unwrap_or(true)
    }

    pub fn toggle_chats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chats_fit {
            self.column_turns += 1;
            self.chats_drawer = false;
            self.chats_closing = false;
            self.session.update(cx, |s, cx| {
                let shown = !s.chats_shown;
                s.set_chats_shown(shown, cx)
            });
            cx.notify();
        } else if self.chats_drawer {
            self.close_chats(window, cx);
        } else {
            self.chats_turns += 1;
            self.chats_drawer = true;
            self.chats_closing = false;
            self.chats_focus.focus(window, cx);
            cx.notify();
        }
    }

    pub fn close_chats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.chats_drawer {
            return;
        }
        self.chats_drawer = false;
        self.chats_turns += 1;
        let turn = self.chats_turns;
        if self.chats_focus.contains_focused(window, cx) {
            self.focus_input(window, cx);
        }
        cx.notify();
        if !self.motion(cx) {
            return;
        }
        self.chats_closing = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(CHATS_MOTION_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.chats_turns == turn {
                    this.chats_closing = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn toggle_face_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.face_edit = !self.face_edit;
        if self.face_edit {
            self.settings
                .update(cx, |s, cx| s.focus_icon_search(window, cx));
        } else {
            self.focus_input(window, cx);
        }
        cx.notify();
    }

    pub fn start_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(bot) = self.session.read(cx).current_bot(cx) else {
            return;
        };
        self.naming = Some((bot.id, bot.name.clone()));
        self.bot_name.update(cx, |s, cx| {
            s.set_value(bot.name, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        cx.notify();
    }

    fn save_bot_name(&mut self, cx: &mut Context<Self>) {
        let Some((bot, opened)) = self.naming.take() else {
            return;
        };
        cx.notify();
        let name = self.bot_name.read(cx).value().trim().to_owned();
        if name.is_empty() || name == opened {
            return;
        }
        self.settings
            .update(cx, |s, cx| s.rename_bot(&bot, &name, cx));
    }

    fn cancel_bot_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.naming.is_none() && !self.face_edit {
            cx.propagate();
            return;
        }
        self.naming = None;
        self.face_edit = false;
        self.focus_input(window, cx);
        cx.notify();
    }

    fn render_empty_bot(
        &self,
        bot: &AiBot,
        looks: Option<AnyElement>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let face = div()
            .id("ai-empty-face")
            .rounded_full()
            .cursor_pointer()
            .hover(|s| s.opacity(0.8))
            .active(|s| s.opacity(0.6))
            .child(crate::bot_look::face(
                "ai-empty-bot",
                bot,
                px(56.),
                false,
                cx,
            ))
            .tooltip(|window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(say!("アイコン")).build(window, cx)
            })
            .on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.toggle_face_edit(window, cx)),
            )
            .test_support();
        let naming = self.naming.is_some();
        let shown: SharedString = if naming {
            self.bot_name.read(cx).value()
        } else {
            bot.name.clone().into()
        };
        let name = div()
            .id("ai-empty-name")
            .relative()
            .h(px(28.))
            .min_w(px(8.))
            .max_w_full()
            .flex()
            .items_center()
            .text_sm()
            .text_color(theme.foreground)
            .child(
                div()
                    .truncate()
                    .when(naming, |d| d.invisible().whitespace_nowrap())
                    .child(shown),
            )
            .when(naming, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .right(px(-NAME_SLACK))
                        .child(
                            Input::new(&self.bot_name)
                                .id("ai-empty-name-input")
                                .aria_label(say!("bot の名前"))
                                .appearance(false)
                                .text_sm()
                                .px_0()
                                .py_0()
                                .h_full(),
                        ),
                )
            })
            .when(!naming, |d| {
                d.cursor_pointer()
                    .hover(|s| s.text_color(theme.muted_foreground))
                    .tooltip(|window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(say!("名前")).build(window, cx)
                    })
                    .on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.start_naming(window, cx)
                        }),
                    )
            })
            .test_support();
        let error = if looks.is_some() {
            None
        } else {
            self.settings.read(cx).bots_error(cx)
        };
        col()
            .id("ai-empty-bot-edit")
            .track_focus(&self.bot_edit_focus)
            .items_center()
            .gap_1()
            .w_full()
            .child(face)
            .child(name)
            .children(error)
            .children(looks.map(|looks| {
                div()
                    .id("ai-empty-looks")
                    .w_full()
                    .max_w(px(LOOKS_WIDTH))
                    .pb_2()
                    .child(looks)
                    .test_support()
            }))
            .when(self.face_edit, |d| {
                d.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.face_edit = false;
                    cx.notify();
                }))
            })
            .on_action(
                cx.listener(|this, _: &crate::Dismiss, window, cx| {
                    this.cancel_bot_edit(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                    this.cancel_bot_edit(window, cx)
                }),
            )
            .into_any_element()
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn open_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        self.side = Some(side);
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn dismiss_here(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.settings_open {
            if self.settings.update(cx, |s, cx| s.close_open(window, cx)) {
                self.focus.focus(window, cx);
                return true;
            }
            self.close_settings(window, cx);
        } else if self.side.take().is_none() {
            if self.close_branch(window, cx) {
                return true;
            }
            if !self.chats_drawer {
                return false;
            }
            self.close_chats(window, cx);
            return true;
        }
        self.focus_input(window, cx);
        cx.notify();
        true
    }

    pub fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings.update(cx, |s, cx| {
                s.save_open(window, cx);
                s.stop_fitting(cx);
            });
        }
        self.settings_open = false;
        cx.notify();
    }

    pub fn start_typing(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_draft_bot(window, cx);
        let text = text.to_owned();
        self.input.update(cx, |s, cx| s.set_value(text, window, cx));
        self.focus_input(window, cx);
    }

    fn type_asked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shared = ai::shared(cx);
        let Some(text) = shared.read(cx).to_type.clone() else {
            return;
        };
        shared.update(cx, |s, cx| s.ask_to_type(None, cx));
        let bot = shared.read(cx).current_bot(cx).ok();
        let spot = self.panes.clone().zip(bot).and_then(|(panes, bot)| {
            let id = crate::bot_focus::pane_with(panes.read(cx), &bot.id, cx)?;
            Some((panes, id))
        });
        let talk = spot.and_then(|(panes, id)| {
            panes.update(cx, |p, cx| {
                p.focus_pane(id, cx);
                p.pane_talk(id, cx)
            })
        });
        match talk {
            Some(talk) => talk.update(cx, |p, cx| p.start_typing(&text, window, cx)),
            None => self.start_typing(&text, window, cx),
        }
    }

    pub fn focus_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |s, cx| s.focus(window, cx));
    }

    pub(crate) fn shown_focus(&self, cx: &App) -> Option<FocusHandle> {
        let Some(panes) = &self.panes else {
            return Some(self.focus.clone());
        };
        let panes = panes.read(cx);
        let at = panes.layout.focus();
        if panes.own_is_chat(at) {
            return Some(self.focus.clone());
        }
        panes
            .pane_talk(at, cx)
            .map(|pane| pane.read(cx).focus.clone())
    }

    pub fn drop_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_draft_bot(window, cx);
        self.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.drop_text(text, window, cx);
        });
    }

    pub fn attach_task(&mut self, id: &str, title: SharedString, cx: &mut Context<Self>) {
        self.session
            .update(cx, |s, cx| s.attach_task(id, title, cx));
    }

    pub fn attach_workspace(&mut self, id: &str, name: SharedString, cx: &mut Context<Self>) {
        self.session
            .update(cx, |s, cx| s.attach_workspace(id, name, cx));
    }

    pub fn attach_comment(&mut self, id: &str, name: SharedString, cx: &mut Context<Self>) {
        self.session
            .update(cx, |s, cx| s.attach_comment(id, name, cx));
    }

    pub fn drop_over(&self) -> bool {
        self.drop_over
    }

    pub fn session(&self) -> &Entity<Session> {
        &self.session
    }

    pub fn reveal_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.side = None;
        self.close_settings(window, cx);
        self.focus_input(window, cx);
    }

    pub fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(say!("添える").into()),
        });
        let session = self.session.clone();
        cx.spawn_in(window, async move |_, cx| {
            let paths = match chosen.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    session.update(cx, |s, cx| {
                        s.set_error(
                            Some(say!("ファイルを選べませんでした: {error}", error).into()),
                            cx,
                        )
                    });
                    return;
                }
            };
            session.update(cx, |s, cx| s.attach_paths(paths, cx));
        })
        .detach();
    }

    pub fn dictate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |s, cx| s.focus(window, cx));
        if let Err(error) = crate::dictation::start() {
            self.session
                .update(cx, |s, cx| s.set_error(Some(error.into()), cx));
        }
    }

    fn skill_calls(&self, cx: &App) -> Vec<(SharedString, SharedString)> {
        let input = self.input.read(cx);
        let text = input.value();
        let head = &text[..input.selected_range().start];
        if self.calls_closed.as_ref() == Some(&text) || mention::calling(head).is_none() {
            return Vec::new();
        }
        let places = self.session.read(cx).skill_places(cx);
        let ids: Vec<&str> = places.iter().map(String::as_str).collect();
        let store = &crate::db::shared(cx).read(cx).store;
        let skills = store.callable_skills(&ids).unwrap_or_default();
        let names: Vec<&str> = skills.iter().map(|one| one.shown_name()).collect();
        mention::callable(head, &names)
            .into_iter()
            .map(|ix| {
                let about = match skills[ix].shown_description() {
                    "" => skills[ix].about(),
                    written => written,
                };
                (mention::handle(names[ix]).into(), about.to_owned().into())
            })
            .collect()
    }

    fn call_skill(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        let (text, spot) = (input.value(), input.selected_range());
        let mut next = mention::call(&text[..spot.start], name);
        let end = next.len();
        next.push_str(&text[spot.end..]);
        self.input.update(cx, |s, cx| {
            s.set_value(next, window, cx);
            s.set_selected_range(end..end, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    fn call_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let calls = self.skill_calls(cx);
        if calls.is_empty() {
            return;
        }
        let n = calls.len();
        let active = self.call_active.min(n - 1);
        match key {
            "down" => self.call_active = (active + 1) % n,
            "up" => self.call_active = (active + n - 1) % n,
            "pick" => self.call_skill(&calls[active].0, window, cx),
            _ => self.calls_closed = Some(self.input.read(cx).value()),
        }
        self.calls_scroll.scroll_to_item(self.call_active);
        crate::caret::cancel(cx);
        cx.stop_propagation();
        cx.notify();
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_draft_bot(window, cx);
        self.absorb_task_links(window, cx);
        let text = self.input.read(cx).value().to_string();
        if self.send_text(&text, false, cx) {
            self.input.update(cx, |s, cx| s.set_value("", window, cx));
            self.talk = None;
            self.tutorial_sent(cx);
        }
    }

    pub fn submit_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_draft_bot(window, cx);
        self.absorb_task_links(window, cx);
        let text = self.input.read(cx).value().to_string();
        if self.send_text(&text, true, cx) {
            self.input.update(cx, |s, cx| s.set_value("", window, cx));
            self.talk = None;
            self.tutorial_sent(cx);
        }
    }

    fn hold_message(&mut self, ix: usize, cx: &App) {
        let of = ai::ThreadOf::new(self.session.read(cx).chat_id(), ix);
        self.held_message = Some(ai::shared(cx).read(cx).seated(&of, cx));
    }

    fn follow_held_message(&mut self, cx: &App) {
        let Some(held) = self.held_message.take() else {
            return;
        };
        if self.editing.is_none() && self.reacting.is_none() {
            return;
        }
        if held.chat != self.session.read(cx).chat_id() {
            return;
        }
        let now = ai::shared(cx).read(cx).seated(&held, cx);
        for open in [&mut self.editing, &mut self.reacting] {
            if *open == Some(held.at) {
                *open = Some(now.at);
            }
        }
        self.held_message = Some(now);
        let session = self.session.read(cx);
        let row = self.editing_said.and_then(|id| session.waiting_row(id, cx));
        if self.editing.is_some() && row.is_some() {
            self.editing = row;
        }
    }

    fn open_reactions(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.reacting = Some(ix);
        self.hold_message(ix, cx);
        self.react_query
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    fn react_with_first_found(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.reacting else {
            return;
        };
        let query = self.react_query.read(cx).value().to_string();
        if query.trim().is_empty() {
            return;
        }
        let Some(emoji) = crate::reactions::search(&query).into_iter().next() else {
            return;
        };
        self.session
            .update(cx, |s, cx| s.toggle_reaction(ix, emoji, cx));
        self.reacting = None;
        cx.notify();
    }

    fn start_edit(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        if session.asked.contains_key(&ix) {
            return;
        }
        let Some(Item::User(text)) = session.items.get(ix) else {
            return;
        };
        let text = text.to_string();
        self.editing = Some(ix);
        self.editing_said = self.session.read(cx).waiting_id(ix, cx);
        self.hold_message(ix, cx);
        self.reacting = None;
        self.edit_input.update(cx, |s, cx| {
            let end = text.len();
            s.set_value(text, window, cx);
            s.set_selected_range_with_direction(end..end, false, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    fn commit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.db.read(cx).unlocked {
            return;
        }
        let Some(ix) = self.editing.take() else {
            return;
        };
        let text = self.edit_input.read(cx).value().to_string();
        let said = self.editing_said.take();
        self.session
            .update(cx, |s, cx| s.edit_said(said, ix, &text, cx));
        self.end_edit(window, cx);
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            self.end_edit(window, cx);
        }
    }

    fn end_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit_input.read(cx).focus_handle(cx).is_focused(window) {
            self.input.update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }

    fn send_text(&mut self, text: &str, now: bool, cx: &mut Context<Self>) -> bool {
        let place = self
            .main
            .as_ref()
            .and_then(|main| main.read_with(cx, |main, _| main.ai_place()).ok())
            .or_else(|| Some(self.session.read(cx).place.clone()).filter(|p| !p.is_empty()))
            .unwrap_or_else(|| "ユーザーは、チャットだけのウィンドウを開いています。".to_owned());
        let place = match crate::browser::ai_place(cx) {
            Some(page) => format!("{place}\n{page}"),
            None => place,
        };
        let session = self.session.clone();
        ai::shared(cx).update(cx, |s, cx| s.refresh_guest(&session, cx));
        self.session.update(cx, |s, cx| {
            if now {
                s.send_now(text, place, cx)
            } else {
                s.send(text, place, cx)
            }
        })
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.stop(cx));
    }

    fn detach(&mut self, what: PaneMode, cx: &mut Context<Self>) {
        match crate::open_ai_window_anywhere(what, cx) {
            Ok(None) => {}
            Ok(Some(handle)) => match what {
                PaneMode::ChatWindow => self
                    .session
                    .update(cx, |s, cx| s.set_chat_window(Some(handle), cx)),
                PaneMode::ShellWindow => self.put_shell(ShellPlace::Window(handle), cx),
                PaneMode::Docked | PaneMode::Threads | PaneMode::Pane | PaneMode::ShellPane => {}
            },
            Err(e) => self.session.update(cx, |s, cx| {
                s.set_error(
                    Some(say!("ウィンドウを開けませんでした: {e}", e).into()),
                    cx,
                )
            }),
        }
    }

    fn toggle_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.read(cx).shell_place == ShellPlace::Docked {
            self.close_shell(cx);
            return;
        }
        self.show_own_shell(window, cx);
    }

    fn show_own_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        term::shared(cx).update(cx, |terms, cx| terms.show_ai(cx));
        self.show_terminal_here(window, cx);
    }

    fn show_tool_shell(
        &mut self,
        row: Option<ToolShell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match row {
            Some(ToolShell::Term(tab)) => {
                term::bot::pick(tab, cx);
                self.show_terminal_here(window, cx);
            }
            Some(ToolShell::Page(page)) => {
                crate::browser::pick(page, cx);
                self.show_terminal_here(window, cx);
            }
            None => self.show_own_shell(window, cx),
        }
    }

    pub fn show_terminal_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let of = self.session.read(cx).shell_key();
        let asking = (cx.entity_id(), self.panes.clone());
        if !crate::show_shell_home(of.clone(), Some((asking, window)), cx) {
            ai::shared(cx).update(cx, |s, cx| s.put_shell(ShellPlace::Docked, of, cx));
            window.activate_window();
        }
        cx.notify();
    }

    fn put_shell(&mut self, place: ShellPlace, cx: &mut Context<Self>) {
        let of = self.session.read(cx).shell_key();
        ai::shared(cx).update(cx, |s, cx| s.put_shell(place, of, cx));
    }

    fn close_shell(&mut self, cx: &mut Context<Self>) {
        ai::shared(cx).update(cx, |s, cx| s.put_shell(ShellPlace::Closed, None, cx));
    }

    fn follow_shell_owner(&mut self, cx: &mut Context<Self>) {
        if !self.is_term() {
            return;
        }
        let owner = ai::shell_owner(cx);
        if owner != self.session {
            self.set_thread(owner, cx);
            cx.notify();
        }
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        col()
            .id("ai-settings")
            .p_3()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .child(self.settings.clone())
            .overflow_y_scrollbar()
            .flex_1()
            .min_h_0()
            .with_animation("ai-settings-in", appear(), |el, delta| el.opacity(delta))
            .into_any_element()
    }

    fn toggle_run(&mut self, id: &str, cx: &mut Context<Self>) {
        self.run_open = if self.run_open.as_deref() == Some(id) {
            None
        } else {
            Some(id.to_owned())
        };
        cx.notify();
    }

    fn open_task(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let op = crate::MainOp::OpenTask(id.to_owned());
        crate::open_in_place(op, window, cx);
    }

    fn render_tray(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
        let bot = session.bot.clone();
        let host_entity = self.tray_host(cx);
        let host = host_entity.read(cx);
        let autos = host.shows_autos(bot.as_deref(), cx);
        let running: Vec<_> = if autos {
            host.autos_running()
                .into_iter()
                .map(|(kind, tasks)| (kind.titled(tasks), tasks.first().cloned()))
                .collect()
        } else {
            Vec::new()
        };
        let failed: Vec<Run> = if autos {
            host.runs
                .iter()
                .rev()
                .filter(|run| run.error.is_some() && !run.seen)
                .take(3)
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let routing = session.routing_off_chat();
        let queued: Vec<(usize, u64, SharedString)> = session
            .queued
            .iter()
            .enumerate()
            .filter(|(_, q)| !q.in_chat())
            .map(|(ix, q)| (ix, q.seq(), q.text.clone().into()))
            .collect();
        let can_parallel = session.can_parallel();
        let now = now_ms();
        let parallel: Vec<_> = host
            .parallel_shown_for(bot.as_deref(), cx)
            .into_iter()
            .map(|(ix, p)| {
                let worker = p.session.read(cx);
                (
                    ix,
                    p.title.clone(),
                    p.done,
                    p.error.clone(),
                    p.movable() && p.origin() == session.chat_id(),
                    worker.chat_id().to_owned(),
                    worker.doing().filter(|_| !p.done),
                    malakt_core::view::chat_elapsed_label(p.elapsed(now)).filter(|_| !p.done),
                )
            })
            .collect();
        let asking = if autos {
            host.autos_asking()
        } else {
            Vec::new()
        };
        if running.is_empty()
            && failed.is_empty()
            && routing.is_empty()
            && queued.is_empty()
            && parallel.is_empty()
        {
            return None;
        }
        let line = || {
            row()
                .gap_2()
                .items_center()
                .h_7()
                .px_2()
                .rounded(feel::md())
                .text_xs()
        };
        let mut tray = col().id("ai-tray").gap_1().pb_2();
        let main_bot = if running.is_empty() {
            None
        } else {
            host.main_bot(cx).ok()
        };
        for (ix, (title, task)) in running.into_iter().enumerate() {
            tray = tray.child(
                line()
                    .id(("ai-running", ix))
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground)
                    .cursor_pointer()
                    .lit(theme.accent, cx)
                    .child(Spinner::new().small())
                    .children(main_bot.as_ref().map(|bot| {
                        let name: SharedString = bot.name.clone().into();
                        div()
                            .id(("ai-running-bot", ix))
                            .flex_none()
                            .child(crate::bot_look::avatar(
                                ("ai-running-face", ix),
                                bot,
                                px(16.),
                                true,
                                cx,
                            ))
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(name.clone())
                                    .build(window, cx)
                            })
                            .test_support()
                    }))
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some((id, _)) = &task {
                            this.open_task(id, window, cx);
                        }
                    }))
                    .test_support(),
            );
        }
        for (ix, (conv, text)) in asking.into_iter().enumerate() {
            let answer = |id: &'static str, label: &'static str, decision: Decision| {
                let (host, conv) = (host_entity.clone(), conv.clone());
                let answered = cx.listener(move |_, _: &ClickEvent, _, cx| {
                    host.update(cx, |s, cx| s.answer_behind(&conv, decision, cx));
                });
                (button((id, ix)).label(label).small(), answered)
            };
            let (allow, allowed) = answer("ai-running-allow", say!("許可"), Decision::Allow);
            let (deny, denied) = answer("ai-running-deny", say!("拒否"), Decision::Deny);
            tray = tray.child(
                col()
                    .id(("ai-running-confirm", ix))
                    .gap_2()
                    .p_3()
                    .rounded(feel::md())
                    .border_1()
                    .border_color(theme.primary)
                    .bg(theme.background)
                    .child(div().text_sm().child(text))
                    .child(
                        row()
                            .gap_2()
                            .flex_wrap()
                            .child(feel::gloss(allow.primary().on_click(allowed)))
                            .child(feel::gloss(deny.on_click(denied))),
                    )
                    .test_support(),
            );
        }
        let one_line = |t: &SharedString| -> SharedString {
            t.lines().next().unwrap_or_default().to_owned().into()
        };
        for text in &routing {
            tray = tray.child(
                line()
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground)
                    .child(Spinner::new().small())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(say!("振り分け中: {text}", text = one_line(text))),
                    ),
            );
        }
        for (ix, id, text) in queued {
            tray = tray.child(
                line()
                    .id(("ai-queued", ix))
                    .bg(theme.muted)
                    .text_color(theme.muted_foreground)
                    .child(app_icon("chevron-right").size_3p5())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(say!("続き: {text}", text = one_line(&text))),
                    )
                    .when(can_parallel, |el| {
                        el.child(feel::gloss(
                            button(("ai-queued-parallel", ix))
                                .icon(app_icon("split"))
                                .ghost()
                                .xsmall()
                                .tooltip(say!("並列にする"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.session
                                        .update(cx, |s, cx| s.queued_to_parallel(id, cx));
                                })),
                        ))
                    })
                    .child(feel::gloss(
                        button(("ai-queued-remove", ix))
                            .icon(app_icon("x"))
                            .ghost()
                            .xsmall()
                            .tooltip(say!("キャンセル"; "queue"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session.update(cx, |s, cx| s.unqueue(id, cx));
                            })),
                    ))
                    .test_support(),
            );
        }
        for (ix, title, done, error, movable, chat, doing, elapsed) in parallel {
            let failed = error.is_some();
            let mut body = row()
                .id(("ai-parallel", ix))
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(if done {
                    div()
                        .flex_none()
                        .text_color(if failed { theme.danger } else { theme.success })
                        .child(
                            app_icon(if failed { "circle-x" } else { "circle-check" }).size_3p5(),
                        )
                        .into_any_element()
                } else {
                    Spinner::new().small().into_any_element()
                })
                .child({
                    let label = match doing {
                        Some(doing) => say!("並列: {title}　{doing}", title, doing),
                        None => say!("並列: {title}", title),
                    };
                    match error.as_ref().filter(|_| done) {
                        Some(error) => fail_label(label, error, &theme)
                            .id(("ai-parallel-reason", ix))
                            .test_support()
                            .into_any_element(),
                        None => div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(label)
                            .into_any_element(),
                    }
                })
                .children(elapsed.map(|elapsed| {
                    div()
                        .id(("ai-parallel-time", ix))
                        .flex_none()
                        .mono_font(cx)
                        .child(elapsed)
                        .test_support()
                }))
                .cursor_pointer();
            body = if done {
                let chat = chat.clone();
                body.on_click(
                    cx.listener(move |this, _, _, cx| this.open_parallel_here(ix, &chat, cx)),
                )
            } else {
                let chat = chat.clone();
                body.on_click(cx.listener(move |this, _, _, cx| this.open_thread(&chat, cx)))
            };
            if let Some(detail) = error {
                body = body.tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(window, cx)
                });
            }
            tray = tray.child(
                line()
                    .when(failed && done, |el| el.h_auto().py_1())
                    .bg(if failed {
                        theme.danger.opacity(0.12)
                    } else {
                        theme.muted
                    })
                    .text_color(theme.muted_foreground)
                    .child(body.test_support())
                    .child(feel::gloss(
                        button(("ai-parallel-open", ix))
                            .icon(app_icon("picture-in-picture-2"))
                            .ghost()
                            .xsmall()
                            .tooltip(say!("別ウィンドウで開く"))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.open_thread(&chat, cx)),
                            ),
                    ))
                    .when(movable, |el| {
                        el.child(feel::gloss(
                            button(("ai-parallel-continue", ix))
                                .icon(app_icon("merge"))
                                .ghost()
                                .xsmall()
                                .tooltip(say!("続きにする"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.tray_host(cx)
                                        .update(cx, |s, cx| s.parallel_to_queued(ix, cx));
                                })),
                        ))
                    })
                    .child(feel::gloss(
                        button(("ai-parallel-dismiss", ix))
                            .icon(app_icon("x"))
                            .ghost()
                            .xsmall()
                            .tooltip(if done {
                                say!("表示を消す")
                            } else {
                                say!("停止")
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tray_host(cx)
                                    .update(cx, |s, cx| s.dismiss_parallel(ix, cx));
                            })),
                    )),
            );
        }
        for (ix, run) in failed.into_iter().enumerate() {
            let reason = run.error.clone().unwrap_or_default();
            let task = run.tasks.first().map(|(id, _)| id.clone());
            let (toggle, retry, dismiss) = (run.id.clone(), run.id.clone(), run.id.clone());
            let opened = self.run_open.as_deref() == Some(run.id.as_str());
            tray = tray.child(
                col()
                    .rounded(feel::md())
                    .overflow_hidden()
                    .bg(theme.danger.opacity(0.12))
                    .child(
                        line()
                            .h_auto()
                            .py_1()
                            .child(
                                row()
                                    .id(("ai-failed", ix))
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .items_center()
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_color(theme.danger)
                                            .child(app_icon("circle-x").size_3p5()),
                                    )
                                    .child(
                                        fail_label(run.kind.titled(&run.tasks), &reason, &theme)
                                            .id(("ai-failed-reason", ix))
                                            .test_support(),
                                    )
                                    .child(
                                        div().flex_none().text_color(theme.muted_foreground).child(
                                            app_icon(if opened {
                                                "chevron-down"
                                            } else {
                                                "chevron-right"
                                            })
                                            .size_3p5(),
                                        ),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_run(&toggle, cx);
                                    }))
                                    .test_support(),
                            )
                            .child(feel::gloss(
                                button(("ai-failed-retry", ix))
                                    .icon(app_icon("refresh-cw"))
                                    .ghost()
                                    .xsmall()
                                    .tooltip(say!("もう一度実行"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.tray_host(cx)
                                            .update(cx, |s, cx| s.retry_run(&retry, cx));
                                    })),
                            ))
                            .when_some(task, |el, task| {
                                el.child(feel::gloss(
                                    button(("ai-failed-task", ix))
                                        .icon(app_icon("list-todo"))
                                        .ghost()
                                        .xsmall()
                                        .tooltip(say!("タスクを開く"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_task(&task, window, cx);
                                        })),
                                ))
                            })
                            .child(feel::gloss(
                                button(("ai-failed-dismiss", ix))
                                    .icon(app_icon("x"))
                                    .ghost()
                                    .xsmall()
                                    .tooltip(say!("表示を消す"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.tray_host(cx)
                                            .update(cx, |s, cx| s.dismiss_run(&dismiss, cx));
                                    })),
                            )),
                    )
                    .when(opened, |el| {
                        el.child(
                            run_details(&run, &theme, cx)
                                .id(("ai-failed-detail", ix))
                                .test_support(),
                        )
                    }),
            );
        }
        Some(tray.test_support().into_any_element())
    }

    fn render_chats(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
        let now = malakt_core::now_ms();
        let mut list = col().gap_1().p_2();
        let (bots, main) = {
            let store = &db::shared(cx).read(cx).store;
            (
                store.ai_bots().unwrap_or_default(),
                store.main_ai_bot().ok(),
            )
        };
        let bot_of = |id: Option<&str>| {
            id.and_then(|id| bots.iter().find(|b| b.id == id))
                .or(main.as_ref())
        };
        let shared = ai::shared(cx).read(cx);
        let chats: Vec<&ai::ChatInfo> = shared.chats.iter().collect();
        let query = self.chats_search.read(cx).value().trim().to_lowercase();
        let chats: Vec<&ai::ChatInfo> = chats
            .into_iter()
            .filter(|c| malakt_core::chats::matches(&query, &[&c.title, &c.preview]))
            .collect();
        if chats.is_empty() {
            list = list.child(
                div()
                    .id("ai-chats-empty")
                    .pt_10()
                    .text_center()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(if query.is_empty() {
                        say!("会話はまだありません")
                    } else {
                        say!("見つかりません")
                    })
                    .test_support(),
            );
        }
        for (ix, chat) in chats.into_iter().enumerate() {
            let (open, delete) = (chat.id.clone(), chat.id.clone());
            let active = session.chat_id() == chat.id;
            let running = shared.chat_working(&chat.id)
                || shared.pane_chat_busy(&chat.id, cx)
                || (active && session.talking());
            list = list.child(
                row()
                    .gap_2()
                    .items_center()
                    .px_2()
                    .h(px(48.))
                    .rounded(feel::md())
                    .when(active, |d| d.bg(theme.muted))
                    .lit(theme.muted, cx)
                    .child(
                        row()
                            .id(("ai-chat-row", ix))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .gap_2()
                            .items_center()
                            .cursor_pointer()
                            .child(match bot_of(chat.bot.as_deref()) {
                                Some(bot) if chat.task.is_none() => crate::bot_look::avatar(
                                    ("ai-chat-bot", ix),
                                    bot,
                                    px(28.),
                                    running,
                                    cx,
                                ),
                                _ => div()
                                    .flex_none()
                                    .text_color(theme.muted_foreground)
                                    .child(
                                        app_icon(if chat.task.is_some() {
                                            "list-todo"
                                        } else {
                                            "bot"
                                        })
                                        .size_4(),
                                    )
                                    .into_any_element(),
                            })
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        row()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_sm()
                                                    .child(chat.title.clone()),
                                            )
                                            .child(if running {
                                                div()
                                                    .id(("ai-chat-running", ix))
                                                    .flex_none()
                                                    .child(Spinner::new().small())
                                                    .test_support()
                                                    .into_any_element()
                                            } else {
                                                div()
                                                    .flex_none()
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(malakt_core::view::format_relative(
                                                        chat.updated,
                                                        now,
                                                    ))
                                                    .into_any_element()
                                            }),
                                    )
                                    .when(!chat.preview.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .id(("ai-chat-preview", ix))
                                                .truncate()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(chat.preview.clone())
                                                .test_support(),
                                        )
                                    }),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_chat_here(&open, cx);
                                this.close_chats(window, cx);
                                this.focus_input(window, cx);
                                cx.notify();
                            }))
                            .test_support(),
                    )
                    .child(feel::gloss(
                        button(("ai-chat-delete", ix))
                            .icon(app_icon("trash"))
                            .ghost()
                            .xsmall()
                            .tooltip(say!("会話を消す"))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                ai::shared(cx).update(cx, |s, cx| s.delete_chat(&delete, cx));
                            })),
                    )),
            );
        }
        let head = row()
            .flex_none()
            .px_2()
            .pt_2()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .rounded(feel::md())
                    .bg(theme.secondary)
                    .child(
                        Input::new(&self.chats_search)
                            .id("ai-chats-search")
                            .aria_label(say!("検索"))
                            .small()
                            .appearance(false)
                            .prefix(
                                app_icon("search")
                                    .size_3p5()
                                    .text_color(theme.muted_foreground),
                            ),
                    ),
            )
            .child(feel::gloss(
                icon_button("ai-side-add-bot", "plus", say!("bot を追加")).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.open_settings(window, cx);
                        if let Some(bot) = this.settings.update(cx, |s, cx| s.add_bot(window, cx)) {
                            this.pick_bot(&bot.id, cx);
                        }
                        cx.notify();
                    },
                )),
            ));
        let current = session.current_bot(cx).map(|b| b.id).ok();
        let main_id = main.as_ref().map(|b| b.id.as_str());
        let lit = ai::shared(cx).read(cx).lit_bots(&bots, main_id, cx);
        let mut grid = row()
            .flex_none()
            .flex_wrap()
            .items_start()
            .px_2()
            .pt_2()
            .gap_1();
        for (ix, bot) in bots.iter().enumerate() {
            let picked = current.as_deref() == Some(bot.id.as_str());
            let id = bot.id.clone();
            grid = grid.child(
                col()
                    .w(px(58.))
                    .py_1p5()
                    .gap_1()
                    .items_center()
                    .rounded(feel::md())
                    .when(picked, |d| d.bg(theme.muted))
                    .lit(theme.muted, cx)
                    .id(("ai-side-bot", ix))
                    .cursor_pointer()
                    .child(crate::bot_look::with_main(
                        "ai-side-bot-main",
                        crate::bot_look::face(
                            ("ai-side-bot-face", ix),
                            bot,
                            px(40.),
                            lit.contains(&bot.id),
                            cx,
                        ),
                        px(40.),
                        main_id == Some(bot.id.as_str()),
                        cx,
                    ))
                    .child(
                        div()
                            .w_full()
                            .px_0p5()
                            .text_center()
                            .truncate()
                            .text_xs()
                            .child(bot.name.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_bot(&id, cx);
                        this.close_chats(window, cx);
                        this.focus_input(window, cx);
                        cx.notify();
                    }))
                    .test_support(),
            );
        }
        col()
            .flex_1()
            .min_h_0()
            .child(head)
            .child(grid)
            .child(
                div()
                    .id("ai-chats-list")
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .test_support()
                    .overflow_y_scrollbar(),
            )
            .into_any_element()
    }

    fn render_runs(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let host = self.tray_host(cx);
        let session = host.read(cx);
        let now = malakt_core::now_ms();
        let mut list = col().gap_1().p_2();
        if session.runs.is_empty() {
            list = list.child(
                div()
                    .id("ai-runs-empty")
                    .pt_10()
                    .text_center()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(say!("実行はまだありません"))
                    .test_support(),
            );
        }
        for (ix, run) in session.runs.iter().rev().enumerate() {
            let failed = run.error.is_some();
            let opened = self.run_open.as_deref() == Some(run.id.as_str());
            let (toggle, retry) = (run.id.clone(), run.id.clone());
            let task = run.tasks.first().map(|(id, _)| id.clone());
            let mut entry = col()
                .rounded(feel::md())
                .hover(|s| s.bg(theme.muted))
                .child(
                    row()
                        .gap_2()
                        .items_center()
                        .px_2()
                        .h_10()
                        .when(failed, |el| el.h_auto().py_1())
                        .child(
                            row()
                                .id(("ai-run-row", ix))
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .gap_2()
                                .items_center()
                                .cursor_pointer()
                                .child(
                                    div()
                                        .flex_none()
                                        .text_color(if failed {
                                            theme.danger
                                        } else {
                                            theme.success
                                        })
                                        .child(
                                            app_icon(if failed {
                                                "circle-x"
                                            } else {
                                                "circle-check"
                                            })
                                            .size_4(),
                                        ),
                                )
                                .child(match &run.error {
                                    Some(reason) => {
                                        fail_label(run.kind.titled(&run.tasks), reason, &theme)
                                            .text_sm()
                                            .id(("ai-run-reason", ix))
                                            .test_support()
                                            .into_any_element()
                                    }
                                    None => div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .child(run.kind.titled(&run.tasks))
                                        .into_any_element(),
                                })
                                .child(
                                    div()
                                        .flex_none()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(malakt_core::view::format_relative(run.at, now)),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_run(&toggle, cx);
                                }))
                                .test_support(),
                        )
                        .when(failed, |d| {
                            d.child(feel::gloss(
                                button(("ai-run-retry", ix))
                                    .icon(app_icon("refresh-cw"))
                                    .ghost()
                                    .xsmall()
                                    .tooltip(say!("もう一度実行"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.tray_host(cx)
                                            .update(cx, |s, cx| s.retry_run(&retry, cx));
                                    })),
                            ))
                        })
                        .when_some(task, |d, task| {
                            d.child(feel::gloss(
                                button(("ai-run-task", ix))
                                    .icon(app_icon("list-todo"))
                                    .ghost()
                                    .xsmall()
                                    .tooltip(say!("タスクを開く"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_task(&task, window, cx);
                                    })),
                            ))
                        }),
                );
            if opened {
                entry = entry.child(
                    run_details(run, &theme, cx)
                        .id(("ai-run-detail", ix))
                        .test_support(),
                );
            }
            list = list.child(entry);
        }
        div()
            .id("ai-runs-list")
            .flex_1()
            .min_h_0()
            .child(list)
            .test_support()
            .overflow_y_scrollbar()
            .into_any_element()
    }

    fn absorb_task_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let found = carried::find(&self.db.read(cx).store, &text);
        if found.is_empty() {
            return;
        }
        let rest = carried::without(&text, &found);
        self.session.update(cx, |s, cx| {
            for one in found {
                let name = one.name.into();
                match one.kind {
                    carried::Kind::Task => s.attach_task(&one.id, name, cx),
                    carried::Kind::Workspace => s.attach_workspace(&one.id, name, cx),
                    carried::Kind::Comment => s.attach_comment(&one.id, name, cx),
                }
            }
        });
        self.input.update(cx, |s, cx| s.set_value(rest, window, cx));
        cx.notify();
    }

    fn md_text(&self, ix: usize, text: &SharedString, mine: bool, cx: &App) -> SharedString {
        let mut cache = self.md_cache.borrow_mut();
        let paths = crate::path_chip::kinds(cx);
        if self.md_paths.replace(Some(paths)) != Some(paths) {
            cache.clear();
        }
        if let Some((source, out, _)) = cache.get(&ix) {
            if source == text {
                return out.clone();
            }
        }
        let (out, refs) = if mine {
            (malakt_core::markdown::with_line_breaks(text).text, false)
        } else {
            let linked =
                malakt_core::markdown::with_links(&malakt_core::tasklink::as_links(text)).text;
            let refs = !malakt_core::issueref::find(&linked).is_empty();
            let out = if refs || linked.contains("malakt-mahoz://") {
                let tasks = crate::ref_chip::tasks_index(&self.db.read(cx).store);
                let talk = self.talk_refs(cx);
                malakt_core::markdown::with_chips(&linked, &mut |found| {
                    crate::ref_chip::resolve(found, &tasks, &talk)
                })
            } else {
                linked
            };
            let runs = self.session.read(cx).agent_runs();
            let ids: Vec<&str> = runs.iter().map(|run| run.id.as_str()).collect();
            let out = malakt_core::markdown::with_agent_ids(&out, &ids);
            (malakt_core::markdown::with_paths(&out, paths), refs)
        };
        let out: SharedString = out.into();
        let reads_db = refs || out.contains("malakt-mahoz://");
        cache.insert(ix, (text.clone(), out.clone(), reads_db));
        out
    }

    fn talk_refs(&self, cx: &App) -> crate::ref_chip::Index {
        let mut index = crate::ref_chip::Index::default();
        for item in &self.session.read(cx).items {
            match item {
                Item::User(text) | Item::Assistant(text) => {
                    crate::ref_chip::add_talk(text, &mut index)
                }
                Item::Tool { summary, .. } => crate::ref_chip::add_talk(summary, &mut index),
                Item::AgentTalk { prompt, reply, .. } => {
                    crate::ref_chip::add_talk(prompt, &mut index);
                    crate::ref_chip::add_talk(reply, &mut index);
                }
                _ => {}
            }
        }
        index
    }

    fn reactable(
        &self,
        ix: usize,
        element: AnyElement,
        bot_name: &SharedString,
        pane: WeakEntity<AiPane>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
        let mine = matches!(session.items.get(ix), Some(Item::User(_)));
        let reactions = session.reactions.get(&ix).cloned().unwrap_or_default();
        let group: SharedString = format!("ai-react-group-{ix}").into();
        let mut chips: Vec<(SharedString, bool, bool)> = Vec::new();
        for r in &reactions {
            match chips.iter_mut().find(|(emoji, ..)| *emoji == r.emoji) {
                Some(chip) => {
                    if r.by_bot {
                        chip.2 = true;
                    } else {
                        chip.1 = true;
                    }
                }
                None => chips.push((r.emoji.clone().into(), !r.by_bot, r.by_bot)),
            }
        }
        let row_of_chips = (!chips.is_empty()).then(|| {
            row()
                .id(("ai-reactions", ix))
                .flex_wrap()
                .gap_1()
                .pt_1()
                .when(mine, |r| r.justify_end())
                .children(
                    chips
                        .into_iter()
                        .enumerate()
                        .map(|(n, (emoji, by_me, by_bot))| {
                            let who: SharedString = match (by_me, by_bot) {
                                (true, true) => say!("あなたと {bot_name}", bot_name).into(),
                                (true, false) => say!("あなた").into(),
                                _ => bot_name.clone(),
                            };
                            let toggle = emoji.clone();
                            let session = self.session.downgrade();
                            row()
                                .id(("ai-reaction", ix * 100 + n))
                                .h(px(26.))
                                .px_2()
                                .gap_1()
                                .items_center()
                                .rounded_full()
                                .border_1()
                                .border_color(if by_me { theme.primary } else { theme.border })
                                .bg(if by_me {
                                    theme.primary.opacity(0.14)
                                } else {
                                    theme.secondary
                                })
                                .hover(|s| s.bg(cx.theme().secondary_hover))
                                .cursor_pointer()
                                .text_sm()
                                .child(crate::reactions::emoji_font(div()).child(emoji.clone()))
                                .when(by_me && by_bot, |r| {
                                    r.child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child("2"),
                                    )
                                })
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(who.clone())
                                        .build(window, cx)
                                })
                                .on_click(move |_, _, cx| {
                                    let _ = session
                                        .update(cx, |s, cx| s.toggle_reaction(ix, &toggle, cx));
                                })
                                .test_support()
                        }),
                )
                .test_support()
        });
        let editing = self.editing == Some(ix);
        let edited = (mine && session.edited.contains(&ix)).then(|| {
            row().justify_end().child(
                div()
                    .id(("ai-edited", ix))
                    .pt_0p5()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(say!("（編集済み）"))
                    .test_support(),
            )
        });
        let edit = (mine && !editing && !session.asked.contains_key(&ix)).then(|| {
            button(("ai-edit", ix))
                .icon(app_icon("pencil"))
                .ghost()
                .xsmall()
                .rounded_full()
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .tooltip(say!("編集"))
                .on_click({
                    let pane = pane.clone();
                    move |_, window, cx| {
                        let _ = pane.update(cx, |this, cx| this.start_edit(ix, window, cx));
                    }
                })
        });
        let branches = session.thread.is_none()
            && matches!(
                session.items.get(ix),
                Some(Item::User(_) | Item::Assistant(_))
            );
        let branch = branches.then(|| {
            button(("ai-thread-open", ix))
                .icon(app_icon("messages-square"))
                .ghost()
                .xsmall()
                .rounded_full()
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .tooltip(say!("スレッド"))
                .on_click({
                    let pane = pane.clone();
                    move |_, window, cx| {
                        let _ = pane.update(cx, |this, cx| this.open_branch(ix, window, cx));
                    }
                })
        });
        let mark = branches
            .then(|| {
                self.branch_marks
                    .iter()
                    .find(|(at, _)| *at == ix)
                    .map(|(_, mark)| *mark)
            })
            .flatten();
        let waiting_line = matches!(
            session.waiting_at(ix, cx),
            Some(ai::Waiting::Parallel { .. })
        );
        let branch_chip = mark.filter(|_| !waiting_line).map(|mark| {
            let face = session
                .current_bot(cx)
                .ok()
                .map(|bot| crate::bot_look::face(("ai-thread-face", ix), &bot, px(18.), false, cx));
            let pane = pane.clone();
            let elbow = div()
                .id(("ai-thread-elbow", ix))
                .flex_none()
                .w(px(14.))
                .h(px(17.))
                .border_b_2()
                .border_color(theme.muted_foreground.opacity(0.45))
                .map(|d| {
                    if mine {
                        d.mr(px(14.)).border_r_2().rounded_br(px(8.))
                    } else {
                        d.ml(px(14.)).border_l_2().rounded_bl(px(8.))
                    }
                })
                .test_support();
            let state = if mark.busy {
                row()
                    .id(("ai-thread-busy", ix))
                    .gap_1()
                    .items_center()
                    .child(Spinner::new().xsmall())
                    .child(say!("考え中"))
                    .test_support()
            } else if mark.failed {
                row()
                    .id(("ai-thread-failed", ix))
                    .gap_1()
                    .items_center()
                    .text_color(theme.danger)
                    .child(app_icon("circle-alert").size_3p5())
                    .child(say!("エラー"))
                    .test_support()
            } else {
                row()
                    .id(("ai-thread-last", ix))
                    .gap_1()
                    .items_center()
                    .child(say!("最終返信"))
                    .child(
                        div()
                            .mono_font(cx)
                            .child(malakt_core::view::format_chat_time(mark.updated, now_ms())),
                    )
                    .test_support()
            };
            let chip = row()
                .id(("ai-thread-chip", ix))
                .mt_1()
                .h(px(28.))
                .pl_1()
                .pr_2()
                .gap_2()
                .items_center()
                .rounded(feel::md())
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .hover(|s| {
                    s.bg(cx.theme().secondary_hover)
                        .border_color(cx.theme().border)
                })
                .cursor_pointer()
                .text_xs()
                .text_color(theme.muted_foreground)
                .children(face)
                .child(
                    div()
                        .id(("ai-thread-count", ix))
                        .text_sm()
                        .text_color(theme.primary)
                        .child(malakt_core::view::thread_replies_label(mark.replies))
                        .test_support(),
                )
                .child(state)
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(say!("スレッドを開く"))
                        .build(window, cx)
                })
                .on_click(move |_, window, cx| {
                    let _ = pane.update(cx, |this, cx| this.open_branch(ix, window, cx));
                })
                .test_support();
            row()
                .items_start()
                .when(mine, |r| r.flex_row_reverse())
                .child(elbow)
                .child(chip)
        });
        let aged = pane.clone();
        let time = session.said_at(ix).map(|at| {
            let shown: SharedString = crate::theme::chat_time(cx).show(at, now_ms()).into();
            div()
                .id(("ai-said", ix))
                .aria_label(shown.clone())
                .flex()
                .items_center()
                .px_1p5()
                .rounded_full()
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .text_xs()
                .text_color(theme.muted_foreground)
                .mono_font(cx)
                .child(shown)
                .test_support()
        });
        let open = self.reacting == Some(ix);
        let session = self.session.downgrade();
        let query_input = self.react_query.clone();
        let picker = gpui_kit::component::popover::Popover::new(("ai-react-picker", ix))
            .anchor(Anchor::BottomRight)
            .open(open)
            .track_focus(&self.react_query.read(cx).focus_handle(cx))
            .on_open_change({
                let pane = pane.clone();
                move |open, window, cx| {
                    let open = *open;
                    let _ = pane.update(cx, |this, cx| {
                        if open {
                            this.open_reactions(ix, window, cx);
                        } else {
                            this.reacting = None;
                            cx.notify();
                        }
                    });
                }
            })
            .trigger(
                button(("ai-react-add", ix))
                    .icon(app_icon("face-slightly-smiling-plus"))
                    .ghost()
                    .xsmall()
                    .rounded_full()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .tooltip(say!("リアクションを付ける"))
                    .on_click({
                        let pane = pane.clone();
                        move |_, window, cx| {
                            let _ = pane.update(cx, |this, cx| this.open_reactions(ix, window, cx));
                        }
                    }),
            )
            .content(move |_, _, cx| {
                let theme = cx.theme().clone();
                let query = query_input.read(cx).value().to_string();
                let cell = |emoji: &'static str, lit: bool| {
                    let (pane, session) = (pane.clone(), session.clone());
                    crate::reactions::emoji_font(div())
                        .id(SharedString::from(format!("ai-react-pick-{emoji}")))
                        .size(px(31.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(feel::md())
                        .text_lg()
                        .cursor_pointer()
                        .when(lit, |d| d.bg(theme.secondary_hover))
                        .hover(|s| s.bg(theme.secondary_hover))
                        .child(emoji)
                        .on_click(move |_, _, cx| {
                            let _ = session.update(cx, |s, cx| s.toggle_reaction(ix, emoji, cx));
                            let _ = pane.update(cx, |this, cx| {
                                this.reacting = None;
                                cx.notify();
                            });
                        })
                        .test_support()
                };
                let body = if query.trim().is_empty() {
                    col()
                        .gap_2()
                        .children(crate::reactions::GROUPS.iter().map(|(name, list)| {
                            col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(malakt_words::tell(name)),
                                )
                                .child(
                                    row()
                                        .flex_wrap()
                                        .children(list.iter().map(|emoji| cell(emoji, false))),
                                )
                        }))
                        .into_any_element()
                } else {
                    let found = crate::reactions::search(&query);
                    if found.is_empty() {
                        div()
                            .py_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(say!("見つかりません"))
                            .into_any_element()
                    } else {
                        row()
                            .flex_wrap()
                            .children(
                                found
                                    .into_iter()
                                    .enumerate()
                                    .map(|(at, emoji)| cell(emoji, at == 0)),
                            )
                            .into_any_element()
                    }
                };
                col()
                    .id(("ai-react-menu", ix))
                    .w(px(318.))
                    .gap_2()
                    .child(
                        div().rounded(feel::md()).bg(theme.secondary).child(
                            Input::new(&query_input)
                                .id("ai-react-search")
                                .aria_label(say!("絵文字を検索"))
                                .small()
                                .appearance(false)
                                .prefix(
                                    app_icon("search")
                                        .size_3p5()
                                        .text_color(theme.muted_foreground),
                                ),
                        ),
                    )
                    .child(
                        div()
                            .id(("ai-react-list", ix))
                            .h(px(260.))
                            .overflow_y_scrollbar()
                            .child(body),
                    )
            });
        div()
            .id(("ai-message", ix))
            .on_hover(move |over, _, cx| {
                if *over && crate::theme::chat_time(cx) == malakt_core::view::ChatTime::Relative {
                    let _ = aged.update(cx, |this, cx| {
                        this.rows.borrow().redraw_keys(|key| key == ix, cx)
                    });
                }
            })
            .relative()
            .group(group.clone())
            .child(element)
            .children(edited)
            .children(row_of_chips)
            .children(branch_chip)
            .when(!editing, |d| {
                d.child(
                    row()
                        .absolute()
                        .top(px(-10.))
                        .right(px(6.))
                        .gap_1()
                        .when(!open, |d| {
                            d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
                        })
                        .children(time)
                        .children(edit)
                        .children(branch)
                        .child(picker),
                )
            })
            .into_any_element()
    }

    fn render_choices(
        &self,
        ix: usize,
        options: &[SharedString],
        pane: &WeakEntity<AiPane>,
        cx: &App,
    ) -> AnyElement {
        let session = self.session.read(cx);
        if !ai::choices_follow_reply(session.shown_items(), ix) {
            return div().into_any_element();
        }
        let open = session.open_choices() == Some(ix);
        let picked = session.shown_items()[ix..].iter().find_map(|i| match i {
            Item::User(text) => Some(text.clone()),
            _ => None,
        });
        let mut list = row().id(("ai-choices", ix)).flex_wrap().gap_2();
        for (n, option) in options.iter().enumerate() {
            let chosen = picked.as_ref() == Some(option);
            let (text, pane) = (option.to_string(), pane.clone());
            list = list.child(feel::gloss(
                button(("ai-choice", ix * ai::MAX_CHOICES + n))
                    .outline()
                    .rounded(ButtonRounded::Large)
                    .label(option.clone())
                    .when(chosen, |b| b.icon(app_icon("check")).selected(true))
                    .disabled(!open)
                    .on_click(move |_, _, cx| {
                        let _ = pane.update(cx, |this, cx| this.send_text(&text, false, cx));
                    }),
            ));
        }
        list.test_support().into_any_element()
    }

    fn reply_bubble(&self, id: (&'static str, usize), cx: &App) -> Stateful<Div> {
        let colors = self.bubble_colors(Speaker::Bot, cx);
        div()
            .id(id)
            .relative()
            .overflow_hidden()
            .min_w_0()
            .px_4()
            .py_3()
            .rounded(BUBBLE)
            .bubble(colors)
            .text_sm()
            .children(crate::bubbles::outline(colors, BUBBLE))
    }

    fn render_talk(
        &self,
        ix: usize,
        run: &ai::AgentRun,
        reply: &SharedString,
        pane: &WeakEntity<AiPane>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let name =
            malakt_ai::agent::Cli::from_key(&run.cli).map_or(run.cli.as_str(), |c| c.label());
        let items = self.session.read(cx).shown_items();
        let same = |item: &Item| matches!(item, Item::AgentTalk { run: other, .. } if other.cli == run.cli && other.id == run.id);
        let last = !items.get(ix + 1..).unwrap_or_default().iter().any(same);
        let here = pane.clone();
        let chips = crate::task_chip::extensions_in(pane);
        let (pane, key) = (pane.clone(), (run.cli.clone(), run.id.clone()));
        col()
            .gap_2()
            .child(
                row().justify_center().child(
                    row()
                        .id(("ai-talk", ix))
                        .gap_1p5()
                        .px_2()
                        .py_0p5()
                        .items_center()
                        .rounded(feel::md())
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.secondary))
                        .child(app_icon("terminal").size_3p5())
                        .child(say!("{name} の返事", name))
                        .child(app_icon("chevron-right").size_3p5())
                        .on_click(move |_, _, cx| {
                            let _ = pane.update(cx, |this, cx| {
                                this.talk = Some(key.clone());
                                cx.notify();
                            });
                        })
                        .test_support(),
                ),
            )
            .child(
                self.reply_bubble(("ai-talk-reply", ix), cx)
                    .child(
                        crate::md_copy::markdown(
                            ("ai-talk-text", ix),
                            self.md_text(ix, reply, false, cx),
                        )
                        .style(crate::render::md_style())
                        .follow_text_color(true)
                        .markdown_extensions(chips)
                        .on_link_click(crate::browser::on_link),
                    )
                    .test_support()
                    .right_menu({
                        let text = reply.clone();
                        move |menu, window, cx| {
                            copy_menu(menu, say!("返事をコピー"), &text, window, cx)
                        }
                    }),
            )
            .children(
                last.then(|| {
                    crate::agent_chip::chip(
                        ("ai-agent-row", ix),
                        ("ai-agent", ix),
                        run,
                        false,
                        Some(here.clone()),
                        cx,
                    )
                })
                .flatten(),
            )
            .into_any_element()
    }

    fn render_thread(
        &self,
        ix: usize,
        result: &ai::ThreadResult,
        pane: &WeakEntity<AiPane>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let (pane, chat) = (pane.clone(), result.chat.clone());
        let failed = result.error.is_some();
        let body = match &result.error {
            Some(error) => div()
                .text_color(theme.danger)
                .child(error.clone())
                .into_any_element(),
            None => crate::md_copy::markdown(
                ("ai-thread-text", ix),
                self.md_text(ix, &result.reply, false, cx),
            )
            .style(crate::render::md_style())
            .follow_text_color(true)
            .markdown_extensions(crate::task_chip::extensions_in(&pane))
            .on_link_click(crate::browser::on_link)
            .into_any_element(),
        };
        let copied = result.error.clone().unwrap_or_else(|| result.reply.clone());
        col()
            .gap_2()
            .child(
                row().justify_center().child(
                    row()
                        .id(("ai-thread", ix))
                        .max_w_full()
                        .gap_1p5()
                        .px_2()
                        .py_0p5()
                        .items_center()
                        .rounded(feel::md())
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.secondary))
                        .child(thread_state(true, failed, theme))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(say!("並列: {title}", title = result.title)),
                        )
                        .children(
                            malakt_core::view::chat_elapsed_label(result.ms)
                                .map(|elapsed| div().flex_none().mono_font(cx).child(elapsed)),
                        )
                        .child(app_icon("picture-in-picture-2").size_3p5().flex_none())
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(say!("別ウィンドウで開く"))
                                .build(window, cx)
                        })
                        .on_click(move |_, _, cx| {
                            let _ = pane.update(cx, |this, cx| this.open_thread(&chat, cx));
                        })
                        .test_support(),
                ),
            )
            .child(
                self.reply_bubble(("ai-thread-reply", ix), cx)
                    .child(body)
                    .test_support()
                    .right_menu(move |menu, window, cx| {
                        copy_menu(menu, say!("結果をコピー"), &copied, window, cx)
                    }),
            )
            .into_any_element()
    }

    fn render_threads(&self, side: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let now = now_ms();
        let shared = ai::shared(cx).read(cx);
        let mut list = col().gap_0p5().p_1p5();
        for (ix, p) in shared.parallel.iter().enumerate() {
            let selected = p.session == self.session;
            let session = p.session.clone();
            let doing = p.session.read(cx).doing().filter(|_| !p.done);
            list = list.child(
                col()
                    .id(("ai-thread-row", ix))
                    .px_2()
                    .py_1p5()
                    .gap_0p5()
                    .rounded(feel::md())
                    .cursor_pointer()
                    .when(selected, |d| d.bg(theme.secondary))
                    .lit(theme.accent, cx)
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .text_sm()
                            .child(thread_state(p.done, p.error.is_some(), &theme))
                            .child(div().flex_1().min_w_0().truncate().child(p.title.clone()))
                            .children(malakt_core::view::chat_elapsed_label(p.elapsed(now)).map(
                                |elapsed| {
                                    div()
                                        .flex_none()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .mono_font(cx)
                                        .child(elapsed)
                                },
                            )),
                    )
                    .when_some(doing, |d, doing| {
                        d.child(
                            div()
                                .pl_6()
                                .truncate()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(doing),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let id = session.read(cx).chat_id().to_owned();
                        ai::shared(cx).update(cx, |s, cx| s.set_threads_open(Some(id), cx));
                        this.set_thread(session.clone(), cx);
                    }))
                    .test_support(),
            );
        }
        div()
            .relative()
            .flex_none()
            .when(side, |d| {
                d.w(px(240.))
                    .h_full()
                    .border_r_1()
                    .border_color(theme.border)
            })
            .when(!side, |d| {
                d.w_full()
                    .max_h(px(132.))
                    .border_b_1()
                    .border_color(theme.border)
            })
            .child(
                div()
                    .id("ai-thread-list")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.thread_scroll)
                    .child(list),
            )
            .child(scroll::bar("ai-thread-list", &self.thread_scroll))
            .into_any_element()
    }

    fn render_talk_view(
        &self,
        cli: &str,
        id: &str,
        bot_name: &SharedString,
        pane: &WeakEntity<AiPane>,
        cx: &App,
    ) -> Div {
        let theme = cx.theme().clone();
        let name: SharedString = malakt_ai::agent::Cli::from_key(cli)
            .map_or(cli, |c| c.label())
            .to_owned()
            .into();
        let items = self.session.read(cx).shown_items().to_vec();
        let mut list = col().gap_2().child(
            row()
                .id("ai-talk-title")
                .justify_center()
                .gap_2()
                .items_center()
                .pb_2()
                .text_sm()
                .child(bot_name.clone())
                .child(
                    app_icon("arrow-left-right")
                        .size_3p5()
                        .text_color(theme.muted_foreground),
                )
                .child(name.clone())
                .test_support(),
        );
        let label = |text: SharedString| {
            div()
                .px_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let mut chip = None;
        for (ix, item) in items.iter().enumerate() {
            let Item::AgentTalk { run, prompt, reply } = item else {
                continue;
            };
            if run.cli != cli || run.id != id {
                continue;
            }
            list = list
                .child(label(bot_name.clone()))
                .child(
                    row().child(
                        div()
                            .id(("ai-talk-sent", ix))
                            .max_w(relative(0.9))
                            .px_4()
                            .py_2()
                            .rounded(BUBBLE)
                            .bg(theme.secondary)
                            .text_sm()
                            .child(crate::render::selectable_text(
                                ("ai-talk-sent-text", ix),
                                prompt.clone(),
                                cx,
                            ))
                            .test_support(),
                    ),
                )
                .child(label(name.clone()))
                .child(
                    div()
                        .id(("ai-talk-got", ix))
                        .px_4()
                        .py_3()
                        .rounded(BUBBLE)
                        .border_1()
                        .border_color(theme.border)
                        .text_sm()
                        .child(
                            crate::md_copy::markdown(
                                ("ai-talk-got-text", ix),
                                self.md_text(ix, reply, false, cx),
                            )
                            .style(crate::render::md_style())
                            .markdown_extensions(crate::task_chip::extensions_in(pane))
                            .on_link_click(crate::browser::on_link),
                        )
                        .test_support(),
                );
            chip = crate::agent_chip::chip(
                "ai-talk-agent-row",
                "ai-talk-agent",
                run,
                false,
                Some(pane.clone()),
                cx,
            );
        }
        list.children(chip).child(
            row().justify_center().pt_3().child(feel::gloss(
                button("ai-talk-close")
                    .label(say!("チャットを閉じる"))
                    .outline()
                    .rounded(ButtonRounded::Large)
                    .on_click({
                        let pane = pane.clone();
                        move |_, _, cx| {
                            let _ = pane.update(cx, |this, cx| {
                                this.talk = None;
                                cx.notify();
                            });
                        }
                    }),
            )),
        )
    }

    fn sent_ref(&self, ix: usize, n: usize, r: &ShownRef, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let store = &self.db.read(cx).store;
        let (icon, exists) = match r.kind {
            RefKind::Task => (
                app_icon("list-todo")
                    .size_4()
                    .flex_none()
                    .into_any_element(),
                store.task(&r.id).is_ok(),
            ),
            RefKind::Workspace => match store.workspace(&r.id) {
                Ok(ws) => (
                    workspace_icon(ws.icon.as_deref(), ws.color.as_deref(), px(16.), cx),
                    true,
                ),
                Err(_) => (workspace_icon(None, None, px(16.), cx), false),
            },
            RefKind::Comment => (
                app_icon("message-square")
                    .size_4()
                    .flex_none()
                    .into_any_element(),
                store.comment(&r.id).is_ok(),
            ),
        };
        let chip = row()
            .id(("ai-ref", ix * 100 + n))
            .max_w(relative(0.9))
            .gap_1p5()
            .px_2()
            .h_8()
            .items_center()
            .rounded(feel::lg())
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .text_sm()
            .child(icon)
            .child(div().min_w_0().truncate().child(r.name.clone()));
        let (kind, id, name, session) = (
            r.kind,
            r.id.clone(),
            r.name.clone(),
            self.session.downgrade(),
        );
        chip.cursor_pointer()
            .hover(|s| s.border_color(theme.primary))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(match kind {
                    RefKind::Task => say!("タスクを開く"),
                    RefKind::Workspace => say!("ワークスペースを開く"),
                    RefKind::Comment => say!("コメントを開く"),
                })
                .build(window, cx)
            })
            .on_click(move |_, window, cx| {
                if !exists {
                    let _ = session.update(cx, |s, cx| s.ref_gone(kind, &name, cx));
                    return;
                }
                let op = match kind {
                    RefKind::Task => crate::MainOp::OpenTask(id.clone()),
                    RefKind::Workspace => crate::MainOp::OpenWorkspace(id.clone()),
                    RefKind::Comment => crate::MainOp::OpenComment(id.clone()),
                };
                crate::open_in_place(op, window, cx);
            })
            .test_support()
            .into_any_element()
    }

    fn waiting_mark(&self, ix: usize, pane: &WeakEntity<AiPane>, cx: &App) -> Option<AnyElement> {
        let theme = cx.theme();
        let session = self.session.read(cx);
        let waiting = session.waiting_at(ix, cx)?;
        let can_parallel = session.can_parallel();
        let can_interrupt = session.can_interrupt();
        let id = session.waiting_id(ix, cx).unwrap_or_default();
        let line = || {
            row()
                .justify_end()
                .gap_1()
                .px_1()
                .text_xs()
                .text_color(theme.muted_foreground)
        };
        let mark = match waiting {
            ai::Waiting::Routing => line()
                .id(("ai-waiting", ix))
                .child(Spinner::new().small())
                .child(crate::shimmer::shimmer(say!("振り分け中"), cx))
                .test_support(),
            ai::Waiting::Unread => line()
                .id(("ai-waiting", ix))
                .child(app_icon("circle-alert").size_3p5())
                .child(say!("未送信"))
                .test_support(),
            ai::Waiting::Queued(_) => line()
                .id(("ai-waiting", ix))
                .child(app_icon("clock").size_3p5())
                .child(say!("送信待ち"))
                .when(can_interrupt, |el| {
                    let session = self.session.clone();
                    el.child(feel::gloss(
                        button(("ai-waiting-now", ix))
                            .icon(app_icon("zap"))
                            .ghost()
                            .xsmall()
                            .tooltip(tell(SEND_NOW_TIP))
                            .on_click(move |_, _, cx| {
                                session.update(cx, |s, cx| s.waiting_now(id, cx));
                            }),
                    ))
                })
                .when(can_parallel, |el| {
                    let session = self.session.clone();
                    el.child(feel::gloss(
                        button(("ai-waiting-parallel", ix))
                            .icon(app_icon("split"))
                            .ghost()
                            .xsmall()
                            .tooltip(say!("並列にする"))
                            .on_click(move |_, _, cx| {
                                session.update(cx, |s, cx| s.waiting_to_parallel(id, cx));
                            }),
                    ))
                })
                .child({
                    let session = self.session.clone();
                    feel::gloss(
                        button(("ai-waiting-cancel", ix))
                            .icon(app_icon("x"))
                            .ghost()
                            .xsmall()
                            .tooltip(say!("キャンセル"; "queue"))
                            .on_click(move |_, _, cx| {
                                session.update(cx, |s, cx| s.unqueue(id, cx));
                            }),
                    )
                })
                .test_support(),
            ai::Waiting::Parallel {
                chat,
                title,
                done,
                movable,
                ..
            } => {
                let failed = done
                    && session.items.iter().any(
                        |i| matches!(i, Item::Thread(r) if r.chat == chat && r.error.is_some()),
                    );
                let open = {
                    let (pane, chat) = (pane.clone(), chat.clone());
                    row()
                        .id(("ai-sent-parallel", ix))
                        .min_w_0()
                        .gap_1()
                        .px_1()
                        .rounded(feel::md())
                        .items_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.secondary))
                        .child(thread_state(done, failed, theme))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(say!("並列: {title}", title)),
                        )
                        .child(app_icon("messages-square").size_3p5().flex_none())
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(say!("スレッド"))
                                .build(window, cx)
                        })
                        .on_click(move |_, window, cx| {
                            let _ = pane.update(cx, |this, cx| {
                                let of = ai::ThreadOf::new(this.session.read(cx).chat_id(), ix);
                                let shared = ai::shared(cx).read(cx);
                                let threaded = shared
                                    .parallel
                                    .iter()
                                    .any(|p| shared.is_thread_of(&p.session, &of, cx));
                                if threaded {
                                    this.open_branch(ix, window, cx);
                                } else {
                                    this.open_thread(&chat, cx);
                                }
                            });
                        })
                        .test_support()
                };
                line()
                    .id(("ai-waiting", ix))
                    .child(open)
                    .when(movable && can_parallel, |el| {
                        let session = self.session.clone();
                        el.child(feel::gloss(
                            button(("ai-sent-continue", ix))
                                .icon(app_icon("merge"))
                                .ghost()
                                .xsmall()
                                .tooltip(say!("続きにする"))
                                .on_click(move |_, _, cx| {
                                    session.update(cx, |s, cx| s.waiting_back(id, cx));
                                }),
                        ))
                    })
                    .test_support()
            }
        };
        Some(mark.into_any_element())
    }

    fn render_item(
        &self,
        ix: usize,
        item: &Item,
        pane: &WeakEntity<AiPane>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        match item {
            Item::Choices(options) => self.render_choices(ix, options, pane, cx),
            Item::Agent(run) => crate::agent_chip::chip(
                ("ai-agent-row", ix),
                ("ai-agent", ix),
                run,
                false,
                Some(pane.clone()),
                cx,
            )
            .unwrap_or_else(|| div().into_any_element()),
            Item::AgentTalk { run, reply, .. } => self.render_talk(ix, run, reply, pane, cx),
            Item::Agents(batch) => self.render_agents(ix, batch, pane, cx),
            Item::Thread(result) => self.render_thread(ix, result, pane, cx),
            Item::Refs(refs) => row()
                .id(("ai-refs", ix))
                .justify_end()
                .flex_wrap()
                .gap_1()
                .children(
                    refs.iter()
                        .enumerate()
                        .map(|(n, r)| self.sent_ref(ix, n, r, cx)),
                )
                .into_any_element(),
            Item::Files(files) => col()
                .gap_1()
                .child(
                    row()
                        .id(("ai-files", ix))
                        .justify_end()
                        .flex_wrap()
                        .gap_1()
                        .children(
                            files
                                .iter()
                                .enumerate()
                                .map(|(n, file)| sent_file(n, file, &self.session, cx)),
                        ),
                )
                .children(self.waiting_mark(ix, pane, cx))
                .into_any_element(),
            Item::Made(files) => row()
                .id(("ai-made", ix))
                .flex_wrap()
                .gap_1()
                .children(
                    files
                        .iter()
                        .enumerate()
                        .map(|(n, file)| made_file_row(n, file, &self.session, cx)),
                )
                .into_any_element(),
            Item::User(_) if self.editing == Some(ix) => {
                let value = self.edit_input.read(cx).value();
                row()
                    .justify_end()
                    .child(
                        div()
                            .id(("ai-user", ix))
                            .relative()
                            .max_w(relative(0.85))
                            .px_4()
                            .py_2()
                            .rounded(BUBBLE)
                            .bg(theme.background)
                            .text_sm()
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .rounded(BUBBLE)
                                    .border_1()
                                    .border_color(theme.primary),
                            )
                            .child(
                                div()
                                    .min_w(px(24.))
                                    .h_0()
                                    .overflow_hidden()
                                    .opacity(0.)
                                    .child(SharedString::from(format!("{value}\u{200b}"))),
                            )
                            .child(
                                div()
                                    .id(("ai-user-edit", ix))
                                    .mt(px(-7.))
                                    .mb(px(-7.))
                                    .ml(px(-7.))
                                    .mr(px(-23.))
                                    .child(
                                        Textarea::new(&self.edit_input)
                                            .appearance(false)
                                            .text_sm()
                                            .line_height(relative(EDIT_LINE_HEIGHT)),
                                    )
                                    .test_support(),
                            )
                            .test_support()
                            .on_action({
                                let pane = pane.clone();
                                move |_: &crate::Dismiss, window, cx| {
                                    let _ =
                                        pane.update(cx, |this, cx| this.cancel_edit(window, cx));
                                }
                            })
                            .on_action({
                                let pane = pane.clone();
                                move |_: &gpui_kit::base::actions::Cancel, window, cx| {
                                    let _ =
                                        pane.update(cx, |this, cx| this.cancel_edit(window, cx));
                                }
                            }),
                    )
                    .into_any_element()
            }
            Item::User(text) => {
                let from = self.session.read(cx).asked.get(&ix).cloned();
                let colors = self.bubble_colors(Speaker::Me, cx);
                let bubble = row().justify_end().child(
                    div()
                        .id(("ai-user", ix))
                        .relative()
                        .max_w(relative(0.85))
                        .px_4()
                        .py_2()
                        .rounded(BUBBLE)
                        .bubble(colors)
                        .text_sm()
                        .children(crate::bubbles::outline(colors, BUBBLE))
                        .child(
                            crate::md_copy::markdown(
                                ("ai-user-text", ix),
                                self.md_text(ix, text, true, cx),
                            )
                            .on_link_click(crate::browser::on_link),
                        )
                        .test_support()
                        .right_menu({
                            let text = text.clone();
                            let pane = pane.clone();
                            let asked = from.is_some();
                            move |menu, window, cx| {
                                let pane = pane.clone();
                                let menu = copy_menu(menu, say!("発言をコピー"), &text, window, cx);
                                if asked {
                                    return menu;
                                }
                                menu.item(PopupMenuItem::new(say!("編集")).on_click(
                                    move |_, window, cx| {
                                        let _ = pane
                                            .update(cx, |this, cx| this.start_edit(ix, window, cx));
                                    },
                                ))
                            }
                        }),
                );
                let waiting = self.waiting_mark(ix, pane, cx);
                if from.is_none() && waiting.is_none() {
                    return bubble.into_any_element();
                }
                col()
                    .gap_1()
                    .children(from.map(|from| {
                        row().justify_end().child(
                            div()
                                .id(("ai-asked", ix))
                                .px_1()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(from)
                                .test_support(),
                        )
                    }))
                    .child(bubble)
                    .children(waiting)
                    .into_any_element()
            }
            Item::Assistant(text) => row()
                .items_start()
                .child(
                    self.reply_bubble(("ai-assistant", ix), cx)
                        .flex_1()
                        .child(
                            crate::md_copy::markdown(
                                ("ai-text", ix),
                                self.md_text(ix, text, false, cx),
                            )
                            .style(crate::render::md_style())
                            .follow_text_color(true)
                            .markdown_extensions(crate::task_chip::extensions_in(pane))
                            .on_link_click(crate::browser::on_link),
                        )
                        .test_support()
                        .right_menu({
                            let text = text.clone();
                            move |menu, window, cx| {
                                copy_menu(menu, say!("回答をコピー"), &text, window, cx)
                            }
                        }),
                )
                .into_any_element(),
            Item::Tool { summary, state, .. } => {
                let (mark, color, detail): (&str, Hsla, Option<SharedString>) = match state {
                    ToolState::Running => ("…", theme.muted_foreground, None),
                    ToolState::Done => ("✓", theme.success, None),
                    ToolState::Failed(e) => ("×", theme.danger, Some(e.clone())),
                    ToolState::Denied => (
                        "×",
                        theme.muted_foreground,
                        Some(say!("拒否しました").into()),
                    ),
                };
                let copied: SharedString = tool_line(item).unwrap_or_default().into();
                col()
                    .id(("ai-tool", ix))
                    .px_2()
                    .py_1()
                    .text_xs()
                    .child(
                        row()
                            .gap_2()
                            .child(div().flex_none().text_color(color).child(mark))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(crate::render::selectable_text(
                                        ("ai-tool-text", ix),
                                        summary.clone(),
                                        cx,
                                    )),
                            ),
                    )
                    .when_some(detail, |d, detail| {
                        d.child(div().pl_5().text_color(color).child(
                            crate::render::selectable_text(("ai-tool-detail", ix), detail, cx),
                        ))
                    })
                    .test_support()
                    .right_menu(move |menu, window, cx| {
                        tool_menu(menu, &copied, &copied, window, cx)
                    })
                    .into_any_element()
            }
            Item::Notice(text) => {
                let stopped = crate::ai::stopped_parts(text);
                let again = stopped.is_some() && self.offers_again(ix, cx);
                row()
                    .justify_center()
                    .child(
                        div()
                            .id(("ai-notice", ix))
                            .max_w(relative(0.9))
                            .px_3()
                            .py_1()
                            .rounded(feel::lg())
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .when(again, |d| d.flex().items_center().gap_1())
                            .map(|d| match stopped {
                                Some((head, Some(elapsed))) => d
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(crate::render::selectable_text(
                                        ("ai-notice-text", ix),
                                        SharedString::from(head),
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .id(("ai-notice-elapsed", ix))
                                            .flex_none()
                                            .mono_font(cx)
                                            .child(SharedString::from(elapsed.to_owned()))
                                            .test_support(),
                                    ),
                                _ => d.child(crate::render::selectable_text(
                                    ("ai-notice-text", ix),
                                    text.clone(),
                                    cx,
                                )),
                            })
                            .when(again, |d| d.child(again_icons(ix, pane, cx)))
                            .test_support(),
                    )
                    .into_any_element()
            }
            Item::Error(text) => {
                let again = self.offers_again(ix, cx);
                div()
                    .id(("ai-error", ix))
                    .px_2()
                    .py_1()
                    .rounded(feel::md())
                    .bg(theme.danger)
                    .text_color(theme.danger_foreground)
                    .text_sm()
                    .child(
                        div()
                            .id(("ai-error-body", ix))
                            .child(
                                crate::render::selectable_text(
                                    ("ai-error-text", ix),
                                    crate::ai::brief_note(text),
                                    cx,
                                )
                                .selection_color(theme.danger_foreground.opacity(0.35)),
                            )
                            .test_support(),
                    )
                    .when(again, |d| {
                        let agent = malakt_ai::provider::signed_out_agent(malakt_ai::brief(text));
                        d.child(again_buttons(ix, agent.map(|agent| agent.id), pane, cx))
                    })
                    .test_support()
                    .into_any_element()
            }
        }
    }

    fn offers_again(&self, ix: usize, cx: &App) -> bool {
        let session = self.session.read(cx);
        ix + 1 == session.shown_items().len() && session.can_ask_again(cx)
    }

    fn render_agents(
        &self,
        ix: usize,
        batch: &AgentBatch,
        pane: &WeakEntity<AiPane>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let total = batch.jobs.len();
        let settled = batch.settled();
        let count = |wanted: fn(&JobState) -> bool| {
            batch.jobs.iter().filter(|job| wanted(&job.state)).count()
        };
        let running = count(|s| *s == JobState::Running);
        let waiting = count(|s| *s == JobState::Waiting);
        let failed = count(|s| matches!(s, JobState::Failed(_)));
        let mut detail: Vec<String> = Vec::new();
        for (label, n) in [
            (say!("実行中"), running),
            (say!("待ち"), waiting),
            (say!("失敗"), failed),
        ] {
            if n > 0 {
                detail.push(format!("{label} {n}"));
            }
        }
        let store = &self.db.read(cx).store;
        let mut card = col()
            .id(("ai-agents", ix))
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .elevate(Elevation::Low, cx)
            .text_xs()
            .child(
                row()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .items_center()
                    .child(if settled < total {
                        Spinner::new().small().into_any_element()
                    } else {
                        app_icon("terminal")
                            .size_3()
                            .flex_none()
                            .text_color(if failed > 0 {
                                theme.danger
                            } else {
                                theme.muted_foreground
                            })
                            .into_any_element()
                    })
                    .child(
                        div()
                            .id(("ai-agents-count", ix))
                            .flex_none()
                            .child(say!("エージェント {settled} / {total}", settled, total))
                            .test_support(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(detail.join("・")),
                    ),
            );
        for (n, job) in batch.jobs.iter().enumerate() {
            let key = ix * 100_000 + n;
            let (mark, why): (AnyElement, Option<SharedString>) = match &job.state {
                JobState::Waiting => (
                    div()
                        .text_color(theme.muted_foreground)
                        .child("・")
                        .into_any_element(),
                    None,
                ),
                JobState::Running => (Spinner::new().small().into_any_element(), None),
                JobState::Done => (
                    div()
                        .text_color(theme.success)
                        .child("✓")
                        .into_any_element(),
                    None,
                ),
                JobState::Failed(why) => (
                    div().text_color(theme.danger).child("×").into_any_element(),
                    Some(why.clone()),
                ),
            };
            let elapsed = job.started.and_then(|began| {
                let ended = job.ended.unwrap_or_else(crate::part::live_now_ms);
                malakt_core::view::chat_elapsed_label(ended - began)
            });
            let title = div()
                .id(("ai-agent-job", key))
                .min_w_0()
                .truncate()
                .child(job.title.clone());
            let title = {
                let exists = store.task(&job.task).is_ok();
                let (id, name, session) = (
                    job.task.clone(),
                    job.title.clone(),
                    self.session.downgrade(),
                );
                title
                    .cursor_pointer()
                    .hover(|s| s.text_color(theme.primary))
                    .tooltip(|window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(say!("タスクを開く"))
                            .build(window, cx)
                    })
                    .on_click(move |_, window, cx| {
                        if !exists {
                            let _ =
                                session.update(cx, |s, cx| s.ref_gone(RefKind::Task, &name, cx));
                            return;
                        }
                        crate::open_in_place(crate::MainOp::OpenTask(id.clone()), window, cx);
                    })
                    .test_support()
                    .into_any_element()
            };
            card = card.child(
                col()
                    .px_2()
                    .py_1()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .child(div().flex_none().w_4().flex().justify_center().child(mark))
                            .child(div().flex_1().min_w_0().flex().child(title))
                            .when_some(elapsed, |d, elapsed| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .mono_font(cx)
                                        .text_color(theme.muted_foreground)
                                        .child(elapsed),
                                )
                            })
                            .children(job.run.as_ref().and_then(|run| {
                                crate::agent_chip::chip_in_row(
                                    ("ai-agent-job-row", key),
                                    ("ai-agent-job-chip", key),
                                    run,
                                    Some(pane.clone()),
                                    cx,
                                )
                            })),
                    )
                    .when_some(why, |d, why| {
                        d.child(
                            div()
                                .id(("ai-agent-job-why", key))
                                .pl_6()
                                .text_color(theme.danger)
                                .child(crate::render::selectable_text(
                                    ("ai-agent-job-why-text", key),
                                    why,
                                    cx,
                                ))
                                .test_support(),
                        )
                    }),
            );
        }
        card.test_support().into_any_element()
    }

    fn render_tools(
        &self,
        start: usize,
        tools: &[Item],
        pane: WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let open = self.open_tools.contains(&start);
        let state_of = |item: &Item| match item {
            Item::Tool { state, .. } => Some(state.clone()),
            _ => None,
        };
        let failed = tools.iter().any(|item| {
            matches!(
                state_of(item),
                Some(ToolState::Failed(_) | ToolState::Denied)
            )
        });
        let running = tools
            .iter()
            .any(|item| state_of(item) == Some(ToolState::Running));
        let term_row = tools.iter().rev().find_map(|item| match item {
            Item::Tool { summary, tab, .. } => crate::browser::summary_page(summary)
                .map(ToolShell::Page)
                .or_else(|| tab.map(|tab| ToolShell::Term(Some(tab))))
                .or_else(|| term::bot::summary_tab(summary).map(ToolShell::Term)),
            _ => None,
        });
        let (look_icon, look_label) = match term_row {
            Some(ToolShell::Page(_)) => ("globe", say!("ブラウザで見る")),
            _ => ("square-terminal", say!("ターミナルで見る")),
        };
        let in_shell = self.mode != PaneMode::Threads
            && tools.iter().any(|item| match item {
                Item::Tool { summary, .. } => {
                    term_row.is_some() || malakt_ai::tools::shows_in_shell(summary)
                }
                _ => false,
            });
        let (shell_from, menu_from) = (pane.clone(), pane.clone());
        let last: SharedString = match tools.last() {
            Some(Item::Tool { summary, .. }) => summary
                .lines()
                .next()
                .unwrap_or_default()
                .to_string()
                .into(),
            _ => SharedString::default(),
        };
        let copied: SharedString = tools
            .iter()
            .filter_map(tool_line)
            .collect::<Vec<_>>()
            .join("\n")
            .into();
        let last_line = tools.last().and_then(tool_line).unwrap_or_default();
        let spans: Vec<(i64, Option<i64>)> = {
            let session = self.session.read(cx);
            (start..start + tools.len())
                .filter_map(|ix| session.tool_spans.get(&ix).copied())
                .collect()
        };
        let elapsed = spans.iter().map(|span| span.0).min().and_then(|began| {
            let ended = spans
                .iter()
                .map(|span| span.1.unwrap_or_else(crate::part::live_now_ms))
                .max()
                .unwrap_or(began);
            malakt_core::view::chat_elapsed_label(ended - began)
        });
        let lines: Vec<AnyElement> = if open {
            tools
                .iter()
                .enumerate()
                .map(|(offset, item)| self.render_item(start + offset, item, &pane, cx))
                .collect()
        } else {
            Vec::new()
        };
        col()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .elevate(Elevation::Low, cx)
            .child(
                row()
                    .id(("ai-tools", start))
                    .gap_2()
                    .px_2()
                    .py_1()
                    .items_center()
                    .text_xs()
                    .cursor_pointer()
                    .rounded(feel::md())
                    .lit(theme.muted, cx)
                    .active(|s| s.opacity(0.6))
                    .child(
                        app_icon(if open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        })
                        .size_3()
                        .flex_none(),
                    )
                    .child(if running {
                        Spinner::new().small().into_any_element()
                    } else {
                        app_icon("wrench")
                            .size_3()
                            .flex_none()
                            .text_color(if failed {
                                theme.danger
                            } else {
                                theme.muted_foreground
                            })
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex_none()
                            .child(say!("ツール {n} 件", n = tools.len())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(last),
                    )
                    .when_some(elapsed, |d, elapsed| {
                        d.child(
                            div()
                                .id(("ai-tools-time", start))
                                .flex_none()
                                .mono_font(cx)
                                .text_color(theme.muted_foreground)
                                .child(elapsed)
                                .test_support(),
                        )
                    })
                    .when(in_shell, |d| {
                        d.child(feel::gloss(
                            button(("ai-tools-shell", start))
                                .icon(app_icon(look_icon))
                                .tooltip(look_label)
                                .ghost()
                                .xsmall()
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    let _ = shell_from.update(cx, |this, cx| {
                                        this.show_tool_shell(term_row, window, cx)
                                    });
                                }),
                        ))
                    })
                    .on_click(move |_: &ClickEvent, _, cx| {
                        let _ = pane.update(cx, |this, cx| {
                            if !this.open_tools.remove(&start) {
                                this.open_tools.insert(start);
                            }
                            cx.notify();
                        });
                    })
                    .test_support()
                    .right_menu(move |menu, window, cx| {
                        let from = menu_from.clone();
                        let menu = menu.when(in_shell, |menu| {
                            menu.item(
                                PopupMenuItem::new(look_label)
                                    .icon(app_icon(look_icon))
                                    .on_click(move |_, window, cx| {
                                        let _ = from.update(cx, |this, cx| {
                                            this.show_tool_shell(term_row, window, cx)
                                        });
                                    }),
                            )
                            .separator()
                        });
                        tool_menu(menu, &copied, &last_line, window, cx)
                    }),
            )
            .when(open, |d| {
                d.child(
                    col()
                        .border_t_1()
                        .border_color(theme.border)
                        .children(lines)
                        .with_animation(("ai-tools-in", start), appear(), |el, delta| {
                            el.opacity(delta)
                        }),
                )
            })
            .into_any_element()
    }

    fn render_pills(&self, tight: Tight, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
        let provider = session.provider;
        let model = session.model().to_owned();
        let cut = tight == Tight::Cut;
        let held = |pill: AnyElement| {
            div()
                .min_w_0()
                .when(!cut, |d| d.flex_none())
                .overflow_hidden()
                .child(pill)
                .into_any_element()
        };
        let mut pills = Vec::new();
        let usage_key = session.key.clone();
        let (agent_profile, agent_runs) = (session.agent_profile.clone(), session.agent_place());
        let open = self.picker.read(cx).open();
        let focus = self.picker.read(cx).focus_handle(cx);
        let (shown, id): (SharedString, SharedString) = if !model.is_empty() {
            let label = session.model_label(&model);
            (
                crate::ai_pick::short_model(provider.label(), &label),
                model.clone().into(),
            )
        } else {
            let unset = if provider.compat().is_some() && !provider.is_agent() {
                say!("未選択").into()
            } else {
                session.default_model_label()
            };
            let named = format!("{}　{unset}", provider.label());
            (named.into(), say!("モデル").into())
        };
        let settings = session.settings_suffix();
        let tip: SharedString = format!("{}　{id}", provider.full_label()).into();
        let busy = session.models_busy();
        let trigger = button("ai-pick-model")
            .ghost()
            .small()
            .h(px(28.))
            .px_1p5()
            .accessibility_label(provider.full_label())
            .child(crate::ai_pick::access_badge(provider.access(), false))
            .child(div().min_w_0().truncate().child(shown))
            .when(!settings.is_empty(), |b| {
                b.child(
                    div()
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .child(settings),
                )
            })
            .dropdown_caret(!busy)
            .when(busy, |b| {
                b.child(
                    div()
                        .id("ai-pick-models-busy")
                        .flex_none()
                        .child(gpui_kit::component::spinner::Spinner::new().small())
                        .test_support(),
                )
            })
            .tooltip(tip)
            .tooltip_placement(Placement::Right)
            .map_button(|b| b.min_w_0().when(cut, |b| b.flex_shrink(1.)));
        let (content, changed) = (self.picker.clone(), self.picker.downgrade());
        pills.push(held(
            gpui_kit::component::popover::Popover::new("ai-pick-model-menu")
                .anchor(Anchor::BottomLeft)
                .open(open.is_some())
                .track_focus(&focus)
                .p_0()
                .on_open_change(move |open, window, cx| {
                    let open = *open;
                    let _ = changed.update(cx, |picker, cx| {
                        if open {
                            picker.show(Kind::Model, window, cx);
                        } else {
                            picker.close(cx);
                        }
                    });
                })
                .trigger(trigger.on_click(|_, _, _| {}))
                .content(move |_, _, _| content.clone().into_any_element())
                .into_any_element(),
        ));
        let context = session.context_meter();
        let agent = provider.is_agent().then(|| crate::usage::AgentShell {
            label: crate::term::agent_shell_shown(
                agent_profile.as_deref(),
                agent_runs.as_deref(),
                cx,
            ),
            profile: agent_profile.clone(),
            runs: agent_runs.clone(),
        });
        let talk = self.session.downgrade();
        let words = tight == Tight::Full;
        let conversation = self.session.read(cx).conversation.clone();
        if let Some(usage) = crate::usage::pill(
            provider,
            &model,
            &usage_key,
            context,
            agent,
            talk,
            conversation,
            words,
            cx,
        ) {
            pills.push(usage);
        }
        pills
    }

    fn bot_picker(
        &self,
        bot: Option<&AiBot>,
        bots: &[AiBot],
        busy: bool,
        pane: WeakEntity<AiPane>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let name = bot.map(|b| b.name.clone().into());
        let name: SharedString = name.unwrap_or_else(|| say!("bot を選ぶ").into());
        let current = bot.map(|b| b.id.clone());
        let bots: Vec<AiBot> = bots.to_vec();
        let main = db::shared(cx)
            .read(cx)
            .store
            .main_ai_bot()
            .map(|b| b.id)
            .ok();
        let face = match bot {
            Some(bot) => crate::bot_look::with_main(
                "ai-bot-pick-main",
                crate::bot_look::face("ai-bot-face", bot, px(24.), busy, cx),
                px(24.),
                main.as_deref() == Some(bot.id.as_str()),
                cx,
            ),
            None => app_icon("bot").size_4().into_any_element(),
        };
        button("ai-bot-pick")
            .ghost()
            .min_w_0()
            .h(px(32.))
            .pl(px(4.))
            .pr(px(10.))
            .rounded_full()
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .child(
                row()
                    .min_w_0()
                    .gap_2()
                    .child(face)
                    .child(div().min_w_0().truncate().text_sm().child(name))
                    .child(
                        app_icon("chevron-down")
                            .xsmall()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .tooltip(say!("bot を選ぶ"))
            .pop_menu_at(Anchor::TopCenter, move |mut menu, _, _| {
                for (ix, bot) in bots.iter().enumerate() {
                    let pane = pane.clone();
                    let look = bot.clone();
                    let id = bot.id.clone();
                    let is_main = main.as_deref() == Some(bot.id.as_str());
                    menu = menu.item(
                        PopupMenuItem::element(move |_, cx| {
                            row()
                                .gap_2()
                                .child(crate::bot_look::face(
                                    ("ai-bot-menu-face", ix),
                                    &look,
                                    px(20.),
                                    false,
                                    cx,
                                ))
                                .child(look.name.clone())
                                .when(is_main, |d| d.child(crate::bot_look::main_star()))
                        })
                        .checked(current.as_deref() == Some(bot.id.as_str()))
                        .on_click(move |_, _, cx| {
                            let _ = pane.update(cx, |this, cx| this.pick_bot(&id, cx));
                        }),
                    );
                }
                let (add, edit) = (pane.clone(), pane.clone());
                let editing = current.clone();
                menu.separator()
                    .item(
                        PopupMenuItem::new(say!("bot を追加"))
                            .icon(app_icon("plus"))
                            .on_click(move |_, window, cx| {
                                let _ = add.update(cx, |this, cx| {
                                    this.open_settings(window, cx);
                                    if let Some(bot) =
                                        this.settings.update(cx, |s, cx| s.add_bot(window, cx))
                                    {
                                        this.pick_bot(&bot.id, cx);
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(say!("bot を編集"))
                            .icon(app_icon("square-pen"))
                            .on_click(move |_, window, cx| {
                                let editing = editing.clone();
                                let _ = edit.update(cx, |this, cx| {
                                    this.open_settings(window, cx);
                                    if let Some(id) = editing {
                                        this.settings
                                            .update(cx, |s, cx| s.open_bot(&id, window, cx));
                                    }
                                    cx.notify();
                                });
                            }),
                    )
            })
            .into_any_element()
    }

    fn render_streaming(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if !self.stream_seen.0 .1 {
            return div().into_any_element();
        }
        let bot = self.session.read(cx).current_bot(cx).ok();
        let colors = crate::bubbles::colors(bot.as_ref(), Speaker::Bot, cx);
        row()
            .items_start()
            .child(
                div()
                    .id("ai-streaming")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .px_4()
                    .py_3()
                    .rounded(BUBBLE)
                    .bubble(colors)
                    .text_sm()
                    .children(crate::bubbles::outline(colors, BUBBLE))
                    .child(
                        crate::md_copy::copies_source(gpui_kit::component::text::TextView::new(
                            &self.stream_text,
                        ))
                        .style(crate::render::md_style())
                        .follow_text_color(true)
                        .markdown_extensions(crate::task_chip::extensions_in(
                            &cx.entity().downgrade(),
                        ))
                        .on_link_click(crate::browser::on_link),
                    )
                    .test_support(),
            )
            .into_any_element()
    }

    fn chat_rows(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.talk.is_some() {
            return None;
        }
        let bot = self.session.read(cx).current_bot(cx).ok();
        let colors = Some((
            crate::bubbles::colors(bot.as_ref(), Speaker::Bot, cx),
            crate::bubbles::colors(bot.as_ref(), Speaker::Me, cx),
        ));
        let name: SharedString = bot.map_or("AI bot".into(), |b| b.name.into());
        let setting = Some((crate::path_chip::kinds(cx), malakt_core::view::today()));
        if *self.row_colors.borrow() != colors
            || *self.row_bot.borrow() != name
            || *self.row_setting.borrow() != setting
        {
            *self.row_colors.borrow_mut() = colors;
            *self.row_bot.borrow_mut() = name;
            *self.row_setting.borrow_mut() = setting;
            self.rows.borrow_mut().redraw();
        }
        let plan: Vec<(usize, Option<i64>)> = {
            let session = self.session.read(cx);
            let items = session.shown_items();
            let mut plan = Vec::new();
            let mut last_at = None;
            let mut ix = 0;
            while ix < items.len() {
                let mut time = None;
                let said = !matches!(items[ix], Item::Assistant(_));
                if let Some(&at) = session.item_times.get(&ix).filter(|_| said) {
                    if malakt_core::view::chat_time_break(last_at, at) {
                        time = Some(at);
                    }
                    last_at = Some(at);
                }
                plan.push((ix, time));
                let mut end = ix;
                while end < items.len() && matches!(items[end], Item::Tool { .. }) {
                    end += 1;
                }
                ix = if end > ix { end } else { ix + 1 };
            }
            plan
        };
        *self.row_times.borrow_mut() = plan
            .iter()
            .filter_map(|(ix, at)| Some((*ix, (*at)?)))
            .collect();
        let held = {
            let session = self.session.read(cx);
            let streams = session
                .streaming
                .as_ref()
                .is_some_and(|text| !text.trim().is_empty());
            let items = session.shown_items();
            let mut held = plan.len();
            for (n, &(ix, _)) in plan.iter().enumerate().rev() {
                let waits = matches!(
                    session.waiting_at(ix, cx),
                    Some(ai::Waiting::Queued(_) | ai::Waiting::Routing)
                );
                let carried = held == n + 1
                    && held < plan.len()
                    && matches!(items[ix], Item::Refs(_) | Item::Files(_))
                    && !session.item_times.contains_key(&(ix + 1));
                if !streams || !(waits || carried) {
                    break;
                }
                held = n;
            }
            held
        };
        *self.held_rows.borrow_mut() = plan[held..].iter().map(|(ix, _)| *ix).collect();
        let mut rows = self.rows.borrow_mut();
        rows.begin(Some(&self.chat_scroll));
        let placed: Vec<AnyElement> = plan[..held]
            .iter()
            .enumerate()
            .map(|(n, (start, _))| rows.place(n, *start, Self::draw_row, cx))
            .collect();
        (!placed.is_empty()).then(|| rows.list(placed).gap_2().into_any_element())
    }

    fn bubble_colors(&self, speaker: Speaker, cx: &App) -> BubbleColors {
        let stored = *self.row_colors.borrow();
        match (stored, speaker) {
            (Some((bot, _)), Speaker::Bot) => bot,
            (Some((_, me)), Speaker::Me) => me,
            (None, _) => crate::bubbles::colors(None, speaker, cx),
        }
    }

    fn draw_row(&mut self, start: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.drawn_row(start, cx)
    }

    fn drawn_row(&self, start: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let pane = cx.entity().downgrade();
        let session = self.session.read(cx);
        let items = session.shown_items();
        if start >= items.len() {
            return div().into_any_element();
        }
        let bot_name = self.row_bot.borrow().clone();
        let time = self.row_times.borrow().get(&start).copied().map(|at| {
            div()
                .id(("ai-time", start))
                .w_full()
                .pt_2()
                .text_center()
                .text_xs()
                .text_color(theme.muted_foreground)
                .mono_font(cx)
                .child(malakt_core::view::format_chat_time(
                    at,
                    malakt_core::now_ms(),
                ))
                .test_support()
        });
        let mut end = start;
        while end < items.len() && matches!(items[end], Item::Tool { .. }) {
            end += 1;
        }
        let element = if end > start {
            self.render_tools(start, &items[start..end], pane.clone(), cx)
        } else {
            let element = self.render_item(start, &items[start], &pane, cx);
            if matches!(items[start], Item::User(_) | Item::Assistant(_)) {
                self.reactable(start, element, &bot_name, pane.clone(), cx)
            } else {
                element
            }
        };
        let now = cx.background_executor().now();
        let shown = *self.row_shown.borrow_mut().entry(start).or_insert(now);
        let body = div().child(element);
        let body = if now.saturating_duration_since(shown) < APPEAR {
            body.with_animation(("ai-item-in", start), appear(), |el, delta| {
                el.opacity(delta)
            })
            .into_any_element()
        } else {
            body.into_any_element()
        };
        col()
            .w_full()
            .gap_2()
            .children(time)
            .child(body)
            .into_any_element()
    }

    fn render_chat(&self, viewport: Size<Pixels>, cx: &mut Context<Self>) -> AnyElement {
        let tutorial = self.tutorial_step(cx);
        let theme = cx.theme().clone();
        let mut looks = self
            .face_edit
            .then(|| self.session.read(cx).current_bot(cx).ok())
            .flatten()
            .map(|bot| self.settings.update(cx, |s, cx| s.bot_looks(&bot, cx)));
        let rows = self.chat_rows(cx);
        let held = self.held_rows.borrow().clone();
        let held: Vec<AnyElement> = held
            .into_iter()
            .map(|start| self.drawn_row(start, cx))
            .collect();
        let session = self.session.read(cx);
        let busy = session.busy;
        let typed = !self.input.read(cx).value().trim().is_empty();
        let calls = self.skill_calls(cx);
        let auto_run = session.auto_run;
        let shell_label = match (session.shell_place, ai::shared(cx).read(cx).shell_place) {
            (ShellPlace::Docked, _) => say!("シェルを閉じる"),
            (ShellPlace::Window(_) | ShellPlace::Pane(_), _)
            | (_, ShellPlace::Window(_) | ShellPlace::Pane(_)) => say!("シェルを表示"),
            _ => say!("シェルを開く"),
        };
        let mode = self.mode;
        let pane = cx.entity().downgrade();
        let pane_for_picker = pane.clone();
        let (bot, bots, bot_error) = {
            let store = &self.db.read(cx).store;
            let (bot, bots) = (session.current_bot(cx), store.ai_bots());
            let failed = bots.as_ref().err().map(ToString::to_string);
            let error = bot.as_ref().err().cloned().or(failed);
            (
                bot.ok(),
                bots.unwrap_or_default(),
                error.map(SharedString::from),
            )
        };
        let gone = session.bot_gone(cx);
        let lit = {
            let main = self.db.read(cx).store.main_ai_bot().map(|b| b.id).ok();
            ai::shared(cx).read(cx).lit_bots(&bots, main.as_deref(), cx)
        };
        let choose_again =
            || gone.then(|| self.bot_picker(None, &bots, false, pane_for_picker.clone(), cx));
        let close =
            (mode == PaneMode::Docked).then(|| {
                feel::gloss(round_button("ai-close", "x", say!("閉じる"), cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(main) = &this.main {
                            let _ = main.update(cx, |main, cx| {
                                main.ai_open = false;
                                cx.notify();
                            });
                            this.session.update(cx, |s, cx| s.set_open(false, cx));
                        }
                    }),
                ))
            });
        let bar = || {
            row()
                .id("ai-bar")
                .flex_none()
                .h(BAR + gpui_kit::px(1.))
                .pl_3()
                .pr_2()
                .gap_0p5()
                .border_b_1()
                .border_color(theme.border)
                .test_support()
        };
        let badge = auto_run.then(|| {
            div()
                .id("ai-auto-badge")
                .flex_none()
                .size(ROUND)
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(theme.warning)
                .text_color(theme.warning_foreground)
                .child(app_icon("zap").size_4())
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(say!("オート実行")).build(window, cx)
                })
                .test_support()
        });
        let right_items = 2 + usize::from(badge.is_some()) + usize::from(close.is_some());
        let sub_close = || {
            feel::gloss(
                round_button("ai-sub-close", "x", say!("閉じる"), cx).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.close_settings(window, cx);
                        this.side = None;
                        cx.notify();
                    },
                )),
            )
        };
        let menu = || {
            let pane = pane.clone();
            round_button("ai-menu", "ellipsis", say!("メニュー"), cx).pop_menu_at(
                Anchor::TopRight,
                move |menu, _, _| {
                    let item = |label: &'static str,
                                icon: &str,
                                run: fn(&mut AiPane, &mut Window, &mut Context<AiPane>)| {
                        let pane = pane.clone();
                        PopupMenuItem::new(label).icon(app_icon(icon)).on_click(
                            move |_, window, cx| {
                                let _ = pane.update(cx, |this, cx| run(this, window, cx));
                            },
                        )
                    };
                    let menu = menu.item(item(say!("設定"), "settings", |this, window, cx| {
                        this.open_settings(window, cx);
                    }));
                    let history = item(
                        say!("AI の実行履歴"),
                        "list-todo",
                        |this, window, cx| {
                            this.open_side(Side::Runs, window, cx);
                        },
                    );
                    if matches!(mode, PaneMode::Pane | PaneMode::Threads) {
                        return menu.item(history);
                    }
                    menu.item(item(shell_label, "terminal", |this, window, cx| {
                        this.toggle_shell(window, cx)
                    }))
                    .item(if mode == PaneMode::ChatWindow {
                        item(
                            say!("メインウィンドウに戻す"),
                            "panel-right",
                            |_, window, _| window.remove_window(),
                        )
                    } else {
                        item(
                            say!("別ウィンドウで開く"),
                            "picture-in-picture-2",
                            |this, _, cx| this.detach(PaneMode::ChatWindow, cx),
                        )
                    })
                    .item(history)
                },
            )
        };
        let header =
            if self.settings_open {
                bar()
                    .pl_2()
                    .child(feel::gloss(
                        icon_button("ai-settings-toggle", "arrow-left", say!("チャットに戻る"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_settings(window, cx)),
                            ),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl_1()
                            .text_sm()
                            .child(say!("AI の設定")),
                    )
                    .children(badge)
                    .child(sub_close())
            } else if let Some(side) = self.side {
                bar()
                    .pl_2()
                    .child(feel::gloss(
                        icon_button("ai-side-back", "arrow-left", say!("チャットに戻る")).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.side = None;
                                cx.notify();
                            }),
                        ),
                    ))
                    .child(div().flex_1().min_w_0().pl_1().text_sm().child(match side {
                        Side::Runs => say!("AI の実行履歴"),
                    }))
                    .children(badge)
                    .child(sub_close())
            } else if mode == PaneMode::Threads {
                let shared = ai::shared(cx).read(cx);
                let thread = shared.parallel.iter().find(|p| p.session == self.session);
                let title = thread.map_or_else(SharedString::default, |p| p.title.clone());
                let elapsed =
                    thread.and_then(|p| malakt_core::view::chat_elapsed_label(p.elapsed(now_ms())));
                bar()
                    .gap_2()
                    .children(thread.map(|p| thread_state(p.done, p.error.is_some(), &theme)))
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(title))
                    .when_some(elapsed, |d, elapsed| {
                        d.child(
                            div()
                                .flex_none()
                                .pr_1()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .mono_font(cx)
                                .child(elapsed),
                        )
                    })
                    .children(choose_again())
                    .child(menu())
            } else if session.thread.is_some() {
                let host = self.branch_host.clone();
                bar()
                    .gap_2()
                    .child(app_icon("messages-square").size_4())
                    .child(div().flex_1().min_w_0().text_sm().child(say!("スレッド")))
                    .children(choose_again())
                    .child(feel::gloss(
                        round_button("ai-thread-close", "x", say!("閉じる"), cx).on_click(
                            move |_, window, cx| {
                                if let Some(host) = &host {
                                    let _ = host.update(cx, |host, cx| {
                                        host.close_branch(window, cx);
                                    });
                                }
                            },
                        ),
                    ))
            } else {
                let side = |items: usize| {
                    row()
                        .flex_1()
                        .flex_shrink_0()
                        .min_w(round_row(items))
                        .gap(ROUND_GAP)
                };
                bar()
                    .pl_2()
                    .gap_2()
                    .child(side(1).child(feel::gloss(
                        round_button("ai-chats", "history", say!("会話の一覧"), cx).on_click(
                            cx.listener(|this, _, window, cx| this.toggle_chats(window, cx)),
                        ),
                    )))
                    .child(
                        div()
                            .flex_shrink(1.)
                            .max_w(px(220.))
                            .min_w_0()
                            .child(self.bot_picker(
                                bot.as_ref(),
                                &bots,
                                bot.as_ref().is_some_and(|b| lit.contains(&b.id)),
                                pane_for_picker.clone(),
                                cx,
                            )),
                    )
                    .child(
                        side(right_items)
                            .justify_end()
                            .children(badge)
                            .child(feel::gloss(
                                round_button(
                                    "ai-new-chat",
                                    "message-square-plus",
                                    say!("新しいチャット"),
                                    cx,
                                )
                                .on_click(cx.listener(Self::new_chat_here)),
                            ))
                            .child(menu())
                            .children(close),
                    )
            };

        let mut list = col().gap_2().p_3();
        if session.shown_items().is_empty() && session.thread.is_none() {
            let has_key = matches!(session.key, KeyState::Present { .. });
            let mut start = col().id("ai-empty").items_center().gap_2().pt_10().child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .text_color(theme.muted_foreground)
                    .child(match &bot {
                        Some(bot) => self.render_empty_bot(bot, looks.take(), cx),
                        None => app_icon("bot").size_8().into_any_element(),
                    }),
            );
            let local = session.provider == malakt_ai::Provider::Local;
            let local_ready = session.local_server.is_some();
            if local && !local_ready && session.local_searching {
                start = start.child(Spinner::new().small());
            } else if local && !local_ready {
                start = start
                    .child(feel::gloss(
                        button("ai-empty-server")
                            .icon(app_icon("server"))
                            .label(say!("サーバーを設定"))
                            .outline()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_settings(window, cx);
                            })),
                    ))
                    .when_some(session.local_error.clone(), |d, error| {
                        d.child(
                            div()
                                .max_w(px(320.))
                                .text_xs()
                                .text_center()
                                .text_color(theme.danger)
                                .child(error),
                        )
                    });
            } else if !has_key && session.provider == malakt_ai::Provider::GrokBuild {
                start = start.child(feel::gloss(
                    button("ai-empty-grok-sign-in")
                        .icon(app_icon("log-in"))
                        .label(say!("Grok Build で続ける"))
                        .outline()
                        .small()
                        .loading(!matches!(session.grok, crate::ai::ChatGptSignIn::Idle))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.session.update(cx, |s, cx| s.sign_in_grok(cx));
                        })),
                ));
                start = start.when_some(session.grok_error.clone(), |d, error| {
                    d.child(
                        div()
                            .id("ai-empty-grok-error")
                            .max_w(px(320.))
                            .text_xs()
                            .text_center()
                            .text_color(theme.danger)
                            .child(error)
                            .test_support(),
                    )
                });
            } else if !has_key && session.provider == malakt_ai::Provider::ChatGpt {
                start = start.child(feel::gloss(
                    button("ai-empty-sign-in")
                        .icon(app_icon("log-in"))
                        .label(say!("ChatGPT で続ける"))
                        .outline()
                        .small()
                        .loading(!matches!(session.chatgpt, crate::ai::ChatGptSignIn::Idle))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.session.update(cx, |s, cx| s.sign_in_chatgpt(cx));
                        })),
                ));
            } else if !has_key {
                start = start.child(feel::gloss(
                    button("ai-empty-key")
                        .icon(app_icon("settings"))
                        .label(say!("API キーを設定"))
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_settings(window, cx);
                            this.settings.update(cx, |s, cx| s.focus_key(window, cx));
                            cx.notify();
                        })),
                ));
            }
            list = list.child(start.test_support());
        }
        let pane = cx.entity().downgrade();
        let bot_name: SharedString = bot
            .as_ref()
            .map_or("AI bot".into(), |b| b.name.clone().into());
        let talking = self.talk.clone();
        if let Some((cli, id)) = &talking {
            list = list.child(self.render_talk_view(cli, id, &bot_name, &pane, cx));
        } else {
            list = list.children(rows);
        }
        if talking.is_none()
            && session
                .streaming
                .as_ref()
                .is_some_and(|t| !t.trim().is_empty())
        {
            list = list.child(self.streaming.clone());
            list = list.children(held);
        }
        if busy
            && !session.own_command
            && session.pending.is_none()
            && session.auto_running().is_none()
        {
            list = list.child(
                row()
                    .id("ai-working")
                    .gap_3()
                    .items_center()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .px_1()
                    .py_1()
                    .child(match &bot {
                        Some(bot) => {
                            crate::bot_look::avatar("ai-working-bot", bot, px(24.), true, cx)
                        }
                        None => Spinner::new().into_any_element(),
                    })
                    .child(
                        div()
                            .id("ai-working-text")
                            .min_w_0()
                            .child(crate::shimmer::shimmer(session.status_line(), cx))
                            .test_support(),
                    )
                    .when_some(
                        session.busy_since.and_then(|since| {
                            malakt_core::view::chat_elapsed_label(malakt_core::now_ms() - since)
                        }),
                        |d, elapsed| {
                            d.child(
                                div()
                                    .id("ai-working-time")
                                    .flex_none()
                                    .mono_font(cx)
                                    .child(elapsed)
                                    .test_support(),
                            )
                        },
                    )
                    .test_support(),
            );
        }

        let pending = session.pending.as_ref().map(|pending| {
            col()
                .id("ai-confirm")
                .flex_none()
                .gap_2()
                .m_3()
                .p_3()
                .rounded(feel::md())
                .border_1()
                .border_color(theme.primary)
                .bg(theme.background)
                .elevate(Elevation::Mid, cx)
                .child(div().text_sm().child(pending.text.clone()))
                .child(
                    row()
                        .gap_2()
                        .flex_wrap()
                        .child(feel::gloss(
                            button("ai-allow")
                                .label(say!("許可"))
                                .primary()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.session
                                        .update(cx, |s, cx| s.answer(Decision::Allow, cx));
                                })),
                        ))
                        .child(feel::gloss(
                            button("ai-allow-always")
                                .label(say!("このチャットでは常に許可"))
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.session
                                        .update(cx, |s, cx| s.answer(Decision::AllowAlways, cx));
                                })),
                        ))
                        .child(feel::gloss(
                            button("ai-deny")
                                .label(say!("拒否"))
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.session
                                        .update(cx, |s, cx| s.answer(Decision::Deny, cx));
                                })),
                        )),
                )
                .test_support()
        });
        let error = session.error.clone().or(bot_error);
        let tray = self.render_tray(cx);
        let pane = cx.entity().downgrade();
        let attached = self.session.read(cx).attached.clone();
        let files = self.session.read(cx).files.clone();
        let files_loading = self.session.read(cx).files_loading();
        let unsent = self
            .session
            .read(cx)
            .send_blocked(&self.input.read(cx).value(), cx);
        let attached_ws: Vec<(String, SharedString, Option<String>, Option<String>)> = {
            let store = &self.db.read(cx).store;
            self.session
                .read(cx)
                .attached_workspaces
                .iter()
                .map(|(id, name)| match store.workspace(id) {
                    Ok(ws) => (id.clone(), name.clone(), ws.icon, ws.color),
                    Err(_) => (id.clone(), name.clone(), None, None),
                })
                .collect()
        };
        let attached_comments = self.session.read(cx).attached_comments.clone();
        let dropping = self.drop_over;

        let shown_bot = (!self.settings_open && self.side.is_none())
            .then(|| self.session.read(cx).current_bot(cx).ok())
            .flatten();
        let backdrop = shown_bot
            .as_ref()
            .and_then(|bot| crate::backdrop::layer(bot, viewport, cx))
            .map(|layer| {
                div()
                    .id("ai-backdrop")
                    .absolute()
                    .inset_0()
                    .text_halo(transparent_black())
                    .text_ink(TextInk::none())
                    .child(layer)
                    .test_support()
            });
        let shown_bot = shown_bot.filter(|_| backdrop.is_some());
        let halo = shown_bot
            .as_ref()
            .and_then(|bot| crate::backdrop::halo(bot, cx));
        let ink = shown_bot.and_then(|bot| crate::backdrop::ink(&bot, cx));
        let body = col()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .when_some(halo, |d, halo| d.text_halo(halo))
            .when_some(ink, |d, ink| d.text_ink(ink))
            .children(backdrop)
            .when(self.settings_open, |d| d.child(self.render_settings(cx)))
            .when_some(self.side.filter(|_| !self.settings_open), |d, side| {
                d.child(match side {
                    Side::Runs => self.render_runs(cx),
                })
            })
            .when_some(error, |d, error| {
                d.child(
                    div()
                        .id("ai-settings-error")
                        .flex_none()
                        .px_3()
                        .py_1()
                        .bg(theme.danger)
                        .text_color(theme.danger_foreground)
                        .text_xs()
                        .child(error)
                        .test_support(),
                )
            })
            .child(
                div()
                    .relative()
                    .when(self.settings_open || self.side.is_some(), |d| d.hidden())
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("ai-messages")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.chat_scroll)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                                    this.leave_input_for_chat(window, cx)
                                }),
                            )
                            .child(list)
                            .test_support(),
                    )
                    .child(self.chat_bar.clone())
                    .children(self.to_bottom_button(cx)),
            )
            .children(pending)
            .child(
                div()
                    .flex_none()
                    .when(self.settings_open || self.side.is_some(), |d| d.hidden())
                    .px_3()
                    .pb_3()
                    .pt_1()
                    .children(tray)
                    .children(self.tutorial_bubble(cx))
                    .child(
                        col()
                            .id("ai-composer")
                            .rounded(COMPOSER)
                            .border_1()
                            .border_color(theme.input)
                            .bg(theme.secondary)
                            .when(tutorial == Some(Step::Send), |d| {
                                d.border_2().border_color(theme.primary)
                            })
                            .when(dropping, |d| {
                                d.border_color(theme.primary)
                                    .bg(theme.primary.opacity(0.15))
                            })
                            .elevate(Elevation::Mid, cx)
                            .p_1()
                            .gap_1()
                            .drag_over::<ExternalPaths>(|style, _, _, cx| {
                                style
                                    .border_color(cx.theme().primary)
                                    .bg(cx.theme().primary.opacity(0.15))
                            })
                            .when(!calls.is_empty(), |d| {
                                let active = self.call_active.min(calls.len() - 1);
                                let list = col()
                                    .id("ai-calls")
                                    .max_h(px(192.))
                                    .overflow_y_scroll()
                                    .track_scroll(&self.calls_scroll)
                                    .children(calls.into_iter().enumerate().map(
                                        |(ix, (name, about))| {
                                            let on = ix == active;
                                            row()
                                                .id(("ai-call", ix))
                                                .flex_none()
                                                .gap_2()
                                                .px_2()
                                                .py_1()
                                                .items_center()
                                                .rounded(feel::md())
                                                .text_sm()
                                                .when(on, |d| d.bg(theme.accent))
                                                .hover(|d| d.bg(theme.accent))
                                                .child(
                                                    div()
                                                        .max_w(relative(0.6))
                                                        .truncate()
                                                        .child(format!("/{name}")),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_xs()
                                                        .text_color(theme.muted_foreground)
                                                        .child(about),
                                                )
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.call_skill(&name, window, cx)
                                                    },
                                                ))
                                                .test_support()
                                        },
                                    ))
                                    .test_support();
                                d.child(
                                    div()
                                        .relative()
                                        .child(list)
                                        .child(scroll::bar("ai-calls", &self.calls_scroll)),
                                )
                            })
                            .when(
                                !attached.is_empty()
                                    || !attached_ws.is_empty()
                                    || !attached_comments.is_empty()
                                    || !files.is_empty(),
                                |d| {
                                    d.child(
                                        row()
                                            .gap_1()
                                            .flex_wrap()
                                            .px_1()
                                            .pt_1()
                                            .children(attached.iter().enumerate().map(
                                                |(ix, (id, title))| {
                                                    let id = id.clone();
                                                    row()
                                                        .id(("ai-attached", ix))
                                                        .max_w_full()
                                                        .gap_1()
                                                        .pl_2()
                                                        .pr_0p5()
                                                        .h_6()
                                                        .items_center()
                                                        .rounded(feel::md())
                                                        .bg(theme.secondary)
                                                        .text_xs()
                                                        .child(
                                                            app_icon("list-todo")
                                                                .size_3()
                                                                .flex_none(),
                                                        )
                                                        .child(
                                                            div()
                                                                .min_w_0()
                                                                .truncate()
                                                                .child(title.clone()),
                                                        )
                                                        .child(
                                                            remove_x(
                                                                ("ai-attached-remove", ix),
                                                                say!("タスクを外す"),
                                                                cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.session.update(
                                                                            cx,
                                                                            |s, cx| {
                                                                                s.detach_task(
                                                                                    &id, cx,
                                                                                )
                                                                            },
                                                                        );
                                                                    },
                                                                ),
                                                                cx,
                                                            )
                                                            .test_support(),
                                                        )
                                                        .test_support()
                                                },
                                            ))
                                            .children(attached_ws.iter().enumerate().map(
                                                |(ix, (id, name, icon, color))| {
                                                    let id = id.clone();
                                                    row()
                                                        .id(("ai-attached-ws", ix))
                                                        .max_w_full()
                                                        .gap_1()
                                                        .pl_2()
                                                        .pr_0p5()
                                                        .h_6()
                                                        .items_center()
                                                        .rounded(feel::md())
                                                        .bg(theme.secondary)
                                                        .text_xs()
                                                        .child(workspace_icon(
                                                            icon.as_deref(),
                                                            color.as_deref(),
                                                            px(12.),
                                                            cx,
                                                        ))
                                                        .child(
                                                            div()
                                                                .min_w_0()
                                                                .truncate()
                                                                .child(name.clone()),
                                                        )
                                                        .child(
                                                            remove_x(
                                                                ("ai-attached-ws-remove", ix),
                                                                say!("ワークスペースを外す"),
                                                                cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.session.update(
                                                                            cx,
                                                                            |s, cx| {
                                                                                s.detach_workspace(
                                                                                    &id, cx,
                                                                                )
                                                                            },
                                                                        );
                                                                    },
                                                                ),
                                                                cx,
                                                            )
                                                            .test_support(),
                                                        )
                                                        .test_support()
                                                },
                                            ))
                                            .children(attached_comments.iter().enumerate().map(
                                                |(ix, (id, name))| {
                                                    let id = id.clone();
                                                    row()
                                                        .id(("ai-attached-comment", ix))
                                                        .max_w_full()
                                                        .gap_1()
                                                        .pl_2()
                                                        .pr_0p5()
                                                        .h_6()
                                                        .items_center()
                                                        .rounded(feel::md())
                                                        .bg(theme.secondary)
                                                        .text_xs()
                                                        .child(
                                                            app_icon("message-square")
                                                                .size_3()
                                                                .flex_none(),
                                                        )
                                                        .child(
                                                            div()
                                                                .min_w_0()
                                                                .truncate()
                                                                .child(name.clone()),
                                                        )
                                                        .child(
                                                            remove_x(
                                                                ("ai-attached-comment-remove", ix),
                                                                say!("コメントを外す"),
                                                                cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.session.update(
                                                                            cx,
                                                                            |s, cx| {
                                                                                s.detach_comment(
                                                                                    &id, cx,
                                                                                )
                                                                            },
                                                                        );
                                                                    },
                                                                ),
                                                                cx,
                                                            )
                                                            .test_support(),
                                                        )
                                                        .test_support()
                                                },
                                            ))
                                            .children(
                                                files
                                                    .iter()
                                                    .enumerate()
                                                    .map(|(ix, file)| file_chip(ix, file, cx)),
                                            ),
                                    )
                                },
                            )
                            .child(
                                row()
                                    .gap_1()
                                    .items_end()
                                    .child(
                                        div().child(feel::gloss(
                                            icon_button(
                                                "ai-attach-file",
                                                "plus",
                                                say!("ファイルを添える"),
                                            )
                                            .size(px(32.))
                                            .rounded_full()
                                            .on_click(
                                                cx.listener(|this, _, window, cx| {
                                                    this.pick_files(window, cx)
                                                }),
                                            ),
                                        )),
                                    )
                                    .child(
                                        div()
                                            .id("ai-input")
                                            .capture_action(cx.listener(
                                                |this, _: &MoveDown, window, cx| {
                                                    this.call_key("down", window, cx)
                                                },
                                            ))
                                            .capture_action(cx.listener(
                                                |this, action: &Enter, window, cx| {
                                                    if !action.secondary && !action.shift {
                                                        this.call_key("pick", window, cx)
                                                    }
                                                },
                                            ))
                                            .capture_action(cx.listener(
                                                |this, _: &IndentInline, window, cx| {
                                                    this.call_key("pick", window, cx)
                                                },
                                            ))
                                            .capture_action(cx.listener(
                                                |this, _: &Escape, window, cx| {
                                                    this.call_key("close", window, cx)
                                                },
                                            ))
                                            .capture_action(cx.listener(
                                                |this, _: &MoveUp, window, cx| {
                                                    this.call_key("up", window, cx);
                                                    if !this.input.read(cx).value().is_empty() {
                                                        return;
                                                    }
                                                    let last = this
                                                        .session
                                                        .read(cx)
                                                        .shown_items()
                                                        .iter()
                                                        .rposition(|i| matches!(i, Item::User(_)));
                                                    let last = last.filter(|ix| {
                                                        !this
                                                            .session
                                                            .read(cx)
                                                            .asked
                                                            .contains_key(ix)
                                                    });
                                                    if let Some(ix) = last {
                                                        this.start_edit(ix, window, cx);
                                                        cx.stop_propagation();
                                                    }
                                                },
                                            ))
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                Textarea::new(&self.input)
                                                    .appearance(false)
                                                    .on_paste({
                                                        let session = self.session.downgrade();
                                                        move |item, _, cx| {
                                                            paste_files(&session, item, cx)
                                                        }
                                                    }),
                                            )
                                            .test_support(),
                                    )
                                    .when(crate::dictation::available(), |d| {
                                        d.child(feel::gloss(
                                            icon_button("ai-dictate", "mic", say!("音声入力"))
                                                .size(px(32.))
                                                .rounded_full()
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.dictate(window, cx)
                                                })),
                                        ))
                                    })
                                    .when(busy && !typed, |d| {
                                        d.child(feel::gloss(
                                            icon_button(
                                                "ai-stop",
                                                "square",
                                                say!("停止（Ctrl+C）"),
                                            )
                                            .size(px(32.))
                                            .rounded_full()
                                            .danger_framed(cx)
                                            .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                                        ))
                                    })
                                    .when(!busy || typed, |d| {
                                        d.child(feel::gloss_when(
                                            unsent.is_none(),
                                            icon_button(
                                                "ai-send",
                                                "arrow-up",
                                                unsent.unwrap_or(say!("送信（Enter）")),
                                            )
                                            .size(px(32.))
                                            .rounded_full()
                                            .primary()
                                            .loading(files_loading)
                                            .disabled(unsent.is_some() && !files_loading)
                                            .on_click(
                                                cx.listener(|this, _, window, cx| {
                                                    this.submit(window, cx)
                                                }),
                                            ),
                                        ))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("ai-pills")
                            .pt_2p5()
                            .min_w_0()
                            .when(tutorial == Some(Step::Choose), |d| {
                                d.rounded(feel::md()).border_2().border_color(theme.primary)
                            })
                            .child(fit_row(px(28.), move |tight, room, cx| {
                                let pills = pane
                                    .update(cx, |this, cx| this.render_pills(tight, cx))
                                    .unwrap_or_default();
                                row()
                                    .gap_0p5()
                                    .when(tight == Tight::Cut, |d| d.w(room))
                                    .children(pills)
                                    .into_any_element()
                            }))
                            .test_support(),
                    ),
            );
        let threaded = self.session.read(cx).thread.clone();
        let root = threaded.as_ref().and_then(|of| {
            let host = self.branch_host.as_ref()?.upgrade()?;
            let at = ai::shared(cx).read(cx).seated(of, cx).at;
            let text = match host.read(cx).session.read(cx).items.get(at)? {
                Item::User(text) | Item::Assistant(text) => text.clone(),
                _ => return None,
            };
            let repeated = self
                .session
                .read(cx)
                .items
                .iter()
                .find_map(|item| match item {
                    Item::User(first) => Some(*first == text),
                    _ => None,
                })
                .unwrap_or(false);
            if repeated {
                return None;
            }
            Some(
                div()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .id("ai-thread-root")
                            .px_3()
                            .py_2()
                            .rounded(feel::lg())
                            .border_1()
                            .border_color(theme.border)
                            .text_sm()
                            .line_clamp(4)
                            .child(text)
                            .test_support(),
                    ),
            )
        });
        let branch_layer = self.branch.clone().map(|panel| {
            let open = self.branch_open;
            let at = move |t: f32| if open { t } else { 1. - t };
            let key = self.branch_turns;
            let shade = div()
                .id("ai-thread-shade")
                .absolute()
                .inset_0()
                .bg(gpui_kit::black().opacity(0.3))
                .occlude()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_branch(window, cx);
                }))
                .test_support();
            let sheet = div()
                .id("ai-thread-panel")
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(relative(0.86))
                .bg(theme.background)
                .border_l_1()
                .border_color(theme.border)
                .elevate(Elevation::High, cx)
                .occlude()
                .child(panel)
                .test_support();
            let over = div().absolute().inset_0().overflow_hidden();
            if !self.motion(cx) {
                return over.child(shade).child(sheet);
            }
            over.child(shade.with_animation(
                ("ai-thread-shade", key),
                chats_motion(),
                move |d, t| d.opacity(at(t)),
            ))
            .child(sheet.with_animation(
                ("ai-thread-slide", key),
                chats_motion(),
                move |d, t| d.right(relative(-0.86 * (1. - at(t)))),
            ))
        });
        let plain = !self.settings_open
            && self.side.is_none()
            && mode != PaneMode::Threads
            && threaded.is_none();
        let column_on = plain && self.chats_column(cx);
        let motion = self.motion(cx);
        let column = (plain && self.chats_fit && (column_on || (motion && self.column_turns > 0)))
            .then(|| {
                let (from, to) = if column_on {
                    (0., CHATS_WIDTH)
                } else {
                    (CHATS_WIDTH, 0.)
                };
                let side = div()
                    .flex_none()
                    .h_full()
                    .overflow_hidden()
                    .w(px(to))
                    .child(
                        col()
                            .id("ai-chats-column")
                            .flex_none()
                            .w(px(CHATS_WIDTH))
                            .h_full()
                            .border_r_1()
                            .border_color(theme.border)
                            .child(self.render_chats(cx))
                            .test_support(),
                    );
                if self.column_turns == 0 || !motion {
                    return side.into_any_element();
                }
                side.with_animation(
                    ("ai-chats-turn", self.column_turns),
                    chats_motion(),
                    move |d, t| d.w(px(from + (to - from) * t)),
                )
                .into_any_element()
            });
        let drawer =
            (plain && !self.chats_fit && (self.chats_drawer || self.chats_closing)).then(|| {
                let open = self.chats_drawer;
                let at = move |t: f32| if open { t } else { 1. - t };
                let key = self.chats_turns;
                let shade = div()
                    .id("ai-chats-shade")
                    .absolute()
                    .inset_0()
                    .bg(gpui_kit::black().opacity(0.3))
                    .occlude()
                    .on_click(cx.listener(|this, _, window, cx| this.close_chats(window, cx)))
                    .test_support();
                let panel =
                    col()
                        .id("ai-chats-drawer")
                        .key_context("AiChats")
                        .track_focus(&self.chats_focus)
                        .on_action(cx.listener(|this, _: &CloseChats, window, cx| {
                            this.close_chats(window, cx)
                        }))
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(px(CHATS_WIDTH))
                        .max_w(relative(0.86))
                        .bg(theme.background)
                        .border_r_1()
                        .border_color(theme.border)
                        .elevate(Elevation::High, cx)
                        .occlude()
                        .child(self.render_chats(cx))
                        .test_support();
                let over = div().absolute().inset_0().overflow_hidden();
                if !motion {
                    return over.child(shade).child(panel);
                }
                over.child(shade.with_animation(
                    ("ai-chats-shade", key),
                    chats_motion(),
                    move |d, t| d.opacity(at(t)),
                ))
                .child(panel.with_animation(
                    ("ai-chats-slide", key),
                    chats_motion(),
                    move |d, t| d.left(px(-CHATS_WIDTH * (1. - at(t)))),
                ))
            });
        col()
            .id("ai-chat")
            .key_context("AiChat")
            .on_action(cx.listener(|this, _: &crate::Dismiss, window, cx| {
                if !this.dismiss_here(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(
                cx.listener(|this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                    if !this.dismiss_here(window, cx) {
                        cx.propagate();
                    }
                }),
            )
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                let paths = paths.paths().to_vec();
                this.session.update(cx, |s, cx| s.attach_paths(paths, cx));
            }))
            .on_drop(cx.listener(|this, text: &ExternalText, window, cx| {
                this.drop_text(text.text(), window, cx);
            }))
            .on_action(cx.listener(|this, _: &StopAi, window, cx| {
                if cfg!(not(target_os = "macos")) && copy_chat_selection(window, cx) {
                    return;
                }
                this.stop(cx)
            }))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(header)
            .children(root)
            .child(
                row()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .children(column)
                    .child(body)
                    .children(drawer)
                    .children(branch_layer),
            )
            .test_support()
            .track_focus(&self.focus)
            .into_any_element()
    }

    pub fn window_panes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MainView> {
        if let Some(panes) = &self.panes {
            return panes.clone();
        }
        let panes = cx.new(|cx| {
            let mut view = MainView::new(window, cx);
            view.embedded = true;
            view.bots_window = true;
            view.reload(cx);
            view
        });
        let mut shown = panes.read(cx).shown_outside(cx);
        self._subscriptions
            .push(cx.observe(&panes, move |this, panes, cx| {
                let now = panes.read(cx).shown_outside(cx);
                if now != shown {
                    shown = now;
                    this.remember_panes(&panes, cx);
                    cx.notify()
                }
            }));
        self.panes = Some(panes.clone());
        panes
    }

    fn remember_panes(&mut self, panes: &Entity<MainView>, cx: &mut Context<Self>) {
        let now = {
            let p = panes.read(cx);
            (p.layout.panes().len() > 1)
                .then(|| {
                    let mut state = p.session_state(cx);
                    let chats = &ai::shared(cx).read(cx).chats;
                    for (_, pane) in &mut state.panes {
                        pane.bot_chat
                            .take_if(|id| !chats.iter().any(|c| c.id == *id));
                    }
                    serde_json::to_string(&state).ok()
                })
                .flatten()
        };
        let changed = self.session.update(cx, |s, cx| {
            let changed = s.window_panes != now;
            s.set_window_panes(now, cx);
            changed
        });
        if changed {
            crate::session::save_soon(cx);
        }
    }

    pub fn panes(&self) -> Option<Entity<MainView>> {
        self.panes.clone()
    }

    fn restore_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.session.read(cx).window_panes.clone();
        let Some(state) = saved
            .as_deref()
            .and_then(|json| serde_json::from_str::<crate::session::WindowState>(json).ok())
        else {
            return;
        };
        let panes = self.window_panes(window, cx);
        panes.update(cx, |p, cx| {
            p.restore_session(&state, window, cx);
            cx.notify();
        });
        cx.notify();
    }

    pub fn window_label(&self, cx: &App) -> Option<SharedString> {
        match self.mode {
            PaneMode::ShellWindow => Some(term::shared(cx).read(cx).active_label(cx)),
            PaneMode::ChatWindow => Some("bots".into()),
            PaneMode::Threads => Some(tell(THREADS_TITLE).into()),
            PaneMode::Docked | PaneMode::Pane | PaneMode::ShellPane => None,
        }
    }

    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.hosted {
            return None;
        }
        let title = self.window_label(cx)?;
        #[cfg(target_os = "linux")]
        if !matches!(window.window_decorations(), Decorations::Client { .. }) {
            return None;
        }
        let theme = cx.theme().clone();
        let bar = row()
            .flex_none()
            .h(TITLE_BAR_HEIGHT)
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            .grip(cx)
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
                        this.bar_pressed = true;
                        cx.notify();
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| this.bar_pressed = false),
                )
                .on_mouse_move(cx.listener(
                    |this, event: &MouseMoveEvent, window, _| {
                        if !this.bar_pressed {
                            return;
                        }
                        this.bar_pressed = false;
                        if event.pressed_button == Some(MouseButton::Left) {
                            window.start_window_move();
                        }
                    },
                ))
            });
        Some(
            bar.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl_3()
                    .when(cfg!(target_os = "macos"), |d| d.pl(px(84.)))
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(title),
            )
            .child(
                row()
                    .occlude()
                    .children(crate::on_top::pin(
                        gpui_kit::component::Size::XSmall,
                        window,
                        cx,
                    ))
                    .children(crate::render::window_controls(
                        TITLE_BAR_HEIGHT,
                        false,
                        window,
                        cx,
                    )),
            )
            .debug_selector(|| "window-header".into())
            .right_menu({
                let main = self.main.clone();
                let panes = self.panes.as_ref().map(|p| p.downgrade());
                move |menu, window, cx| {
                    crate::render::window_menu(menu, main.clone(), panes.clone(), window, cx)
                }
            })
            .into_any_element(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_window(
        &mut self,
        base: Div,
        body: Div,
        own_drop: Option<AnyElement>,
        title_bar: Option<AnyElement>,
        keys_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = match self.panes.clone() {
            Some(panes) => {
                let top = if self.hosted {
                    crate::render::HEADER_HEIGHT
                } else if title_bar.is_some() {
                    TITLE_BAR_HEIGHT
                } else {
                    px(0.)
                };
                let view = window.viewport_size();
                let area = Bounds::new(
                    point(px(0.), top),
                    size(view.width, (view.height - top).max(px(0.))),
                );
                let split = panes.read(cx).layout.panes().len() > 1;
                let own = if split {
                    crate::render::bot_pane_frame(cx)
                } else {
                    div().size_full()
                };
                let own = own
                    .flex()
                    .flex_col()
                    .relative()
                    .child(body)
                    .children(own_drop)
                    .into_any_element();
                let host = cx.entity_id();
                let (inner, overlay) = panes.update(cx, |p, cx| {
                    if !p.parts.begin_in(host, window, cx) {
                        p.forget_pane_drops(cx);
                    }
                    p.watch_children(cx);
                    (p.render_panes(own, area, cx), p.render_pane_overlay(cx))
                });
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(inner)
                    .children(overlay)
                    .into_any_element()
            }
            None => body.into_any_element(),
        };
        let (prefix, dragging) = self.panes.as_ref().map_or((false, false), |p| {
            let p = p.read(cx);
            (p.pane_prefix || p.pane_resize, p.border_drag.is_some())
        });
        base.size_full()
            .flex_col()
            .key_context("AiWindow")
            .on_action(cx.listener(|this, _: &crate::PanePrefix, window, cx| {
                let panes = this.window_panes(window, cx);
                let zoomed_away = {
                    let p = panes.read(cx);
                    p.layout.zoomed() && !p.own_is_chat(p.layout.focus())
                };
                let holder = if zoomed_away {
                    this.prefix_focus.clone()
                } else if this.is_term() {
                    this.shell_focus.clone()
                } else {
                    this.focus.clone()
                };
                panes.update(cx, |p, cx| p.start_pane_prefix(holder, window, cx));
            }))
            .on_action(cx.listener(|this, _: &crate::ClosePane, window, cx| {
                if let Some(panes) = this.panes.clone() {
                    panes.update(cx, |p, cx| p.close_pane(p.layout.focus(), window, cx));
                }
            }))
            .when(prefix, |d| {
                d.track_focus(&self.prefix_focus)
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        let Some(panes) = this.panes.clone() else {
                            return;
                        };
                        let before = panes.read(cx).layout.focus();
                        if panes.update(cx, |p, cx| p.pane_key(&event.keystroke, window, cx)) {
                            let now = panes.read(cx);
                            let at = now.layout.focus();
                            if at != before && now.pane_pick.is_none() && now.own_is_chat(at) {
                                this.focus_input(window, cx);
                            }
                            crate::caret::cancel(cx);
                            cx.stop_propagation();
                        }
                    }))
            })
            .when(dragging, |d| {
                d.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    if let Some(panes) = &this.panes {
                        panes.update(cx, |p, cx| p.drag_pane_border(event.position, cx));
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if let Some(panes) = &this.panes {
                            panes.update(cx, |p, cx| {
                                p.border_drag = None;
                                cx.notify();
                            });
                        }
                    }),
                )
            })
            .children(title_bar)
            .child(body)
            .children(crate::keys_help::overlay(window, cx))
            .children(crate::image_view::overlay(window, cx))
            .when(!self.hosted, |d| {
                d.child(crate::browser::frame_end(keys_open, window, cx))
            })
            .into_any_element()
    }

    fn render_shell(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
        let running = session.command_running() || session.agents_running();
        let prompt: SharedString = term::ai_shell(cx)
            .prompt(&short_path(&session.cwd_label()))
            .into();
        let count = self.shell_rows.len();
        let detached = self.mode == PaneMode::ShellWindow;
        let in_pane = self.mode == PaneMode::ShellPane;
        let in_bot_pane = self.mode == PaneMode::Pane;
        let pane = cx.entity();
        let caret_of = self.shell_input.clone();
        term::shared(cx).update(cx, |terms, _| terms.settle_active());
        let (on_ai, on_term) = {
            let terms = term::shared(cx).read(cx);
            (terms.active.is_none(), terms.active_tab().is_some())
        };
        let term_error = term::shared(cx).read(cx).error.clone();
        let beside = term::shared(cx).read(cx).tabs_beside;

        let header = row()
            .flex_none()
            .h_12()
            .pl_3()
            .pr_2()
            .gap_0p5()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            .when(!beside, |d| {
                d.child(self.render_term_tabs(false, Vec::new(), cx))
            });
        let mut actions: Vec<AnyElement> = Vec::new();
        if running && on_ai {
            actions.push(
                feel::gloss(
                    icon_button("ai-shell-kill", "square", say!("強制終了（Ctrl+C）"))
                        .danger_framed(cx)
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                )
                .into_any_element(),
            );
        }
        if on_ai || !in_pane {
            actions.push({
                let view = pane.downgrade();
                let (copied, wide) = (self.copied, self.shell_wide);
                let (sizable, hideable) =
                    (!detached && !in_pane && !in_bot_pane, !detached && !in_pane);
                icon_button("ai-shell-more", "ellipsis", say!("メニュー"))
                    .pop_menu_at(Anchor::TopRight, move |mut menu, _, _| {
                        let item = |label: &'static str,
                                        icon: &'static str,
                                        run: fn(&mut AiPane, &mut Window, &mut Context<AiPane>)| {
                                let view = view.clone();
                                PopupMenuItem::new(label).icon(app_icon(icon)).on_click(
                                    move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| run(this, window, cx));
                                    },
                                )
                            };
                        if on_ai {
                            menu = menu
                                .item(item(
                                    say!("すべてコピー"),
                                    if copied { "check" } else { "copy" },
                                    |this, _, cx| this.copy_shell(cx),
                                ))
                                .item(item(
                                    say!("クリア（Ctrl+L）"),
                                    "eraser",
                                    |this, _, cx| {
                                        this.session.update(cx, |s, cx| s.clear_shell(cx));
                                    },
                                ));
                        }
                        if sizable {
                            menu = menu
                                .item(item(
                                    if wide {
                                        say!("元の大きさに戻す")
                                    } else {
                                        say!("チャットの場所まで広げる")
                                    },
                                    if wide { "minimize-2" } else { "maximize-2" },
                                    |this, _, cx| {
                                        this.shell_wide = !this.shell_wide;
                                        cx.notify();
                                    },
                                ))
                                .item(item(
                                    say!("別ウィンドウで開く"),
                                    "picture-in-picture-2",
                                    |this, _, cx| this.detach(PaneMode::ShellWindow, cx),
                                ));
                        }
                        if hideable {
                            menu = menu.separator().item(item(
                                say!("パネルを隠す"),
                                "chevron-down",
                                |this, _, cx| this.close_shell(cx),
                            ));
                        }
                        if detached {
                            menu = menu.item(item(
                                say!("チャットの横に戻す"),
                                "panel-right",
                                |this, window, _| {
                                    this.dock_back = true;
                                    window.remove_window();
                                },
                            ));
                        }
                        menu
                    })
                    .into_any_element()
            });
        }
        let (header, column) = if beside {
            (None, Some(self.render_term_tabs(true, actions, cx)))
        } else {
            (Some(header.children(actions)), None)
        };

        let lines = uniform_list(
            "ai-shell-lines",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                let session = this.session.read(cx);
                range
                    .filter_map(|ix| {
                        let (number, range) = this.shell_rows.get(ix)?;
                        let line = session
                            .shell
                            .get(number.checked_sub(session.shell_dropped)?)?;
                        Some((ix, number, line, range))
                    })
                    .map(|(ix, number, line, range)| {
                        let base = match line.kind {
                            LineKind::Command => rgb(0xffffff),
                            LineKind::Out => rgb(TERM_FG),
                            LineKind::Err => rgb(0xff7b72),
                            LineKind::Info => rgb(TERM_DIM),
                        };
                        let mut highlights = Vec::new();
                        if line.kind == LineKind::Command && range.start == 0 {
                            let end = mark_end(&line.text).min(range.end);
                            if end > 0 {
                                highlights
                                    .push((0..end, HighlightStyle::color(rgb(TERM_PROMPT).into())));
                            }
                        }
                        for (span, color) in &line.spans {
                            let start = span.start.max(range.start);
                            let end = span.end.min(range.end);
                            if start < end {
                                highlights.push((
                                    start - range.start..end - range.start,
                                    HighlightStyle::color(term_color(*color)),
                                ));
                            }
                        }
                        let picked = this.shell_sel.filter(|(a, b)| a != b).and_then(|sel| {
                            let (from, to) = ordered(sel);
                            if number < from.line || number > to.line {
                                return None;
                            }
                            let start = if number == from.line { from.byte } else { 0 };
                            let end = if number == to.line {
                                to.byte
                            } else {
                                line.text.len()
                            };
                            let start = start.max(range.start);
                            let end = end.min(range.end);
                            (start < end).then(|| start - range.start..end - range.start)
                        });
                        let highlights = match picked {
                            Some(picked) => combine_highlights(
                                highlights,
                                [(
                                    picked,
                                    HighlightStyle {
                                        background_color: Some(rgb(TERM_SELECTION).into()),
                                        ..Default::default()
                                    },
                                )],
                            )
                            .collect(),
                            None => highlights,
                        };
                        let text = SharedString::from(line.text[range].to_owned());
                        div()
                            .id(("ai-shell-line", ix))
                            .w_full()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                    this.shell_press(ix, e.position.x, cx);
                                    window.focus(&this.shell_focus, cx);
                                }),
                            )
                            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                                if e.pressed_button == Some(MouseButton::Left) {
                                    this.shell_drag(ix, e.position.x, cx)
                                }
                            }))
                            .h(shell_row(cx))
                            .px(TERM_PAD)
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .text_color(base)
                            .child(StyledText::new(text).with_highlights(highlights))
                            .test_support()
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.shell_scroll)
        .size_full();
        let lines = div()
            .relative()
            .h(shell_row(cx) * count as f32)
            .flex_shrink(1.)
            .min_h_0()
            .child(scroll::area("ai-shell", &self.shell_scroll, lines))
            .child(scroll::bar_on_dark("ai-shell", &self.shell_scroll));

        col()
            .id("ai-shell")
            .key_context("AiShell")
            .on_action(cx.listener(|this, _: &StopAi, _, cx| {
                if !this.copy_selection(cx) {
                    this.stop(cx);
                }
            }))
            .on_action(|_: &shell_keys::NextTab, _, cx| {
                term::shared(cx).update(cx, |terms, cx| terms.step_tab(true, cx))
            })
            .on_action(|_: &shell_keys::PreviousTab, _, cx| {
                term::shared(cx).update(cx, |terms, cx| terms.step_tab(false, cx))
            })
            .on_action(|tab: &shell_keys::SelectTab, _, cx| {
                term::shared(cx).update(cx, |terms, cx| terms.select_tab(tab.0, cx))
            })
            .on_action(|_: &shell_keys::CloseTab, _, cx| {
                term::shared(cx).update(cx, |terms, cx| terms.close_active(cx))
            })
            .on_action(|_: &shell_keys::NewTerminal, _, cx| {
                term::shared(cx).update(cx, |terms, cx| {
                    terms.open(None, None, cx);
                })
            })
            .on_action(cx.listener(|this, _: &ClearShell, _, cx| {
                this.session.update(cx, |s, cx| s.clear_shell(cx));
            }))
            .capture_action(cx.listener(|this, _: &CopyText, window, cx| {
                if this.copy_selection(cx) {
                    cx.stop_propagation();
                } else if TextSelection::has_selection(window, cx) {
                } else if this.session.read(cx).command_running()
                    || this.session.read(cx).agents_running()
                {
                    this.stop(cx);
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let m = &e.keystroke.modifiers;
                if e.keystroke.key == "c" && (m.control || m.platform) && this.copy_selection(cx) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if std::mem::take(&mut this.shell_dragging) {
                        this.shell_input.update(cx, |s, cx| s.focus(window, cx));
                    }
                }),
            )
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                this.history_step(true, window, cx);
                crate::caret::cancel(cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                this.history_step(false, window, cx);
                crate::caret::cancel(cx);
                cx.stop_propagation();
            }))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .children(header)
            .map(|d| {
                let body = col().flex_1().min_w_0().min_h_0();
                let body = body
                    .when_some(term_error, |d, error| {
                        d.child(
                            div().flex_none().child(
                                row()
                                    .id("term-error")
                                    .flex_none()
                                    .px_3()
                                    .py_1()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(theme.danger)
                                    .child(div().flex_1().min_w_0().child(error.clone()))
                                    .child(feel::gloss(
                                        button("term-error-copy")
                                            .icon(app_icon("copy"))
                                            .tooltip(say!("コピー"))
                                            .ghost()
                                            .xsmall()
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    error.to_string(),
                                                ))
                                            }),
                                    ))
                                    .child(feel::gloss(
                                        button("term-error-close")
                                            .icon(app_icon("x"))
                                            .tooltip(say!("閉じる"))
                                            .ghost()
                                            .xsmall()
                                            .on_click(|_, _, cx| {
                                                term::shared(cx)
                                                    .update(cx, |terms, cx| terms.clear_line(cx))
                                            }),
                                    ))
                                    .test_support(),
                            ),
                        )
                    })
                    .when(on_term, |d| d.child(self.term.clone()))
                    .when(!on_ai && !on_term, |d| d.child(self.browser.clone()))
                    .when(on_ai, |d| {
                        d.child(
                            col()
                                .id("ai-shell-screen")
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .py_2()
                                .bg(rgb(TERM_BG))
                                .text_color(rgb(TERM_FG))
                                .mono_font(cx)
                                .text_size(term_font(cx))
                                .cursor_text()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.shell_input.update(cx, |s, cx| s.focus(window, cx));
                                }))
                                .child(
                                    canvas(
                                        move |bounds, window, cx| {
                                            pane.update(cx, |this, cx| {
                                                this.shell_left = bounds.left();
                                                this.set_shell_width(bounds.size.width, window, cx)
                                            });
                                            term::measure_place(bounds.size, window, cx);
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .size_full(),
                                )
                                .child(lines)
                                .child(
                                    row()
                                        .flex_none()
                                        .h(px(28.))
                                        .px(TERM_PAD)
                                        .gap_2()
                                        .child(
                                            div()
                                                .id("ai-shell-prompt")
                                                .flex_none()
                                                .text_color(rgb(if running {
                                                    TERM_DIM
                                                } else {
                                                    TERM_PROMPT
                                                }))
                                                .child(prompt)
                                                .test_support(),
                                        )
                                        .child(
                                            div()
                                                .id("ai-shell-input")
                                                .flex_1()
                                                .min_w_0()
                                                .child(
                                                    Input::new(&self.shell_input)
                                                        .aria_label(say!("コマンド"))
                                                        .appearance(false)
                                                        .text_color(rgb(TERM_FG)),
                                                )
                                                .test_support(),
                                        ),
                                )
                                .child(
                                    canvas(
                                        |_, _, _| {},
                                        move |_, _, window, cx| {
                                            let state = caret_of.read(cx);
                                            if !state.focus_handle(cx).is_focused(window) {
                                                return;
                                            }
                                            if let Some(caret) = state.prepaint_caret_geometry() {
                                                let at = caret.cursor_bounds();
                                                window.paint_quad(fill(
                                                    Bounds::new(
                                                        at.origin,
                                                        size(px(2.), at.size.height),
                                                    ),
                                                    rgb(TERM_FG),
                                                ));
                                            }
                                        },
                                    )
                                    .absolute()
                                    .size_full(),
                                ),
                        )
                    });
                match column {
                    Some(column) => d.child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_1()
                            .min_h_0()
                            .child(column)
                            .child(body),
                    ),
                    None => d.child(body),
                }
            })
            .test_support()
            .track_focus(&self.shell_focus)
            .into_any_element()
    }

    fn render_term_tabs(
        &self,
        beside: bool,
        actions: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme().clone();
        let shared = term::shared(cx);
        let terms = shared.read(cx);
        let active = terms.active;
        let on_term = terms.active_tab().is_some();
        let area = self.tab_area.get();
        let count = terms
            .order()
            .into_iter()
            .filter(|id| terms.tab(*id).is_some() || terms.page(*id).is_some())
            .count();
        let shown = count + usize::from(terms.ai_visible());
        let shrunk = !beside && area > px(0.) && area < px(TAB_FULL) * shown as f32;
        let folded: usize = terms
            .groups
            .iter()
            .filter(|group| group.collapsed)
            .map(|group| terms.group_shown(group.id).len())
            .sum();
        let others = shown.saturating_sub(folded + 1).max(1) as f32;
        let groups = terms.groups.len();
        let ai_shown = usize::from(terms.ai_visible());
        let gaps =
            theme.font_size * 0.25 * (count - folded.min(count) + groups).saturating_sub(1) as f32
                + theme.font_size * 0.375 * (1 + ai_shown) as f32;
        let taken = px(TAB_GRIP + 1.) + gaps + px((TAB_CHIP + TAB_GROUP_EDGE) * groups as f32);
        let selected = selected_tab_width(area, taken, others);
        let share = (area - selected - taken) / others;
        let named = share >= px(TAB_NAMED);
        let closable = !beside && (!shrunk || share >= px(TAB_CLOSABLE));
        let bots = if terms
            .order()
            .into_iter()
            .any(|id| terms.tab(id).is_some_and(|item| item.bot_id.is_some()))
        {
            self.db.read(cx).store.ai_bots().unwrap_or_default()
        } else {
            Vec::new()
        };
        let tab = |id: ElementId,
                   icon: &str,
                   favicon: Option<(usize, std::sync::Arc<RenderImage>)>,
                   label: SharedString,
                   on: bool,
                   loading: bool,
                   bot: Option<(usize, Option<&AiBot>)>| {
            let bare = shrunk && !on && !named;
            let squeezed = shrunk && on && loading && selected < px(TAB_CLOSABLE);
            let tip = label.clone();
            let glyph = || {
                if (bare || squeezed) && loading {
                    return div().flex_none().child(Spinner::new().xsmall());
                }
                div()
                    .relative()
                    .flex_none()
                    .size_4()
                    .map(|d| match favicon.clone() {
                        Some((tab, image)) => d.child(
                            div()
                                .id(("browser-tab-favicon", tab))
                                .size_4()
                                .child(img(image).size_4())
                                .test_support(),
                        ),
                        None => d.child(crate::feel::tab_icon(app_icon(icon).size_4(), on, cx)),
                    })
                    .when_some(bot, |d, (tab, look)| {
                        d.child(
                            div()
                                .id(("term-tab-bot", tab))
                                .absolute()
                                .top(px(-6.))
                                .right(px(-7.))
                                .child(match look {
                                    Some(look) => div()
                                        .id(("term-tab-bot-face", tab))
                                        .child(crate::bot_look::face(
                                            ("term-tab-bot-look", tab),
                                            look,
                                            px(12.),
                                            false,
                                            cx,
                                        ))
                                        .test_support()
                                        .into_any_element(),
                                    None => app_icon("bot").size(px(10.)).into_any_element(),
                                })
                                .test_support(),
                        )
                    })
            };
            row()
                .id(id)
                .h_8()
                .rounded(feel::md())
                .text_sm()
                .cursor_pointer()
                .active(|s| s.opacity(0.6))
                .tab_look(on, cx)
                .map(|d| match (shrunk, on) {
                    _ if beside => d.flex_none().w_full(),
                    (false, _) => d.flex_none().max_w(px(TAB_FULL)),
                    (true, true) => d.flex_none().w(selected),
                    (true, false) => d
                        .flex_shrink_0()
                        .flex_grow(1.)
                        .w(px(TAB_ICON))
                        .max_w(px(TAB_FULL)),
                })
                .when(bare, |d| {
                    d.justify_center()
                        .child(glyph())
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                .build(window, cx)
                        })
                })
                .when(!bare, |d| {
                    d.pl_3()
                        .pr_1p5()
                        .gap_2()
                        .child(glyph())
                        .child(div().flex_1().min_w_0().truncate().child(label))
                })
        };
        let ai_visible = terms.ai_visible();
        let ai_closable = !terms.order().is_empty();
        let ai_label = terms.ai_label(cx);
        let ai_tab = ai_visible.then(|| {
            tab(
                "term-tab-ai".into(),
                "bot",
                None,
                ai_label.clone(),
                active.is_none(),
                false,
                None,
            )
            .when(shrunk && active.is_some(), |d| {
                d.flex_grow(0.).w(share.max(px(TAB_ICON)).min(px(TAB_FULL)))
            })
            .when((closable || active.is_none()) && !ai_closable, |d| d.pr_3())
            .on_click({
                let shared = shared.clone();
                move |_, _, cx| shared.update(cx, |terms, cx| terms.activate(None, cx))
            })
            .when(ai_closable, |d| {
                d.on_mouse_up(MouseButton::Middle, {
                    let shared = shared.clone();
                    move |_, _, cx| {
                        cx.stop_propagation();
                        shared.update(cx, |terms, cx| terms.hide_ai(cx));
                    }
                })
            })
            .when(ai_closable && (closable || active.is_none()), |d| {
                d.child(
                    div()
                        .id("term-close-ai")
                        .flex_none()
                        .size_5()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_sm()
                        .lit(theme.muted, cx)
                        .active(|s| s.opacity(0.6))
                        .child(app_icon("x").size_3())
                        .on_click({
                            let shared = shared.clone();
                            move |_, _, cx| {
                                cx.stop_propagation();
                                shared.update(cx, |terms, cx| terms.hide_ai(cx));
                            }
                        })
                        .test_support(),
                )
            })
            .test_support()
        });
        let mut tabs = row()
            .id("term-tabs")
            .map(|d| {
                if beside {
                    d.flex_col()
                        .items_stretch()
                        .flex_1()
                        .min_h_0()
                        .p_1()
                        .pr(px(TAB_BAR_GUTTER))
                } else if shrunk {
                    d.flex_grow(1000.)
                } else {
                    d.flex_initial()
                }
            })
            .min_w_0()
            .gap_1()
            .when(beside, |d| d.overflow_y_scroll())
            .when(!beside, |d| d.overflow_x_scroll())
            .track_scroll(&self.tab_scroll)
            .test_support();
        let view = (active, count, area);
        if self.tab_shown.replace(Some(view)) != Some(view) {
            self.tab_reveal.set(true);
        }
        let pane = cx.entity().downgrade();
        let mut segments: Vec<(Option<u64>, Vec<AnyElement>)> = Vec::new();
        let mut favicons_wanted: Vec<String> = Vec::new();
        for id in terms.order() {
            let group_here = terms.group_of(id).map(|group| (group.id, group.collapsed));
            if let Some((group, true)) = group_here {
                if !segments.iter().any(|(have, _)| *have == Some(group)) {
                    segments.push((Some(group), Vec::new()));
                }
                continue;
            }
            let by_bot = terms.tab(id).filter(|item| item.bot.is_some()).map(|item| {
                let look = item
                    .bot_id
                    .as_ref()
                    .and_then(|bot| bots.iter().find(|look| look.id == bot.as_ref()));
                (id as usize, look)
            });
            let (element_id, icon, favicon, label, loading) = match terms.tab(id) {
                Some(item) => (
                    ("term-tab", id as usize),
                    "terminal",
                    None,
                    item.label(),
                    false,
                ),
                None => match terms.page(id) {
                    Some(page) => {
                        favicons_wanted.extend(terms.favicon_wanted(page));
                        (
                            ("browser-tab", id as usize),
                            "globe",
                            terms.favicon(page).map(|image| (id as usize, image)),
                            page.label(),
                            page.busy(),
                        )
                    }
                    None => continue,
                },
            };
            let on = active == Some(id);
            let mut item = tab(element_id.into(), icon, favicon, label, on, loading, by_bot);
            let squeezed = shrunk && on && selected < px(TAB_CLOSABLE);
            if loading && !(shrunk && !on && !named) && !squeezed {
                item = item.child(div().flex_none().child(Spinner::new().xsmall()));
            }
            if on {
                item = item.relative().child(self.reveal_selected());
            }
            let is_term = terms.tab(id).is_some();
            let built = item
                .on_click({
                    let shared = shared.clone();
                    move |_, _, cx| shared.update(cx, |terms, cx| terms.activate(Some(id), cx))
                })
                .on_mouse_up(MouseButton::Middle, {
                    let shared = shared.clone();
                    move |_, _, cx| {
                        cx.stop_propagation();
                        shared.update(cx, |terms, cx| terms.close(id, cx));
                    }
                })
                .when(closable || on, |d| {
                    d.child(
                        div()
                            .id(("term-close", id as usize))
                            .flex_none()
                            .size_5()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .lit(theme.muted, cx)
                            .active(|s| s.opacity(0.6))
                            .child(app_icon("x").size_3())
                            .on_click({
                                let shared = shared.clone();
                                move |_, _, cx| {
                                    cx.stop_propagation();
                                    shared.update(cx, |terms, cx| terms.close(id, cx));
                                }
                            })
                            .test_support(),
                    )
                })
                .test_support();
            let group_menu = tab_group_items(id, &terms.groups, pane.clone());
            let element = if is_term {
                let shared = shared.clone();
                built
                    .right_menu(move |menu, window, cx| {
                        let menu = group_menu(menu, window, cx);
                        let (restart, close, end) =
                            (shared.clone(), shared.clone(), shared.clone());
                        menu.item(
                            PopupMenuItem::new(say!("再起動"))
                                .icon(app_icon("rotate-ccw"))
                                .on_click(move |_, _, cx| {
                                    restart.update(cx, |terms, cx| {
                                        terms.activate(Some(id), cx);
                                        terms.restart(id, cx);
                                    })
                                }),
                        )
                        .item(
                            PopupMenuItem::new(say!("タブを閉じる"))
                                .icon(app_icon("x"))
                                .on_click(move |_, _, cx| {
                                    close.update(cx, |terms, cx| terms.close(id, cx))
                                }),
                        )
                        .item(
                            PopupMenuItem::new(say!("終了"; "terminal"))
                                .icon(app_icon("power"))
                                .on_click(move |_, _, cx| {
                                    end.update(cx, |terms, cx| terms.end(id, cx))
                                }),
                        )
                    })
                    .into_any_element()
            } else {
                let shared = shared.clone();
                built
                    .right_menu(move |menu, window, cx| {
                        let menu = group_menu(menu, window, cx);
                        let choice = shared.read(cx).translate_choice(id);
                        let web = shared
                            .read(cx)
                            .page(id)
                            .is_some_and(|p| crate::browser::is_web(&p.url));
                        let (translate, close, end) =
                            (shared.clone(), shared.clone(), shared.clone());
                        let ask = shared.clone();
                        let menu = match choice {
                            Some((label, can)) => menu.item(
                                PopupMenuItem::new(label)
                                    .icon(app_icon("languages"))
                                    .disabled(!can)
                                    .on_click(move |_, _, cx| {
                                        translate.update(cx, |terms, cx| {
                                            terms.activate(Some(id), cx);
                                            terms.translate_page(id, cx);
                                        })
                                    }),
                            ),
                            None => menu,
                        };
                        menu.item(
                            PopupMenuItem::new(malakt_words::tell(
                                malakt_core::bot_translate::BOT_TRANSLATE_LABEL,
                            ))
                            .icon(app_icon("bot"))
                            .disabled(!web)
                            .on_click(move |_, _, cx| {
                                ask.update(cx, |terms, cx| {
                                    terms.activate(Some(id), cx);
                                    terms.bot_translate(id, cx);
                                })
                            }),
                        )
                        .item(
                            PopupMenuItem::new(say!("タブを閉じる"))
                                .icon(app_icon("x"))
                                .on_click(move |_, _, cx| {
                                    close.update(cx, |terms, cx| terms.close(id, cx))
                                }),
                        )
                        .item(
                            PopupMenuItem::new(say!("終了"; "terminal"))
                                .icon(app_icon("power"))
                                .on_click(move |_, _, cx| {
                                    end.update(cx, |terms, cx| terms.end(id, cx))
                                }),
                        )
                    })
                    .into_any_element()
            };
            match terms.group_of(id) {
                Some(group) => match segments.last_mut() {
                    Some((Some(have), items)) if *have == group.id => items.push(element),
                    _ => segments.push((Some(group.id), vec![element])),
                },
                None => segments.push((None, vec![element])),
            }
        }
        for (group, items) in segments {
            let Some(group) = group.and_then(|id| terms.group(id)) else {
                tabs = tabs.children(items);
                continue;
            };
            let editing = self
                .group_edit
                .as_ref()
                .filter(|edit| edit.opened.is_some() && group.tabs.contains(&edit.tab))
                .map(|edit| edit.input.clone());
            let chip = group_chip(
                group,
                terms.group_shown(group.id).len(),
                editing,
                pane.clone(),
                cx,
            );
            let growing = group.tabs.iter().filter(|id| active != Some(**id)).count();
            tabs = tabs.child(if group.collapsed {
                chip.into_any_element()
            } else {
                let color = group_color(group, cx);
                let around = if beside { col().items_stretch() } else { row() };
                around
                    .id(("term-group-tabs", group.id as usize))
                    .map(|d| {
                        if shrunk {
                            d.flex_shrink_0().flex_grow(growing as f32)
                        } else {
                            d.flex_none()
                        }
                    })
                    .gap_1()
                    .p(px(2.))
                    .rounded(feel::md())
                    .bg(color.opacity(if cx.theme().is_dark() { 0.22 } else { 0.12 }))
                    .border_1()
                    .border_color(color.opacity(0.55))
                    .child(if beside {
                        row().child(chip).into_any_element()
                    } else {
                        chip
                    })
                    .children(items)
                    .test_support()
                    .into_any_element()
            });
        }
        let profiles: Vec<(SharedString, SharedString)> = terms
            .profiles()
            .iter()
            .map(|p| (p.id.clone().into(), p.name.clone().into()))
            .collect();
        let chosen: Option<SharedString> = terms.default_profile().map(|p| p.id.clone().into());
        let mut background: Vec<BackgroundGroup> = Vec::new();
        let hidden_bots = if terms
            .background()
            .into_iter()
            .any(|id| terms.tab(id).is_some_and(|item| item.bot_id.is_some()))
        {
            self.db.read(cx).store.ai_bots().unwrap_or_default()
        } else {
            Vec::new()
        };
        for id in terms.background() {
            let Some(item) = terms.tab(id) else {
                continue;
            };
            let owner: Option<SharedString> = item.bot_id.as_ref().map(|bot| {
                hidden_bots
                    .iter()
                    .find(|look| look.id == bot.as_ref())
                    .map_or_else(|| "bot".into(), |look| look.name.clone().into())
            });
            match background.iter_mut().find(|(have, _)| *have == owner) {
                Some((_, rows)) => rows.push((id, item.label())),
                None => background.push((owner, vec![(id, item.label())])),
            }
        }
        background.sort_by_key(|(owner, _)| owner.is_some());
        let listed = shrunk.then(|| listed_tabs(terms, ai_visible.then(|| ai_label.clone()), cx));
        let shared_for_add = shared.clone();
        if !favicons_wanted.is_empty() {
            let shared = shared.clone();
            cx.defer(move |cx| {
                shared.update(cx, |terms, cx| {
                    for url in favicons_wanted {
                        terms.want_favicon(url, cx);
                    }
                })
            });
        }
        let new_tab = |id: &'static str, anchor: Anchor, wide: bool| {
            let (shared_for_add, profiles, chosen, ai_label) = (
                shared_for_add.clone(),
                profiles.clone(),
                chosen.clone(),
                ai_label.clone(),
            );
            let plus = icon_button(id, "plus", say!("新しいタブ"));
            plus.when(wide, |plus| plus.w_full().h_8()).pop_menu_at(
                anchor,
                move |mut menu, window, cx| {
                    if !ai_visible {
                        let shared = shared_for_add.clone();
                        menu = menu
                            .item(
                                PopupMenuItem::new(ai_label.clone())
                                    .icon(app_icon("bot"))
                                    .on_click(move |_, _, cx| {
                                        shared.update(cx, |terms, cx| terms.show_ai(cx))
                                    }),
                            )
                            .separator();
                    }
                    let (terminal, page) = (shared_for_add.clone(), shared_for_add.clone());
                    let (shared, profiles, chosen) =
                        (shared_for_add.clone(), profiles.clone(), chosen.clone());
                    let menu = menu
                        .item(
                            PopupMenuItem::new(say!("ターミナル"))
                                .icon(app_icon("square-terminal"))
                                .on_click(move |_, _, cx| {
                                    terminal.update(cx, |terms, cx| {
                                        terms.open(None, None, cx);
                                    })
                                }),
                        )
                        .item(
                            PopupMenuItem::new(say!("ブラウザ"))
                                .icon(app_icon("globe"))
                                .on_click(move |_, _, cx| {
                                    page.update(cx, |terms, cx| {
                                        terms.open_page(crate::browser::BLANK, cx);
                                    })
                                }),
                        )
                        .separator();
                    menu.submenu_with_icon(
                        Some(app_icon("terminal")),
                        say!("シェルを選ぶ"),
                        window,
                        cx,
                        move |mut menu, _, _| {
                            for (id, name) in &profiles {
                                let (shared, id) = (shared.clone(), id.clone());
                                menu = menu.item(
                                    PopupMenuItem::new(name.clone())
                                        .icon(app_icon(if chosen.as_ref() == Some(&id) {
                                            "check"
                                        } else {
                                            "terminal"
                                        }))
                                        .on_click(move |_, _, cx| {
                                            shared.update(cx, |terms, cx| {
                                                terms.open(Some(&id), None, cx);
                                            })
                                        }),
                                );
                            }
                            menu
                        },
                    )
                },
            )
        };
        if beside {
            let filled = theme.font_size * 2.25 * count as f32;
            let below = if filled > self.tab_scroll.bounds().size.height / 2. {
                Anchor::BottomLeft
            } else {
                Anchor::TopLeft
            };
            tabs = tabs.child(col().flex_none().items_stretch().child(new_tab(
                "term-new-below",
                below,
                true,
            )));
        }
        let area = row()
            .id("term-tab-area")
            .flex_1()
            .min_w_0()
            .map(|d| {
                if beside {
                    d.flex_col().items_stretch().min_h_0()
                } else {
                    d.h_full()
                }
            })
            .drag_over::<ExternalText>(crate::render::text_tint)
            .on_drop({
                let shared = shared.clone();
                move |text: &ExternalText, _, cx| {
                    let urls = malakt_core::weblink::found(text.text());
                    open_dropped_pages(&shared, urls, cx);
                }
            })
            .drag_over::<ExternalPaths>(crate::render::drop_tint)
            .on_drop({
                let shared = shared.clone();
                move |paths: &ExternalPaths, _, cx| {
                    let pages = paths
                        .paths()
                        .iter()
                        .map(|path| path.to_string_lossy().into_owned())
                        .collect();
                    open_dropped_pages(&shared, pages, cx);
                }
            })
            .gap_1p5()
            .relative()
            .child({
                let area = self.tab_area.clone();
                canvas(
                    move |bounds, _, _| area.set(bounds.size.width),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full()
            })
            .children(
                ai_tab.map(|tab| tab.when(beside, |d| d.w_auto().ml_1().mr(px(TAB_BAR_GUTTER)))),
            )
            .child(tabs)
            .when(!beside, |d| d.child(self.render_strip_grip()))
            .when(beside, |d| {
                d.child(crate::scroll::bar("term-tabs", &self.tab_scroll))
            })
            .test_support();
        let around = if beside {
            col()
                .flex_none()
                .w(px(TAB_COLUMN))
                .min_h_0()
                .border_r_1()
                .border_color(theme.border)
        } else {
            row().flex_1().min_w_0().h_full().gap_0p5()
        };
        let buttons =
            row()
                .when(beside, |d| {
                    d.flex_none()
                        .h_12()
                        .px_1()
                        .gap_0p5()
                        .child(self.render_strip_grip())
                })
                .when(!beside, |d| d.flex_none().gap_0p5())
                .when_some(listed, |d, listed| {
                    d.child(
                        icon_button("term-list", "chevron-down", say!("タブの一覧"))
                            .pop_menu_at(Anchor::TopRight, move |menu, _, _| {
                                tab_list_menu(menu, &listed, active)
                            }),
                    )
                })
                .child(new_tab("term-new", Anchor::TopRight, false))
                .when(!background.is_empty(), |d| {
                    d.child(
                        icon_button("term-background", "layers", say!("バックグラウンド"))
                            .pop_menu_at(Anchor::TopRight, move |mut menu, _, _| {
                                for (at, (owner, rows)) in background.iter().enumerate() {
                                    if at > 0 {
                                        menu = menu.separator();
                                    }
                                    if let Some(owner) = owner {
                                        menu = menu.label(owner.clone());
                                    }
                                    for (id, label) in rows {
                                        let id = *id;
                                        menu = menu.item_with_menu(
                                            PopupMenuItem::new(label.clone())
                                                .icon(app_icon("terminal"))
                                                .on_click(move |_, _, cx| {
                                                    term::shared(cx).update(cx, |terms, cx| {
                                                        terms.activate(Some(id), cx)
                                                    })
                                                }),
                                            move |menu, _, _| background_tab_menu(menu, id),
                                        );
                                    }
                                }
                                menu
                            }),
                    )
                })
                .when(on_term, |d| {
                    d.child(
                        icon_button("term-mcp", "plug", say!("MCP に登録")).pop_menu_at(
                            Anchor::TopRight,
                            |menu, _, _| {
                                use crate::mcp_register::Agent;
                                use crate::state::CustomizeSection;
                                let typed = |name: &'static str, agent: Agent| {
                                    PopupMenuItem::new(name)
                                        .icon(app_icon("square-terminal"))
                                        .on_click(move |_, _, cx| {
                                            term::shared(cx).update(cx, |terms, cx| {
                                                terms.type_mcp_command(agent, cx);
                                            })
                                        })
                                };
                                let settings = |name: &'static str, icon: &'static str, section| {
                                    PopupMenuItem::new(name)
                                        .icon(app_icon(icon))
                                        .on_click(move |_, _, cx| crate::open_section(section, cx))
                                };
                                menu.label(say!("MCP に登録"))
                                    .item(typed("Claude Code", Agent::Claude))
                                    .item(typed("Codex", Agent::Codex))
                                    .item(
                                        PopupMenuItem::new("Cursor")
                                            .icon(app_icon("file-cog"))
                                            .on_click(|_, _, cx| {
                                                term::shared(cx)
                                                    .update(cx, |terms, cx| terms.add_to_cursor(cx))
                                            }),
                                    )
                                    .separator()
                                    .label(say!("設定"))
                                    .item(settings(
                                        say!("アクセスキー"),
                                        "key-round",
                                        CustomizeSection::AccessKeys,
                                    ))
                                    .item(settings(
                                        say!("MCP の接続"),
                                        "plug",
                                        CustomizeSection::McpConnection,
                                    ))
                            },
                        ),
                    )
                })
                .children(actions);
        if beside {
            around.child(buttons).child(area)
        } else {
            around.child(area).child(buttons)
        }
    }
}

type BackgroundGroup = (Option<SharedString>, Vec<(u64, SharedString)>);

fn listed_tabs(
    terms: &term::Terms,
    ai: Option<SharedString>,
    cx: &App,
) -> Vec<(ListedGroup, Vec<ListedTab>)> {
    let mut listed: Vec<(Option<u64>, ListedGroup, Vec<ListedTab>)> = Vec::new();
    if let Some(label) = ai {
        let tab = ListedTab {
            id: None,
            label,
            icon: "bot",
            favicon: None,
            loading: false,
        };
        listed.push((None, None, vec![tab]));
    }
    for id in terms.order() {
        let tab = match (terms.tab(id), terms.page(id)) {
            (Some(item), _) => ListedTab {
                id: Some(id),
                label: item.label(),
                icon: "terminal",
                favicon: None,
                loading: false,
            },
            (None, Some(page)) => ListedTab {
                id: Some(id),
                label: page.label(),
                icon: "globe",
                favicon: terms.favicon(page),
                loading: page.busy(),
            },
            (None, None) => continue,
        };
        let group = terms.group_of(id);
        let key = group.map(|group| group.id);
        match listed.last_mut() {
            Some((have, _, tabs)) if *have == key => tabs.push(tab),
            _ => listed.push((
                key,
                group.map(|group| (group.name.clone().into(), group_color(group, cx))),
                vec![tab],
            )),
        }
    }
    listed
        .into_iter()
        .map(|(_, group, tabs)| (group, tabs))
        .collect()
}

fn tab_list_menu(
    mut menu: PopupMenu,
    listed: &[(ListedGroup, Vec<ListedTab>)],
    active: Option<u64>,
) -> PopupMenu {
    for (group, tabs) in listed {
        if let Some((name, color)) = group {
            let (name, color) = (name.clone(), *color);
            menu = menu.item(
                PopupMenuItem::element(move |_, _| {
                    row()
                        .gap_2()
                        .child(div().flex_none().size_3().rounded_full().bg(color))
                        .child(name.clone())
                })
                .disabled(true),
            );
        }
        for tab in tabs {
            let id = tab.id;
            let (label, icon, favicon, loading) = (
                tab.label.clone(),
                tab.icon,
                tab.favicon.clone(),
                tab.loading,
            );
            let grouped = group.is_some();
            let row_of = move |_: &mut Window, cx: &mut App| {
                let glyph = if loading {
                    div().child(Spinner::new().xsmall())
                } else {
                    match favicon.clone() {
                        Some(image) => div().child(img(image).size_4()),
                        None => div().child(app_icon(icon).size_4()),
                    }
                };
                row()
                    .id(("term-list-tab", id.unwrap_or(0) as usize))
                    .w(px(280.))
                    .gap_2()
                    .when(grouped, |d| d.pl_4())
                    .child(glyph.flex_none().size_4())
                    .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                    .when_some(id, |d, id| {
                        d.child(
                            div()
                                .id(("term-list-close", id as usize))
                                .flex_none()
                                .size_5()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .lit(cx.theme().muted, cx)
                                .active(|s| s.opacity(0.6))
                                .child(app_icon("x").size_3())
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    term::shared(cx).update(cx, |terms, cx| terms.close(id, cx));
                                    window.dispatch_action(
                                        Box::new(gpui_kit::base::actions::Cancel),
                                        cx,
                                    );
                                })
                                .test_support(),
                        )
                    })
                    .test_support()
            };
            menu = menu.item(
                PopupMenuItem::element(row_of)
                    .checked(id == active)
                    .on_click(move |_, _, cx| {
                        term::shared(cx).update(cx, |terms, cx| terms.activate(id, cx))
                    }),
            );
        }
    }
    menu.scrollable(true)
}

fn background_tab_menu(menu: PopupMenu, id: u64) -> PopupMenu {
    menu.item(
        PopupMenuItem::new(say!("表示"; "terminal"))
            .icon(app_icon("app-window"))
            .on_click(move |_, _, cx| {
                term::shared(cx).update(cx, |terms, cx| terms.activate(Some(id), cx))
            }),
    )
    .item(
        PopupMenuItem::new(say!("終了"; "terminal"))
            .icon(app_icon("power"))
            .on_click(move |_, _, cx| term::shared(cx).update(cx, |terms, cx| terms.end(id, cx))),
    )
}

struct GroupEdit {
    tab: u64,
    input: Entity<InputState>,
    opened: Option<String>,
    _events: Subscription,
}

fn group_color(group: &term::groups::TabGroup, cx: &App) -> Hsla {
    crate::render::workspace_color(Some(&group.color)).unwrap_or(cx.theme().muted_foreground)
}

fn color_dot(color: &str) -> Div {
    div()
        .flex_none()
        .size_3()
        .rounded_full()
        .bg(crate::render::workspace_color(Some(color)).unwrap_or(gpui_kit::black()))
}

fn tab_group_items(
    tab: u64,
    groups: &[term::groups::TabGroup],
    pane: WeakEntity<AiPane>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    let mine = groups
        .iter()
        .find(|group| group.tabs.contains(&tab))
        .map(|group| group.id);
    let others: Vec<(u64, SharedString, String)> = groups
        .iter()
        .filter(|group| Some(group.id) != mine)
        .map(|group| (group.id, group.name.clone().into(), group.color.clone()))
        .collect();
    move |mut menu, window, cx| {
        let pane = pane.clone();
        menu = menu.item(
            PopupMenuItem::new(say!("新しいグループに追加"))
                .icon(app_icon("folder-plus"))
                .on_click(move |_, window, cx| {
                    term::shared(cx).update(cx, |terms, cx| {
                        terms.group_tabs(vec![tab], None, cx);
                    });
                    if let Some(pane) = pane.upgrade() {
                        pane.update(cx, |pane, cx| pane.start_group_edit(tab, window, cx));
                    }
                }),
        );
        if !others.is_empty() {
            let others = others.clone();
            menu = menu.submenu_with_icon(
                Some(app_icon("group")),
                say!("グループに追加"),
                window,
                cx,
                move |mut menu, _, _| {
                    for (group, name, color) in &others {
                        let (group, name, color) = (*group, name.clone(), color.clone());
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                row()
                                    .id(("term-group-pick", group as usize))
                                    .gap_2()
                                    .child(color_dot(&color))
                                    .child(name.clone())
                                    .test_support()
                            })
                            .on_click(move |_, _, cx| {
                                term::shared(cx).update(cx, |terms, cx| {
                                    terms.move_to_group(vec![tab], group, cx)
                                })
                            }),
                        );
                    }
                    menu
                },
            );
        }
        if mine.is_some() {
            menu = menu.item(
                PopupMenuItem::new(say!("グループから外す"))
                    .icon(app_icon("folder-minus"))
                    .on_click(move |_, _, cx| {
                        term::shared(cx).update(cx, |terms, cx| terms.ungroup_tabs(vec![tab], cx))
                    }),
            );
        }
        menu.separator()
    }
}

fn group_chip(
    group: &term::groups::TabGroup,
    count: usize,
    editing: Option<Entity<InputState>>,
    pane: WeakEntity<AiPane>,
    cx: &App,
) -> AnyElement {
    let id = group.id;
    let color = group_color(group, cx);
    let collapsed = group.collapsed;
    let first = group.tabs.first().copied();
    let chosen = group.color.clone();
    let name: SharedString = group.name.clone().into();
    let white = gpui_kit::white();
    let label = match editing {
        Some(input) => div()
            .id("term-group-name")
            .w(px(110.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_action({
                let pane = pane.clone();
                move |_: &gpui_kit::component::input::Escape, _, cx| {
                    if let Some(pane) = pane.upgrade() {
                        pane.update(cx, |pane, cx| pane.cancel_group_edit(cx));
                    }
                }
            })
            .child(
                Input::new(&input)
                    .appearance(false)
                    .xsmall()
                    .text_color(white),
            )
            .test_support()
            .into_any_element(),
        None => div()
            .max_w(px(160.))
            .truncate()
            .child(name)
            .into_any_element(),
    };
    row()
        .id(("term-group", id as usize))
        .flex_none()
        .h_6()
        .px_2p5()
        .gap_1p5()
        .rounded_full()
        .bg(color)
        .text_color(white)
        .text_xs()
        .cursor_pointer()
        .active(|s| s.opacity(0.7))
        .child(label)
        .when(collapsed, |d| {
            d.child(
                div()
                    .id(("term-group-count", id as usize))
                    .px_1p5()
                    .rounded_full()
                    .bg(white.opacity(0.25))
                    .child(count.to_string())
                    .test_support(),
            )
        })
        .on_click(move |_, _, cx| {
            term::shared(cx).update(cx, |terms, cx| {
                terms.set_group_collapsed(id, !collapsed, cx)
            })
        })
        .test_support()
        .right_menu(move |mut menu, window, cx| {
            let pane = pane.clone();
            if let Some(first) = first {
                menu = menu.item(
                    PopupMenuItem::new(say!("名前を変更"))
                        .icon(app_icon("pencil"))
                        .on_click(move |_, window, cx| {
                            if let Some(pane) = pane.upgrade() {
                                pane.update(cx, |pane, cx| {
                                    pane.start_group_edit(first, window, cx)
                                });
                            }
                        }),
                );
            }
            let chosen = chosen.clone();
            menu.submenu_with_icon(
                Some(app_icon("palette")),
                say!("色"),
                window,
                cx,
                move |mut menu, _, _| {
                    for color in term::groups::COLORS {
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                row()
                                    .gap_2()
                                    .child(color_dot(color))
                                    .child(term::groups::color_name(color))
                            })
                            .checked(chosen == color)
                            .on_click(move |_, _, cx| {
                                term::shared(cx).update(cx, |terms, cx| {
                                    terms.set_group_color(id, color.to_owned(), cx)
                                })
                            }),
                        );
                    }
                    menu
                },
            )
            .separator()
            .item(
                PopupMenuItem::new(if collapsed {
                    say!("開く"; "group")
                } else {
                    say!("畳む")
                })
                .icon(app_icon(if collapsed {
                    "chevrons-up-down"
                } else {
                    "chevrons-down-up"
                }))
                .on_click(move |_, _, cx| {
                    term::shared(cx).update(cx, |terms, cx| {
                        terms.set_group_collapsed(id, !collapsed, cx)
                    })
                }),
            )
            .item(
                PopupMenuItem::new(say!("グループを解除"))
                    .icon(app_icon("ungroup"))
                    .on_click(move |_, _, cx| {
                        term::shared(cx).update(cx, |terms, cx| terms.ungroup(id, cx))
                    }),
            )
            .item(
                PopupMenuItem::new(say!("グループを閉じる"))
                    .icon(app_icon("x"))
                    .on_click(move |_, _, cx| {
                        term::shared(cx).update(cx, |terms, cx| terms.close_group(id, cx))
                    }),
            )
        })
        .into_any_element()
}

impl AiPane {
    pub fn start_group_edit(&mut self, tab: u64, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx));
        let events = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.commit_group_edit(cx);
            }
        });
        self.group_edit = Some(GroupEdit {
            tab,
            input,
            opened: None,
            _events: events,
        });
        cx.notify();
    }

    fn fill_group_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.group_edit.as_mut().filter(|e| e.opened.is_none()) else {
            return;
        };
        let Some(name) = term::shared(cx)
            .read(cx)
            .group_of(edit.tab)
            .map(|group| group.name.clone())
        else {
            return;
        };
        edit.opened = Some(name.clone());
        edit.input.update(cx, |state, cx| {
            state.set_value(name, window, cx);
            state.select_all(window, cx);
            state.focus(window, cx);
        });
    }

    fn commit_group_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.group_edit.take_if(|e| e.opened.is_some()) else {
            return;
        };
        cx.notify();
        let name = edit.input.read(cx).value().to_string();
        if edit.opened.as_ref() == Some(&name) {
            return;
        }
        let shared = term::shared(cx);
        let group = shared.read(cx).group_of(edit.tab).map(|group| group.id);
        if let Some(group) = group {
            shared.update(cx, |terms, cx| terms.rename_group(group, name, cx));
        }
    }

    pub fn cancel_group_edit(&mut self, cx: &mut Context<Self>) {
        self.group_edit = None;
        cx.notify();
    }
}

impl AiPane {
    fn reveal_selected(&self) -> impl IntoElement {
        let reveal = self.tab_reveal.clone();
        let scroll = self.tab_scroll.clone();
        canvas(
            move |bounds, window, _| {
                if !reveal.replace(false) {
                    return;
                }
                let strip = scroll.bounds();
                let into = |from: Pixels, to: Pixels, low: Pixels, high: Pixels| {
                    if from < low {
                        low - from
                    } else if to > high {
                        high - to
                    } else {
                        px(0.)
                    }
                };
                let shift = into(bounds.left(), bounds.right(), strip.left(), strip.right());
                let drop = into(bounds.top(), bounds.bottom(), strip.top(), strip.bottom());
                if shift == px(0.) && drop == px(0.) {
                    return;
                }
                let at = scroll.offset();
                scroll.set_offset(point(at.x + shift, at.y + drop));
                window.refresh();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    fn render_strip_grip(&self) -> AnyElement {
        crate::render::window_grip("term-strip-grip", self.strip_pressed.clone())
            .flex_1()
            .min_w(px(TAB_GRIP))
            .h_full()
            .test_support()
            .into_any_element()
    }
}

impl Render for AiPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fill_group_edit(window, cx);
        self.follow_draft_bot(window, cx);
        let pane = self.render_pane(window, cx);
        div()
            .id("ai-pane-text")
            .relative()
            .size_full()
            .child(pane)
            .child(self.pulse.clone())
            .text_selection_region()
    }
}

impl AiPane {
    fn render_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        if self.mode == PaneMode::Threads && !self.follow_thread(cx) {
            window.remove_window();
            return div().into_any_element();
        }
        if self.mode == PaneMode::Pane && !ai::shared(cx).read(cx).holds_guest(&self.session) {
            let bot = self.pane_bot(cx);
            let guest = ai::shared(cx).update(cx, |s, cx| match bot {
                Some(bot) => Ok(s.new_guest(&bot, cx)),
                None => Err(s.current_bot(cx).map(|b| s.new_guest(&b.id, cx))),
            });
            match guest {
                Ok(guest) | Err(Ok(guest)) => self.set_guest(guest, cx),
                Err(Err(error)) => self
                    .session
                    .update(cx, |s, cx| s.set_error(Some(error.into()), cx)),
            }
        }
        self.place_spot(window, cx);
        if self.mode == PaneMode::ChatWindow {
            let (bot, pane) = crate::bot_focus::of_chat_window(self, cx);
            crate::bot_focus::report(bot, pane, window, cx);
        }
        if self.clock.is_none() && self.ticking(cx) {
            self.clock = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let busy = this.update(cx, |this, cx| {
                    let busy = this.ticking(cx);
                    if busy {
                        crate::part::quiet_redraw(&this.pulse, cx);
                        let live = this.rows.borrow().live(cx);
                        for row in &live {
                            crate::part::quiet_redraw(row, cx);
                        }
                    }
                    busy
                });
                if !busy.unwrap_or(false) {
                    let _ = this.update(cx, |this, _| this.clock = None);
                    break;
                }
            }));
        }
        if self.mode == PaneMode::ShellWindow {
            let title = term::shared(cx).read(cx).active_label(cx);
            if title != self.window_title {
                crate::app_look::set_title(window, &title, cx);
                self.window_title = title;
            }
        }
        if let Ok(bot) = self.session.read(cx).current_bot(cx) {
            let asking = match self.session.read(cx).thread {
                Some(_) => SharedString::from(say!("スレッドで聞く")),
                None => ask_placeholder(&bot.name),
            };
            if asking != self.asking {
                self.input
                    .update(cx, |s, cx| s.set_placeholder(asking.clone(), window, cx));
                self.asking = asking;
            }
        }
        let title_bar = self.render_title_bar(window, cx);
        if !self.db.read(cx).unlocked {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .bg(theme.background)
                .text_color(theme.muted_foreground)
                .children(title_bar)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(say!(
                            "ロックされています。ほかのウィンドウで解除してください。"
                        )),
                )
                .child(crate::browser::frame_end(true, window, cx))
                .into_any_element();
        }
        let shell_shown = self.mode == PaneMode::ShellWindow
            || ai::shared(cx).read(cx).shell_place
                == ShellPlace::Pane(crate::ipc::view_ref(cx.entity_id(), cx))
            || self.session.read(cx).shell_place == ShellPlace::Docked;
        if shell_shown {
            self.follow_shell(cx);
        }
        if shell_shown && term::shared(cx).read(cx).focus_ai {
            term::shared(cx).update(cx, |terms, cx| {
                terms.set_focus(terms.focus_wanted, false, cx)
            });
            self.shell_input.update(cx, |s, cx| s.focus(window, cx));
        }
        let width = window.viewport_size().width;
        let width = match &self.panes {
            Some(panes) => {
                let panes = panes.read(cx);
                let share = panes
                    .layout
                    .visible()
                    .into_iter()
                    .find(|(id, _)| *id == panes.primary)
                    .map_or(1., |(_, rect)| rect.w);
                width * share
            }
            None => width,
        };
        let shell_docked = self.session.read(cx).shell_place == ShellPlace::Docked;
        let wide = self.shell_wide && shell_docked;
        self.drops.begin(crate::drops::CHAT);
        let chat_drop =
            (!matches!(self.mode, PaneMode::ShellWindow | PaneMode::ShellPane)).then(|| {
                let owner = self.main.clone().unwrap_or_else(WeakEntity::new_invalid);
                self.drops.mark(
                    owner,
                    Some(DropTarget::Chat(cx.entity().downgrade())),
                    false,
                )
            });
        let (chat_drop, own_drop) = if self.mode == PaneMode::ChatWindow && self.panes.is_some() {
            (None, chat_drop.map(IntoElement::into_any_element))
        } else {
            (chat_drop, None)
        };
        let inside_main = matches!(
            self.mode,
            PaneMode::Docked | PaneMode::Pane | PaneMode::ShellPane
        );
        let painted =
            self.mode == PaneMode::Pane && (self.main.is_none() || crate::theme::floating(cx));
        let autoscroll = (!inside_main).then(|| crate::autoscroll::layer(window, cx));
        let base = div()
            .flex()
            .relative()
            .on_action(|_: &crate::shortcuts::ToggleFullscreen, window, _| {
                window.toggle_fullscreen()
            })
            .when(!painted, |d| d.bg(theme.background))
            .text_color(theme.foreground)
            .children(autoscroll)
            .children(chat_drop)
            .when(!inside_main, |d| {
                d.child(crate::db::input_watcher()).on_action(
                    |_: &crate::shortcuts::ShowKeys, window, cx| {
                        crate::keys_help::toggle(window, cx)
                    },
                )
            });
        let keys_open = !inside_main
            && (crate::keys_help::is_open(window, cx) || crate::image_view::is_open(window, cx));
        match self.mode {
            PaneMode::ShellWindow => {
                let body = div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_shell(cx));
                self.render_window(base, body, None, title_bar, keys_open, window, cx)
            }
            PaneMode::ChatWindow => {
                let side_by_side = width >= px(640.);
                let share = if shell_docked && side_by_side {
                    0.55
                } else {
                    1.
                };
                self.chats_fit = f32::from(width) / crate::UI_SCALE * share >= CHATS_COLUMN_FROM;
                let body = div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(side_by_side, |d| d.flex_row())
                    .when(!side_by_side, |d| d.flex_col())
                    .when(!wide, |d| {
                        d.child(self.render_chat(window.viewport_size(), cx))
                    })
                    .when(shell_docked, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .when(wide, |d| d.flex_1().min_w_0().min_h_0())
                                .when(side_by_side && !wide, |d| {
                                    d.w(relative(0.45))
                                        .h_full()
                                        .border_l_1()
                                        .border_color(theme.border)
                                })
                                .when(!side_by_side && !wide, |d| {
                                    d.h(relative(0.38)).border_t_1().border_color(theme.border)
                                })
                                .child(self.render_shell(cx)),
                        )
                    });
                self.render_window(base, body, own_drop, title_bar, keys_open, window, cx)
            }
            PaneMode::Threads => {
                let side_by_side = width >= px(560.);
                let body = div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(side_by_side, |d| d.flex_row())
                    .when(!side_by_side, |d| d.flex_col())
                    .child(self.render_threads(side_by_side, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .when(!wide, |d| {
                                d.child(self.render_chat(window.viewport_size(), cx))
                            })
                            .when(shell_docked, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .when(wide, |d| d.flex_1().min_h_0())
                                        .when(!wide, |d| d.flex_none().h(relative(0.38)))
                                        .border_t_1()
                                        .border_color(theme.border)
                                        .child(self.render_shell(cx)),
                                )
                            }),
                    );
                self.render_window(base, body, None, title_bar, keys_open, window, cx)
            }
            PaneMode::ShellPane => {
                let here = ai::shared(cx).read(cx).shell_place
                    == ShellPlace::Pane(crate::ipc::view_ref(cx.entity_id(), cx));
                base.size_full()
                    .flex_col()
                    .when(here, |d| d.child(self.render_shell(cx)))
                    .when(!here, |d| {
                        d.items_center().justify_center().child(
                            button("pane-term-here")
                                .on_click(cx.listener(|this, _, _, cx| this.claim_shell(cx)))
                                .label(say!("ターミナル"))
                                .icon(app_icon("square-terminal")),
                        )
                    })
                    .into_any_element()
            }
            PaneMode::Pane => {
                self.chats_fit = false;
                base.size_full()
                    .flex_col()
                    .child(self.render_chat(window.viewport_size(), cx))
                    .when(shell_docked, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_none()
                                .h(relative(0.38))
                                .border_t_1()
                                .border_color(theme.border)
                                .child(self.render_shell(cx)),
                        )
                    })
                    .into_any_element()
            }
            PaneMode::Docked => {
                let widths = {
                    let s = self.session.read(cx);
                    (s.chat_width, s.shell_width)
                };
                let docked = docked_width(width, shell_docked, widths);
                let side_by_side = docked.is_some() && side_by_side(width, shell_docked, widths.1);
                self.chats_fit =
                    docked_chat_width(width, shell_docked, widths) >= CHATS_COLUMN_FROM;
                let resize = self.resize;
                let pane = cx.entity().downgrade();
                let edge_pane = pane.clone();
                let edge = |id: &'static str, what: Resize| {
                    div()
                        .id(id)
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(-3.))
                        .w(px(6.))
                        .cursor_col_resize()
                        .when(resize == Some(what), |d| d.bg(theme.ring))
                        .hover(|s| s.bg(theme.ring))
                        .on_mouse_down(MouseButton::Left, {
                            let pane = edge_pane.clone();
                            move |event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                let twice = event.click_count >= 2;
                                let _ = pane.update(cx, |this, cx| {
                                    if twice {
                                        this.session.update(cx, |s, cx| {
                                            s.set_widths(ai::CHAT_WIDTH, ai::SHELL_WIDTH, cx)
                                        });
                                    } else {
                                        this.resize = Some(what);
                                        this.session.update(cx, |s, cx| s.set_resizing(true, cx));
                                        cx.notify();
                                    }
                                });
                            }
                        })
                        .test_support()
                };
                base.h_full()
                    .flex_none()
                    .occlude()
                    .when_some(docked, |d, w| {
                        d.relative()
                            .w(w)
                            .border_l_1()
                            .border_color(theme.border)
                            .elevate(Elevation::High, cx)
                    })
                    .when(docked.is_none(), |d| {
                        d.absolute()
                            .top_0()
                            .bottom_0()
                            .right_0()
                            .w(px(widths.0.min(ai::CHAT_MIN_WIDTH + 60.)))
                            .max_w_full()
                            .border_l_1()
                            .border_color(theme.border)
                            .elevate(Elevation::High, cx)
                    })
                    .when(side_by_side, |d| d.flex_row())
                    .when(!side_by_side, |d| d.flex_col())
                    .child(edge("ai-resize", Resize::Chat))
                    .when_some(resize, |d, what| {
                        d.child(
                            canvas(
                                |_, _, _| (),
                                move |_, _, window, _| {
                                    let moved = pane.clone();
                                    window.on_mouse_event(
                                        move |event: &MouseMoveEvent, _, window, cx| {
                                            let window_width = window.viewport_size().width;
                                            let from_right =
                                                f32::from(window_width - event.position.x)
                                                    / crate::UI_SCALE;
                                            let held =
                                                event.pressed_button == Some(MouseButton::Left);
                                            let _ = moved.update(cx, |this, cx| {
                                                if held {
                                                    this.drag_resize(
                                                        what,
                                                        from_right,
                                                        window_width,
                                                        cx,
                                                    );
                                                } else {
                                                    this.finish_resize(cx);
                                                }
                                            });
                                        },
                                    );
                                    let released = pane.clone();
                                    window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                                        let _ =
                                            released.update(cx, |this, cx| this.finish_resize(cx));
                                    });
                                },
                            )
                            .absolute()
                            .size_0(),
                        )
                    })
                    .when(!wide, |d| {
                        d.child(self.render_chat(window.viewport_size(), cx))
                    })
                    .when(shell_docked, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .when(wide, |d| d.flex_1().min_w_0().min_h_0())
                                .when(side_by_side && !wide, |d| {
                                    d.w(px(widths.1))
                                        .flex_none()
                                        .h_full()
                                        .relative()
                                        .border_l_1()
                                        .border_color(theme.border)
                                        .child(edge("ai-shell-resize", Resize::Shell))
                                })
                                .when(!side_by_side && !wide, |d| {
                                    d.h(relative(0.38))
                                        .flex_none()
                                        .border_t_1()
                                        .border_color(theme.border)
                                })
                                .child(self.render_shell(cx)),
                        )
                    })
                    .with_animation("ai-pane-in", appear(), |el, delta| el.opacity(delta))
                    .into_any_element()
            }
        }
    }
}

fn open_dropped_pages(shared: &Entity<term::Terms>, pages: Vec<String>, cx: &mut App) {
    shared.update(cx, |terms, cx| {
        for page in pages {
            terms.open_new_tab_for(&page, None, cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        byte_at, docked_chat_width, docked_width, mark_end, px, selected_tab_width, selected_text,
        short_path, ShellPos,
    };

    #[test]
    fn the_open_tab_narrows_until_the_icons_of_the_others_fit() {
        assert_eq!(selected_tab_width(px(400.), px(40.), 3.), px(180.));
        assert_eq!(selected_tab_width(px(250.), px(40.), 3.), px(102.));
        assert_eq!(selected_tab_width(px(228.), px(40.), 3.), px(80.));
        assert_eq!(selected_tab_width(px(227.), px(40.), 3.), px(137.));
    }

    #[test]
    fn the_selection_follows_the_characters() {
        let cell = px(10.);
        assert_eq!(byte_at("aあb", 0..5, px(4.), cell), 0);
        assert_eq!(byte_at("aあb", 0..5, px(6.), cell), 1);
        assert_eq!(byte_at("aあb", 0..5, px(21.), cell), 4);
        assert_eq!(byte_at("aあb", 0..5, px(500.), cell), 5);
        assert_eq!(byte_at("abcdef", 3..6, px(11.), cell), 4);

        let lines = ["$ echo hi", "hi", "done"];
        let at = |line, byte| ShellPos { line, byte };
        assert_eq!(
            selected_text(&lines, 10, (at(10, 2), at(11, 2))),
            "echo hi\nhi"
        );
        assert_eq!(
            selected_text(&lines, 10, (at(11, 2), at(10, 2))),
            "echo hi\nhi"
        );
        assert_eq!(selected_text(&lines, 10, (at(8, 0), at(10, 1))), "$");

        assert_eq!(mark_end("$ ls"), 1);
        assert_eq!(mark_end("PS> ls"), 3);
        assert_eq!(mark_end("[WSL の Ubuntu] $ ls"), "[WSL の Ubuntu] $".len());
        assert_eq!(mark_end("hello"), 0);
    }

    #[test]
    fn a_long_place_is_shortened_in_the_prompt() {
        assert_eq!(short_path("~/work/app"), "~/work/app");
        assert_eq!(
            short_path("/private/var/folders/ab/cdefghijk/T/build"),
            "…/T/build"
        );
        let long = short_path("/a/考もなかったから別段恐ろしいとも思わなかったただ彼の掌に");
        assert_eq!(long.chars().count(), 23);
        assert!(long.starts_with('…') && long.ends_with("彼の掌に"));
    }

    #[test]
    fn the_pane_fits_the_window() {
        assert_eq!(docked_width(px(800.), true, (380., 360.)), None);
        assert_eq!(docked_width(px(1179.), false, (380., 360.)), None);
        assert_eq!(docked_width(px(1180.), true, (380., 360.)), Some(px(320.)));
        assert_eq!(docked_width(px(1300.), true, (380., 360.)), Some(px(380.)));
        assert_eq!(docked_width(px(1539.), true, (380., 360.)), Some(px(380.)));
        assert_eq!(docked_width(px(1540.), true, (380., 360.)), Some(px(680.)));
        assert_eq!(docked_width(px(1700.), true, (380., 360.)), Some(px(740.)));
        assert_eq!(docked_width(px(1700.), false, (380., 360.)), Some(px(380.)));
        let scale = crate::UI_SCALE;
        let chat = |w: f32, shell, widths| docked_chat_width(px(w), shell, widths);
        assert_eq!(chat(1700., true, (380., 360.)), 380.);
        let narrowed = f32::from(docked_width(px(2000.), true, (900., 360.)).unwrap()) / scale;
        assert_eq!(chat(2000., true, (900., 360.)), narrowed - 360.);
        assert!(chat(2000., true, (900., 360.)) < 900.);
        assert_eq!(chat(3000., false, (900., 360.)), 900.);
        assert_eq!(chat(800., true, (900., 360.)), 380.);
    }
}
