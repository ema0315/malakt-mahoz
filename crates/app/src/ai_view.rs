//! AI bot とシェルの画面。メインのウィンドウの右にも、別のウィンドウにも出せる。

use std::ops::Range;
use std::time::Duration;

use crate::fonts::MonoFont;
use crate::press::{button, Unpressed};
use gpui_kit::base::{TestSupportExt, TextSelection};
use gpui_kit::component::button::{ButtonRounded, ButtonVariants};
use gpui_kit::component::input::{
    Copy as CopyText, Input, InputEvent, InputState, MoveDown, MoveUp, Textarea, TextareaState,
};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Placement, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::ansi::{self, Color};
use malakt_ai::Effort;

use crate::ai::{
    self, AgentBatch, AttachedFile, Decision, Item, JobState, KeyState, LineKind, RefKind, Run,
    Session, ShellPlace, ShownFile, ShownRef, ToolState,
};
use crate::ai_pick::{AiPicker, Kind, PickerEvent};
use crate::db::{self, Db};
use crate::feel::{self, Grip, Lit};
use crate::render::{app_icon, file_icon, remove_x, workspace_icon};
use crate::scroll::{self, Menus};
use crate::shadow::{Elevate, Elevation};
use crate::shell_keys;
use crate::state::{DropTarget, MainView, Nav};
use crate::term::{self, TermPane};
use crate::{ClearShell, CloseChats, StopAi};
use malakt_core::bots::AiBot;

/// キーの一覧に出す、AI bot のキー。
pub fn chat_help() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Enter", "送信"),
        ("Shift+Enter", "改行"),
        ("↑", "最後の発言を編集（入力欄が空のとき）"),
        ("Ctrl+C", "止める（文字を選んでいればコピー）"),
    ]
}

/// キーの一覧に出す、AI のタブ（シェルの入力行）のキー。
pub fn shell_help() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Enter", "実行"),
        ("↑ ↓", "前に入力したコマンド"),
        ("Ctrl+C", "止める（文字を選んでいればコピー）"),
        ("Ctrl+L", "画面を消す"),
    ]
}

/// 発言を書き直している間の、吹き出しの行の高さ（文字の大きさとの比）。読むときの発言の行と同じにして、
/// 書き直し始めても吹き出しの高さを変えない。
const EDIT_LINE_HEIGHT: f32 = 1.625;

/// 参照する寸法を、画面全体の拡大率に合わせる。
const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

const SHELL_ROW: Pixels = px(20.);
/// 別ウィンドウの上のバーの高さ。
const TITLE_BAR_HEIGHT: Pixels = px(30.);
const TERM_PAD: Pixels = px(12.);
/// ターミナルの文字の大きさ。画面の文字の大きさ（テーマ）に対する比で決める。
/// ウィンドウの中で選んでいる文字（会話の発言や返答）をクリップボードに写す。選んでいなければ何もしない。
/// Markdown は元の書き方でコピーする。
fn copy_chat_selection(window: &mut Window, cx: &mut App) -> bool {
    crate::md_copy::copy_selection(window, cx)
}

/// 会話の発言の右クリックメニュー。文字を選んでいれば「選択をコピー」、そのあとに発言を丸ごと
/// コピーする項目（`whole`）を出す。選んだ文字は開いたときに覚える（メニューを押すと選択が外れるため）。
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
            PopupMenuItem::new("選択をコピー").on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(picked.clone()))
            }),
        )
    })
    .item(PopupMenuItem::new(whole).on_click(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()))
    }))
}

fn term_font(cx: &App) -> Pixels {
    cx.theme().font_size * (13. / 16.)
}
/// ターミナルの色。画面のテーマが明るくても暗くても同じ。
const TERM_BG: u32 = 0x0f1115;
const TERM_FG: u32 = 0xd4d7dd;
const TERM_DIM: u32 = 0x7d8590;
const TERM_PROMPT: u32 = 0x7ee787;
/// 選んだ文字の背景。ターミナルのタブと同じ色。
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

/// プロンプトに出す場所。長いときは、終わりの 2 つだけにして入力する幅を残す。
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
        // フォルダーの名前そのものが長い
        let name: Vec<char> = parts.last().copied().unwrap_or(path).chars().collect();
        let keep = &name[name.len().saturating_sub(22)..];
        format!("…{}", keep.iter().collect::<String>())
    }
}

/// 現れるときの動き。
pub(crate) fn appear() -> Animation {
    Animation::new(APPEAR).with_easing(ease_out_quint())
}

/// [`appear`] の長さ。
const APPEAR: Duration = Duration::from_millis(160);

/// アイコンだけのボタン。名前はホバーで出る。
/// 空の会話で名前を書くときに、名前の右へ広げておく幅。
const NAME_SLACK: f32 = 240.;
/// 空の会話に出す、アイコンと色を選ぶところの幅。
const LOOKS_WIDTH: f32 = 388.;

/// 会話の一覧を左に並べるチャットの幅（拡大率を掛ける前の値）。これより狭いと、チャットの上に左から重ねる。
pub const CHATS_COLUMN_FROM: f32 = 720.;
/// 会話の一覧の幅。
const CHATS_WIDTH: f32 = 260.;
/// 会話の一覧の出入りの長さ。
const CHATS_MOTION_MS: u64 = 200;

fn chats_motion() -> Animation {
    Animation::new(Duration::from_millis(CHATS_MOTION_MS)).with_easing(ease_out_quint())
}

/// チャットの場所に出す一覧。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// アプリが自動で始めた実行の履歴
    Runs,
}

/// 実行 1 回分の中身。失敗の理由と、AI がしたこと。
pub fn run_details(run: &Run, theme: &gpui_kit::component::Theme) -> Div {
    let mut body = col().gap_1().px_3().pb_2().text_xs();
    if let Some(error) = &run.error {
        body = body.child(div().text_color(theme.danger).child(error.clone()));
    }
    for item in &run.items {
        let (text, color) = match item {
            Item::Tool { summary, state } => (
                match state {
                    ToolState::Failed(why) => format!("{summary}: {why}").into(),
                    _ => summary.clone(),
                },
                theme.muted_foreground,
            ),
            // 失敗の理由は、上に出している
            Item::Error(text) if run.error.as_ref() == Some(text) => continue,
            Item::Error(text) => (text.clone(), theme.danger),
            Item::User(text) | Item::Assistant(text) | Item::Notice(text) => {
                (text.clone(), theme.foreground)
            }
            Item::Agent(run) | Item::AgentTalk { run, .. } => (
                format!("{} の会話: {}", run.cli, run.id).into(),
                theme.muted_foreground,
            ),
            // 並列の会話の結果は、自動の実行には出ない
            Item::Thread(_) => continue,
            Item::Agents(batch) => (
                format!("エージェントに並列で頼んだ作業: {} 件", batch.jobs.len()).into(),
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
                    .map(|r| format!("「{}」", r.name))
                    .collect::<String>()
                    .into(),
                theme.foreground,
            ),
            Item::Files(files) => (
                files
                    .iter()
                    .map(|f| format!("「{}」", f.name))
                    .collect::<String>()
                    .into(),
                theme.foreground,
            ),
        };
        body = body.child(div().text_color(color).child(text));
    }
    body
}

/// 貼り付けたものにファイルか画像があれば、チャットに添える。添えたら `true`（文字は貼らない）。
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

/// 貼り付けたファイルのパスと、画像の名前と中身。
pub(crate) type Pasted = (Vec<std::path::PathBuf>, Vec<(String, Vec<u8>)>);

/// 貼り付けたもののファイルと画像（名前と中身）。どちらもなければ `None`。
/// 文字と画像が一緒にあるとき（表計算のセルのコピーなど）は、文字として貼るので `None`。
/// ファイルがあれば、画像は空にする（同じものの絵なので）。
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
                images.push((format!("貼り付けた画像.{ext}"), image.bytes.clone()));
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

/// 入力欄に添えた画像の絵の大きさ。
const CHIP_PICTURE: f32 = 44.;
/// 会話に出す、送った画像の絵の大きさ。
const SENT_PICTURE: f32 = 160.;

/// 入力欄に添えたファイル。画像は絵（押すと大きく見る）、ほかは種類のアイコン。読み込み中は回る印。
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
    // 画像は絵と名前を押すと大きく見る（× は外すだけ）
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
                "ファイルを外す",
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

/// 会話に出す、送ったファイル。画像は絵で出し、押すと大きく見る。ほかは名前で出し、押すとほかのアプリで開く。
fn sent_file(n: usize, file: &ShownFile, session: &Entity<Session>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (path, name, session) = (file.path.clone(), file.name.clone(), session.downgrade());
    let open = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
        if path.exists() {
            cx.open_with_system(&path);
        } else {
            // チャットがもうなければ、知らせる先もない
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

/// AI のタブ（bot が動かしたコマンドやエージェントの出力）を並べて見せ、シェルの場所を見える所に出す。
fn show_ai_shell(window: &mut Window, cx: &mut App) {
    term::shared(cx).update(cx, |terms, cx| terms.show_ai(cx));
    crate::ai_tools::reveal_shell(window, cx);
}

pub(crate) fn icon_button(id: &'static str, icon: &str, tip: &'static str) -> Unpressed {
    button(id).icon(app_icon(icon)).tooltip(tip).ghost().small()
}

/// 入力欄に出す「秘書に聞く」。英字で終わる名前は「AI bot に聞く」と空ける。
pub fn ask_placeholder(name: &str) -> SharedString {
    let gap = if name.ends_with(|c: char| c.is_ascii_alphanumeric()) {
        " "
    } else {
        ""
    };
    format!("{name}{gap}に聞く").into()
}

/// 発言の吹き出しと、返答のカードの丸み。
const BUBBLE: Pixels = px(18.);
/// 入力欄の丸み。1 行のときは両端がまるくなる。
const COMPOSER: Pixels = px(21.);

/// チャットの上のバーの、まるいボタン。真ん中の bot のボタンと形をそろえる。
/// 上のバーのまるいボタンの大きさと、並べるときの間。
const ROUND: Pixels = px(32.);
const ROUND_GAP: Pixels = px(4.);

/// まるを `items` 個並べた幅。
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

/// チャットを右に置いても、タスクの画面に残す幅。これより狭いと、タスクの画面は
/// メニューをたたむ表示になる（`render.rs` の `wide`）。
pub const TASKS_MIN: Pixels = px(860.);
/// 右に置くチャットの、いちばん狭い幅。
const CHAT_MIN: Pixels = px(320.);

/// メインのウィンドウの右に置くときの幅。`None` ならタスクの画面の右に重ねる。
///
/// タスクの画面に `TASKS_MIN` を残せる範囲で広げる。シェルは、チャットの右に
/// 並べる幅があれば右に、なければチャットの下に置く。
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

/// 右に置いたチャットの、実際の幅（拡大率を掛ける前の値）。シェルを右に並べている間は、
/// シェルの分を引いた残り。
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
        // タスクの画面の上に重ねているとき
        None => widths.0.min(ai::CHAT_MIN_WIDTH + 60.),
    }
}

/// シェルをチャットの右に並べる幅があるか。
fn side_by_side(window_width: Pixels, shell_docked: bool, shell: f32) -> bool {
    shell_docked && window_width - TASKS_MIN >= CHAT_MIN + px(shell)
}

/// どこに出しているか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneMode {
    /// メインのウィンドウの右
    Docked,
    /// チャットだけのウィンドウ
    ChatWindow,
    /// シェルだけのウィンドウ
    ShellWindow,
    /// 並列の会話を見るウィンドウ。左に会話の一覧、右に選んだ会話。そこから続きを頼める
    Threads,
    /// タスクの画面のペインに置いた bot。ペインごとに別の会話を持ち、いくつでも並べられる
    Pane,
    /// ペインに置いたターミナル。bot の会話は出さず、シェルのタブだけを出す
    ShellPane,
}

/// 何も描かない小さな view。描き直しを頼むと、それを置いたチャットだけを作り直す
/// （[`crate::part::quiet_redraw`]）。
pub struct Pulse;

impl Render for Pulse {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().absolute().size_0()
    }
}

/// チャットの行が会話から読むもの。会話が変わったら [`AiPane::sync`] で前と比べ、変わった行だけを
/// 描き直す（書きかけの返事が終わる、ツールが終わる、発言が増える、のたびに全部の行を作り直さない）。
#[derive(Default, PartialEq)]
struct ChatSeen {
    /// 発言ごとの、中身・送った時刻・ツールの時間・bot に渡すまでの様子。
    items: Vec<ItemSeen>,
    /// どの行にも関わるもの。変わったら全部の行を描き直す。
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

    /// 前（`self`）から変わった最初の発言。全部の行を描き直すときは `None`。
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

/// AI が書いている途中の返事のカード。チャットとは別の view にして、届いた文字の Markdown を
/// 読み終えるたびに、このカードだけを描き直す（チャットのほかの発言や、外側の画面を作り直さない）。
pub struct Streaming {
    pane: WeakEntity<AiPane>,
}

impl Render for Streaming {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // チャットがもうなければ、出すものもない（ウィンドウを閉じている途中）
        self.pane
            .update(cx, |pane, cx| pane.render_streaming(cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

pub struct AiPane {
    /// 別のウィンドウのチャットを分けたペイン。1 つ目のペインの中身は、このチャット。
    panes: Option<Entity<MainView>>,
    session: Entity<Session>,
    db: Entity<Db>,
    pub mode: PaneMode,
    /// 右に置いているときの、メインの画面。
    main: Option<WeakEntity<MainView>>,
    /// 空の会話で、bot のアイコンと色を選ぶところを開いている。
    face_edit: bool,
    /// 空の会話で、bot の名前を書いている。
    naming: bool,
    /// 空の会話の、bot の名前の入力欄。
    bot_name: Entity<InputState>,
    /// 空の会話の bot のところ。アイコンや色を押したあとも、Esc で閉じられるようにする。
    bot_edit_focus: FocusHandle,
    /// ドラッグしたタスクを落とせる場所。
    pub drops: std::rc::Rc<crate::drops::Surface>,
    focus: FocusHandle,
    shell_focus: FocusHandle,
    /// ターミナルの画面。
    term: Entity<TermPane>,
    /// ブラウザのタブの画面。
    browser: Entity<crate::browser::BrowserPane>,
    /// シェルを、チャットの場所まで広げている。
    pub shell_wide: bool,
    /// 別ウィンドウの上のバーを押している（動かすと、ウィンドウを動かし始める）。
    bar_pressed: bool,
    /// OS に伝えた、別ウィンドウの名前。
    window_title: SharedString,
    /// 入力欄に出している「〇〇に聞く」。bot を替えたら書き直す。
    asking: SharedString,
    /// リアクションのメニューを開いている発言（`items` の位置）。
    reacting: Option<usize>,
    /// その場で書き直している自分の発言（`items` の位置）。
    editing: Option<usize>,
    /// 発言を書き直す入力欄。吹き出しの中に出す。
    edit_input: Entity<TextareaState>,
    input: Entity<TextareaState>,
    /// 設定の行（サービス、モデル、API キーなど）。
    pub settings: Entity<crate::ai_settings::AiSettings>,
    pub settings_open: bool,
    /// サービスとモデルを、検索して選ぶ一覧。
    pub picker: Entity<AiPicker>,
    /// チャットの場所に出している一覧。
    pub side: Option<Side>,
    /// 狭いチャットで、左から重ねて出している会話の一覧。
    pub chats_drawer: bool,
    /// 閉じる動きの途中。終わるまで一覧を描く。
    chats_closing: bool,
    /// ドラッグしているタスクかワークスペースが、この画面の上にある（ほかのウィンドウから来たものも）。
    drop_over: bool,
    /// 会話の一覧を開け閉めした回数（動きの鍵）。
    chats_turns: usize,
    /// 左に並べた一覧を開け閉めした回数（動きの鍵）。
    column_turns: usize,
    /// チャットが、会話の一覧を左に並べられる幅か。描くたびに決める。
    chats_fit: bool,
    chats_focus: FocusHandle,
    /// 会話の一覧を絞る検索欄。
    chats_search: Entity<InputState>,
    /// 実行履歴で、中身を開いている実行。
    run_open: Option<String>,
    /// ドラッグしている境界。
    resize: Option<Resize>,
    /// 開いて見せている、ツール実行のまとまり（最初の行の番号）。
    open_tools: std::collections::HashSet<usize>,
    /// 開いている、エージェントの CLI とのやりとり（CLI の名前と会話の ID）。開いている間は、
    /// チャットの代わりにそのやりとりだけを出す。
    talk: Option<(String, String)>,
    /// AI が動いている間、経過時間を 1 秒ごとに描き直す時計。
    clock: Option<Task<()>>,
    /// チャットの中だけが変わったときに描き直しを頼む先（時計の数字、書きかけの返事）。
    /// チャットに置いた小さな view で、これを描き直すとチャットだけを作り直す。
    pulse: Entity<Pulse>,
    /// 書きかけの返事のカード（[`Streaming`]）。
    streaming: Entity<Streaming>,
    /// チャットの発言の行（[`AiPane::chat_rows`]）。
    rows: std::cell::RefCell<crate::part::Rows<AiPane>>,
    /// 行の頭の番号ごとの、その前に出す日時の区切り。
    row_times: std::cell::RefCell<std::collections::HashMap<usize, i64>>,
    /// チャットの行（最初の発言の番号）を最初に描いた時刻。出てくる動きは、新しく出た行にだけ付ける。
    row_shown: std::cell::RefCell<std::collections::HashMap<usize, std::time::Instant>>,
    /// 行に出す bot の名前。
    row_bot: std::cell::RefCell<SharedString>,
    /// 前に会話が変わったときの、行が読むもの。
    chat_seen: ChatSeen,
    /// 前に会話が変わったときの、外の画面が読むもの（[`AiPane::shown_outside`]）。
    seen_outside: Option<(Option<String>, Option<String>, bool)>,
    /// 並列の会話を見るウィンドウで、見ている会話の変化を追う。
    thread_watch: Vec<Subscription>,
    thread_scroll: ScrollHandle,
    chat_scroll: ScrollHandle,
    /// チャットのスクロールバー。
    chat_bar: Entity<crate::scroll::Bar>,
    /// 上のタブの並び。並びきらないときは横にスクロールする。
    tab_scroll: ScrollHandle,
    /// AI のタブと並びを合わせた場所。広さで、タブをアイコンだけにするかを決める。
    tab_area: std::rc::Rc<std::cell::Cell<Pixels>>,
    /// 最後に見えるところまでスクロールした、見ているタブ。
    tab_shown: std::cell::Cell<Option<Option<u64>>>,
    shell_scroll: UniformListScrollHandle,
    /// シェルの入力行。
    shell_input: Entity<InputState>,
    /// ↑↓ で見ている履歴の位置。`None` は入力中の行。
    history_at: Option<usize>,
    history_draft: String,
    /// 幅で折り返した行（消した行も数えたシェルの行の番号と、その中の範囲）。
    /// 出力が増えたら、増えた分だけを折り返す。
    shell_rows: ansi::Rows,
    /// `shell_rows` を合わせたときの、会話とシェルの版。
    rows_key: (EntityId, u64),
    shell_cols: usize,
    /// シェルの 1 桁の幅と、シェルの画面の左の端。マウスの位置から文字を決める。
    shell_cell: Pixels,
    shell_left: Pixels,
    /// シェルの出力で選んでいる所（始めと今の位置）。ドラッグで選び、Ctrl+C でコピーする。
    shell_sel: Option<(ShellPos, ShellPos)>,
    /// ドラッグで選んでいる途中。
    shell_dragging: bool,
    copied: bool,
    seen: usize,
    /// 最後の発言に付いたリアクションの数と、考え中か。変わったら、いちばん下まで送る。
    seen_tail: (usize, bool),
    /// 前に見た、書きかけの返事の長さ。伸びたら、いちばん下を見ていれば下へ送る。
    seen_streamed: usize,
    /// 書きかけの返事を追っている間の、チャットのスクロールの位置。ユーザーが
    /// スクロールして位置が変わったら、追うのをやめる。
    stream_follow: Option<Pixels>,
    /// 返答の本文から作った、描く Markdown（行の番号ごとに、元の本文と描く文）。
    /// 3 つ目は、issue や PR を探した本文か（タスクが変わったら作り直す）。
    md_cache:
        std::cell::RefCell<std::collections::HashMap<usize, (SharedString, SharedString, bool)>>,
    /// ペインに置いた bot で、最後に描いたときの入力欄の上の行の印（`Session::tray_mark`）。
    tray_mark: u64,
    _subscriptions: Vec<Subscription>,
}

/// 並列の会話を見るウィンドウの名前。
pub const THREADS_TITLE: &str = "並列の会話";

fn now_ms() -> i64 {
    malakt_core::now_ms()
}

/// 並列の会話の様子の印。動いている間は回り、終わるとチェック、失敗は ×。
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

/// シェルの出力の中の位置。行は消した行も数えた番号（[`Session::shell_dropped`] + 番号）、
/// 桁はその行の文字列の中のバイトの位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ShellPos {
    pub line: usize,
    pub byte: usize,
}

/// 選んだ範囲を、前から後ろの順にする。
fn ordered(sel: (ShellPos, ShellPos)) -> (ShellPos, ShellPos) {
    if sel.0 <= sel.1 {
        sel
    } else {
        (sel.1, sel.0)
    }
}

/// 折り返した 1 行（`text` の `range`）の中で、左の端から `x` の所にある文字の境目。
/// 文字の右半分なら、その文字の後ろにする。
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

/// 選んだ範囲の文字。行の間は改行でつなぐ（折り返しただけの所はつながったまま）。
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

/// コマンドの行の頭の印（`$`、`PS>`、`[WSL の Ubuntu] $`）の終わり。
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

/// いくつかの中から 1 つを選ぶボタン。選んでいるものは色とチェックで分かる。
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

/// ドラッグで動かす境界。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resize {
    /// タスクの画面とチャットの間
    Chat,
    /// チャットとシェルの間
    Shell,
}

/// ドラッグしているものの下の AI bot の画面が `old` から `new` に変わった。落とせることを色で出す・消す。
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
        // 閉じた画面には、見せる先がない
        let _ = pane.update(cx, |pane, cx| {
            if pane.drop_over != on {
                pane.drop_over = on;
                cx.notify();
            }
        });
    }
}

/// 上のタブを名前つきで並べるのに、1 つあたりに要る幅。
const TAB_READABLE: f32 = 96.;

impl AiPane {
    pub fn new(
        mode: PaneMode,
        main: Option<WeakEntity<MainView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = ai::shared(cx);
        // 並列の会話を見るウィンドウは、開く会話を見る。なければ、いちばん新しい並列の会話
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
                // 1 行から始め、書いた分だけ伸びる
                .auto_grow(1, 8)
                .placeholder(ask_placeholder("AI bot"))
        });
        let edit_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .submit_on_enter(true)
                .auto_grow(1, 12)
        });
        let settings = cx.new(|cx| crate::ai_settings::AiSettings::new(window, cx));
        let bot_name = cx.new(|cx| InputState::new(window, cx));
        let shell_input = cx.new(|cx| InputState::new(window, cx));
        let chats_search = cx.new(|cx| InputState::new(window, cx).placeholder("検索"));
        let picker = cx.new(|cx| AiPicker::new(session.clone(), "ai-pick-row", window, cx));
        term::shared(cx).update(cx, |terms, cx| terms.load_profiles(cx));

        let mut subscriptions = vec![
            // 中身が変わったら、チャットの行を全部描き直す
            cx.observe_self(|this, _| this.rows.borrow_mut().redraw()),
            cx.observe(&session, |this, _, cx| this.sync(cx)),
            cx.subscribe(&session, |this, _, _: &ai::TextChanged, cx| {
                this.text_changed(cx)
            }),
            // 選ぶところも、会話が変わるたびに描き直しを頼む。チャットの行は描き直さない
            cx.observe(&picker, |this, _, cx| {
                crate::part::quiet_redraw(&this.pulse, cx)
            }),
            // 足したサービスの名前と URL を、すぐ入れられるようにする
            cx.subscribe_in(&picker, window, |this, _, _: &PickerEvent, window, cx| {
                this.settings_open = true;
                this.settings.update(cx, |s, cx| s.focus_custom(window, cx));
                cx.notify();
            }),
            cx.observe(&term::shared(cx), |_, _, cx| cx.notify()),
            cx.observe(&db, |this, _, cx| {
                // issue や PR のチップの行き先は、タスクの題と URL から決まる
                this.md_cache.borrow_mut().retain(|_, (_, _, refs)| !*refs);
                cx.notify()
            }),
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                // Enter で送り、Shift+Enter で改行する
                match event {
                    InputEvent::PressEnter { shift: false, .. } => this.submit(window, cx),
                    InputEvent::Change => {
                        this.absorb_task_links(window, cx);
                        // 考え中は、入力があるかで送信と停止を出し分ける
                        cx.notify();
                    }
                    _ => {}
                }
            }),
            cx.subscribe_in(
                &edit_input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    // Enter とほかの場所を押したときに保存する。Shift+Enter は改行
                    InputEvent::PressEnter { shift: false, .. } | InputEvent::Blur => {
                        this.commit_edit(window, cx)
                    }
                    // 吹き出しの大きさを、書いている文に合わせる
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
            // 設定の画面は、会話が変わるたびに描き直しを頼む。ここで出すのは設定から読んだもの
            // （bot を読めない理由、アイコンを選ぶところ）だけなので、チャットの行は描き直さない
            cx.observe(&settings, |this, _, cx| {
                crate::part::quiet_redraw(&this.pulse, cx)
            }),
            // 会話の一覧を、書いた文字で絞る
            cx.subscribe(&chats_search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &bot_name,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    // Enter で保存して、すぐ話せるように入力欄へ戻る
                    InputEvent::PressEnter { .. } => {
                        this.save_bot_name(cx);
                        this.focus_input(window, cx);
                    }
                    InputEvent::Blur => this.save_bot_name(cx),
                    // 書いた分だけ、名前の幅を変える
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
            // ウィンドウを閉じたら、メインのウィンドウの右に戻す。
            // 終了で閉じるウィンドウは、次の起動で同じ場所に開くので、別ウィンドウのまま覚えておく
            cx.on_release({
                let me = cx.entity_id();
                move |this, cx| {
                    if crate::session::is_quitting(cx) {
                        return;
                    }
                    let (session, mode) = (this.session.clone(), this.mode);
                    cx.defer(move |cx| {
                        if mode == PaneMode::ShellPane {
                            // ターミナルのペインを閉じたら、シェルは閉じた形に戻す。
                            // ほかのペインに移したあとなら、そのまま
                            session.update(cx, |s, cx| {
                                if s.shell_place == ShellPlace::Pane(crate::ipc::view_ref(me, cx)) {
                                    s.set_shell_place(ShellPlace::Closed, cx);
                                }
                            });
                            return;
                        }
                        if mode == PaneMode::Pane {
                            // 答えている途中の会話は、ペインを閉じても終わるまで続く
                            ai::shared(cx).update(cx, |s, cx| s.release_guest(&session, cx));
                            return;
                        }
                        let session = match mode {
                            PaneMode::Threads => ai::shared(cx),
                            _ => session,
                        };
                        session.update(cx, |s, cx| match mode {
                            PaneMode::Threads => s.set_threads(None, None, None, cx),
                            PaneMode::ChatWindow => s.set_chat_window(None, cx),
                            PaneMode::ShellWindow => {
                                if matches!(s.shell_place, ShellPlace::Window(_)) {
                                    s.set_shell_place(ShellPlace::Docked, cx);
                                }
                            }
                            PaneMode::Docked | PaneMode::Pane | PaneMode::ShellPane => {}
                        })
                    });
                }
            }),
        ];
        if mode == PaneMode::Threads {
            // 並列の会話が増えたり終わったりしたら、一覧を描き直す
            subscriptions.push(cx.observe(&shared, |_, _, cx| cx.notify()));
        }
        if mode == PaneMode::Pane {
            // ペインの bot の自動の実行と並列の会話は、共有の会話が持つ。入力欄の上の行が変わったときだけ描き直す
            subscriptions.push(cx.observe(&shared, |this, shared, cx| {
                let mark = shared.read(cx).tray_mark(cx);
                if mark != this.tray_mark {
                    this.tray_mark = mark;
                    cx.notify();
                }
            }));
        }
        // 別ウィンドウの位置と大きさを覚えて、次に開くときに戻す
        let slot = match mode {
            PaneMode::ChatWindow => Some(0),
            PaneMode::ShellWindow => Some(1),
            PaneMode::Docked | PaneMode::Threads | PaneMode::Pane | PaneMode::ShellPane => None,
        };
        if let Some(slot) = slot {
            cx.observe_window_bounds(window, move |this, window, cx| {
                let b = window.bounds();
                let now = Some([
                    f32::from(b.origin.x),
                    f32::from(b.origin.y),
                    f32::from(b.size.width),
                    f32::from(b.size.height),
                ]);
                // 動かしている間はマウスが動くたびに呼ばれるので、覚えるだけにする。
                // 保存は、画面の状態と一緒に 5 分ごとと、終了を始めるとき（`ai::flush`）
                let moved = this
                    .session
                    .update(cx, |s, cx| s.set_window_bounds(slot, now, cx));
                if moved {
                    crate::session::save_soon(cx);
                }
            })
            .detach();
        }
        // キーがあるかを調べる（キーチェーンを読むだけで、通信はしない）
        if !matches!(mode, PaneMode::ShellWindow | PaneMode::ShellPane)
            && session.read(cx).key == KeyState::Unknown
        {
            session.update(cx, |s, cx| s.refresh_key(cx));
        }
        let seen = session.read(cx).shown_items().len();
        // bots のウィンドウは、前に分けていたペインの配置と中身を戻す
        if mode == PaneMode::ChatWindow && session.read(cx).window_panes.is_some() {
            cx.defer_in(window, |this, window, cx| this.restore_panes(window, cx));
        }
        let chat_scroll = ScrollHandle::new();
        // スクロールバーは出る・消える動きのたびに描き直しを頼むので、自分の view にする
        // （チャットの行まで作り直さない）
        let chat_bar = crate::scroll::Bar::new("ai-messages", &chat_scroll, cx);
        let shown_session = session.entity_id();
        Self {
            session,
            db,
            mode,
            main,
            panes: None,
            face_edit: false,
            naming: false,
            bot_name,
            bot_edit_focus: cx.focus_handle(),
            drops,
            focus: cx.focus_handle(),
            shell_focus: cx.focus_handle(),
            term: cx.new(TermPane::new),
            browser: cx.new(|cx| crate::browser::BrowserPane::new(window, cx)),
            shell_wide: false,
            input,
            settings,
            settings_open: false,
            picker,
            side: None,
            chats_drawer: false,
            chats_closing: false,
            drop_over: false,
            chats_turns: 0,
            column_turns: 0,
            chats_fit: false,
            chats_focus: cx.focus_handle(),
            run_open: None,
            resize: None,
            bar_pressed: false,
            window_title: SharedString::default(),
            asking: SharedString::default(),
            reacting: None,
            editing: None,
            edit_input,
            open_tools: std::collections::HashSet::new(),
            talk: None,
            clock: None,
            pulse: cx.new(|_| Pulse),
            streaming: {
                let pane = cx.entity().downgrade();
                cx.new(|_| Streaming { pane })
            },
            rows: Default::default(),
            chat_seen: ChatSeen::default(),
            seen_outside: None,
            row_times: Default::default(),
            row_shown: Default::default(),
            row_bot: Default::default(),
            thread_watch: Vec::new(),
            thread_scroll: ScrollHandle::new(),
            chat_scroll,
            chat_bar,
            tab_scroll: ScrollHandle::new(),
            tab_area: Default::default(),
            tab_shown: std::cell::Cell::new(None),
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
            md_cache: Default::default(),
            tray_mark: 0,
            _subscriptions: subscriptions,
        }
    }

    /// 並列の会話を見るウィンドウで、見る会話を替える。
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
        self.session = session;
        // 行の番号は会話ごとなので、開いていたものと描いた文字を捨てる
        self.open_tools.clear();
        self.talk = None;
        self.reacting = None;
        self.md_cache.borrow_mut().clear();
        self.seen = 0;
        self.sync(cx);
    }

    /// ペインに出す会話を替える。出さなくなった会話は、答え終わっていれば保存して手放す。
    fn set_guest(&mut self, next: Entity<Session>, cx: &mut Context<Self>) {
        let old = self.session.clone();
        // サービスとモデルの一覧は、出している会話のものを選ぶ
        self.picker
            .update(cx, |picker, cx| picker.set_session(next.clone(), cx));
        self.set_thread(next, cx);
        // 同じ会話を選び直したときも、数えた分を戻す
        ai::shared(cx).update(cx, |s, cx| s.release_guest(&old, cx));
        self.chats_drawer = false;
        cx.notify();
    }

    /// ペインに、bot `bot` のいちばん新しい会話を出す。
    pub fn show_bot(&mut self, bot: &str, cx: &mut Context<Self>) {
        let guest = ai::shared(cx).update(cx, |s, cx| s.bot_guest(bot, cx));
        self.set_guest(guest, cx);
    }

    /// ペインに、保存してある会話 `chat` を出す。開けなければ `false`（理由はチャットの上に出す）。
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

    /// ペインの bot と、新しい会話を始める。今の会話は一覧に残る。
    fn new_pane_chat(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.pane_bot(cx) else {
            return;
        };
        let guest = ai::shared(cx).update(cx, |s, cx| s.new_guest(&bot, cx));
        self.set_guest(guest, cx);
    }

    /// 出している会話の bot の ID。
    pub fn pane_bot(&self, cx: &App) -> Option<String> {
        if self.mode == PaneMode::ShellPane {
            return None;
        }
        self.session.read(cx).current_bot(cx).map(|b| b.id).ok()
    }

    /// ペインの入れ物（上のバーの名前、保存する状態）が、このチャットから読むもの。
    pub fn shown_outside(&self, cx: &App) -> (Option<String>, Option<String>, bool) {
        let term = self.is_term();
        (self.pane_bot(cx), (!term).then(|| self.pane_chat(cx)), term)
    }

    /// ペインに置いたターミナル。
    pub fn is_term(&self) -> bool {
        self.mode == PaneMode::ShellPane
    }

    /// ターミナルをこのペインに出す。ほかの場所（チャットの横、別のペイン）に出ていれば、ここへ移す。
    pub fn claim_shell(&mut self, cx: &mut Context<Self>) {
        let me = cx.entity_id();
        let place = self.session.read(cx).shell_place;
        if let ShellPlace::Window(handle) = place {
            // 閉じたあとのウィンドウなら、することがない
            crate::ipc::window_op(handle, crate::ipc::WinOp::Close, cx);
        }
        let me = crate::ipc::view_ref(me, cx);
        self.session
            .update(cx, |s, cx| s.set_shell_place(ShellPlace::Pane(me), cx));
        // 置いたら、続けて打てるように、見ているタブへ移る
        term::shared(cx).update(cx, |terms, cx| {
            let (wanted, ai) = (terms.active_tab().is_some(), terms.active.is_none());
            terms.set_focus(wanted, ai, cx);
        });
    }

    /// 出している会話の ID。
    pub fn pane_chat(&self, cx: &App) -> String {
        self.session.read(cx).chat_id().to_owned()
    }

    // ---- 置き場所によらない bot の会話の操作 ----
    //
    // 右のチャット・bots のウィンドウ・そのペイン・タスクの画面のペインのどこに置いた bot でも、
    // 同じ操作は同じ関数でする（docs/subjects.md）。違うのは会話の入れ物だけで、それはここでだけ見る。
    // 置き場所（`PaneMode`）で機能を分けない。分けると tests/places.rs が止める。

    /// この画面の会話が、ペイン用に作った会話か（`ai::Guest`）。そうでなければ共有の会話。
    /// 置き場所ではなく、会話の入れ物で決まる。
    fn holds_own_chat(&self, cx: &App) -> bool {
        self.session.read(cx).guest
    }

    /// 話す bot を替える。この画面に、その bot の会話を出す。
    fn pick_bot(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.holds_own_chat(cx) {
            self.session.update(cx, |s, cx| s.set_bot(id, cx));
        } else if self.pane_bot(cx).as_deref() != Some(id) {
            self.show_bot(id, cx);
        }
    }

    /// 保存してある会話 `chat` を、この画面に出す。会話は、その会話の bot が続ける。
    fn open_chat_here(&mut self, chat: &str, cx: &mut Context<Self>) {
        if self.holds_own_chat(cx) {
            self.show_chat(chat, cx);
        } else {
            self.session.update(cx, |s, cx| s.open_chat(chat, cx));
        }
    }

    /// 終わった並列の会話（共有の会話の `parallel` の `ix` 番目、会話 `chat`）を、この画面に出す。
    /// 開くと並列の会話の行から外れる。
    fn open_parallel_here(&mut self, ix: usize, chat: &str, cx: &mut Context<Self>) {
        if self.holds_own_chat(cx) {
            self.show_chat(chat, cx);
        } else {
            self.session.update(cx, |s, cx| s.open_parallel(ix, cx));
        }
    }

    /// この画面の bot と、新しい会話を始める。今の会話は一覧に残る。
    fn new_chat_here(&mut self, cx: &mut Context<Self>) {
        if self.holds_own_chat(cx) {
            self.new_pane_chat(cx);
        } else {
            self.session.update(cx, |s, cx| s.clear(cx));
        }
    }

    /// 並列の会話を見るウィンドウで、頼まれた会話に替える。見ていた会話がもう並列の会話に
    /// なければ（メインの会話で開いた、消した）、残っている会話に替える。1 つもなければ `false`。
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
                // 見ている会話は、結果を出し終えても手放さないように伝える
                let id = session.read(cx).chat_id().to_owned();
                shared.update(cx, |s, cx| s.set_threads_open(Some(id), cx));
                self.set_thread(session, cx);
                true
            }
            None => false,
        }
    }

    /// 並列の会話を、別ウィンドウで開く。
    fn open_thread(&mut self, chat: &str, cx: &mut Context<Self>) {
        if let Err(error) = crate::open_threads(chat, cx) {
            ai::shared(cx).update(cx, |s, cx| {
                s.set_error(
                    Some(format!("並列の会話のウィンドウを開けませんでした: {error}").into()),
                    cx,
                )
            });
        }
    }

    /// 経過時間を 1 秒ごとに描き直すか。並列の会話が動いている間も、入力欄の上の時間を進める。
    /// 入力欄の上には出している bot の並列の会話だけが出るので、ほかの bot の並列の会話では描き直さない。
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
            // 並列の会話のウィンドウは、全部の並列の会話の時間を出す
            PaneMode::Threads => true,
            PaneMode::Docked | PaneMode::ChatWindow | PaneMode::Pane => self
                .tray_host(cx)
                .read(cx)
                .parallel_shown_for(session.bot.as_deref(), cx)
                .iter()
                .any(|(_, p)| !p.done),
        }
    }

    /// 入力欄の上の行（自動の実行・並列の会話）を持つ会話。どこに置いた bot の会話も、共有の会話から
    /// その bot の分を読む。並列の会話の中身を見ている画面は、その会話（行はない）。
    fn tray_host(&self, cx: &App) -> Entity<Session> {
        let session = self.session.read(cx);
        if session.worker && !session.guest {
            self.session.clone()
        } else {
            ai::shared(cx)
        }
    }

    /// 境界のドラッグ。`from_right` は、ウィンドウの右端からマウスまでの幅。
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
            // タスクの画面に残す幅より先には広げない
            let room = f32::from(window_width - TASKS_MIN) / crate::UI_SCALE;
            match what {
                // 左の境界。シェルが右に並んでいれば、その分を引いたのがチャットの幅
                Resize::Chat => {
                    let shell = if together { s.shell_width } else { 0. };
                    let (chat, shell_width) = (from_right.min(room) - shell, s.shell_width);
                    s.set_widths(chat, shell_width, cx);
                }
                // チャットとシェルの境界。全体の幅は変えずに、分け方を変える
                Resize::Shell => {
                    let total = s.chat_width + s.shell_width;
                    let shell = from_right.clamp(ai::SHELL_MIN_WIDTH, total - ai::CHAT_MIN_WIDTH);
                    s.set_widths(total - shell, shell, cx);
                }
            }
        });
    }

    /// ドラッグを終える。幅はここで保存される。
    fn finish_resize(&mut self, cx: &mut Context<Self>) {
        if self.resize.take().is_some() {
            self.session.update(cx, |s, cx| s.set_resizing(false, cx));
            cx.notify();
        }
    }

    /// チャットの変化に合わせる。新しい行が出たら、いちばん下まで送る。
    fn sync(&mut self, cx: &mut Context<Self>) {
        self.catch_up(cx);
        let now = ChatSeen::of(self.session.read(cx), cx);
        let changed = self.chat_seen.changed_from(&now);
        self.chat_seen = now;
        let outside = self.shown_outside(cx);
        let outside_changed = self.seen_outside.as_ref() != Some(&outside);
        self.seen_outside = Some(outside);
        if outside_changed {
            cx.notify();
            return;
        }
        // 変わったのが後ろの行だけなら、その行とチャットの外枠だけを描き直す。行に出るものが
        // 変わっていなければ（会話の行に出ないもの、書きかけの返事）、外枠だけを描き直す。
        // ほかの行と、外の画面（ペインの見出しなど）は前の絵を使う
        if let Some(from) = changed {
            self.rows.borrow_mut().redraw_from(from, cx);
        }
        crate::part::quiet_redraw(&self.pulse, cx);
    }

    /// 書きかけの返事やコマンドの出力が伸びた。変わるのはチャットの中だけなので、
    /// 外側の画面は前の絵を使う。
    fn text_changed(&mut self, cx: &mut Context<Self>) {
        self.catch_up(cx);
        crate::part::quiet_redraw(&self.pulse, cx);
    }

    /// 会話の中身に合わせて、スクロールや開いていたものを合わせる。
    fn catch_up(&mut self, cx: &mut Context<Self>) {
        // ペインで話し始めた会話が保存されたら、その会話を覚える
        if let Some(panes) = self.panes.clone() {
            self.remember_panes(&panes, cx);
        }
        let session = self.session.read(cx);
        let items = session.shown_items().len();
        // 最後の返事に付けたリアクションと、考え中の印も、隠れないように見せる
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
        // 書きかけの返事が伸びたら、いちばん下を読んでいるときだけ、続きが見えるように下へ送る
        let streamed = session.streaming.as_ref().map_or(0, String::len);
        // 追っている間は、下へ送っても、送る前の形で描いた回が挟まると、いちばん下から少し
        // ずれる。上へスクロールした（位置が上に動いた）ときだけ、追うのをやめる
        let offset = self.chat_scroll.offset().y;
        let follow = match self.stream_follow {
            Some(before) => offset <= before + px(4.),
            None => offset + self.chat_scroll.max_offset().y <= px(4.),
        };
        let writing = streamed > self.seen_streamed && follow;
        self.seen_streamed = streamed;
        self.stream_follow = (streamed > 0 && follow).then_some(offset);
        if items != self.seen || grew || writing {
            self.chat_scroll.scroll_to_bottom();
        }
        if items < self.seen {
            // 新しいチャットでは、行の番号が最初からになる
            self.open_tools.clear();
            self.talk = None;
            self.md_cache.borrow_mut().clear();
            self.row_shown.borrow_mut().clear();
        }
        if items > 0 {
            // 話し始めたら、空の会話で開いていたものは閉じる
            self.face_edit = false;
            self.naming = false;
        }
        self.seen = items;
        self.follow_shell(cx);
    }

    /// シェルの行を折り返し、いちばん下を見ていれば、新しい行が見えるように下へ送る。
    /// さかのぼって読んでいる間は、新しい出力が来ても動かさない。
    fn follow_shell(&mut self, cx: &App) {
        let follow = self.shell_at_bottom();
        if self.refresh_rows(cx) && follow {
            self.shell_to_bottom();
        }
    }

    fn shell_at_bottom(&self) -> bool {
        let state = self.shell_scroll.0.borrow();
        // いちばん下へ送るのを頼んで、まだ描いていない
        if state.deferred_scroll_to_item.is_some() {
            return true;
        }
        let handle = &state.base_handle;
        handle.offset().y + handle.max_offset().y <= px(4.)
    }

    /// いちばん下へ送る。描くときの最後の行まで送る（描くまでに出力が伸びても、下に残らない）。
    fn shell_to_bottom(&self) {
        if !self.shell_rows.is_empty() {
            self.shell_scroll.scroll_to_bottom();
        }
    }

    /// シェルの行を今の幅で折り返す。増えた行だけを折り返し、前から消えた行は外す。
    /// 変わったら `true`。
    fn refresh_rows(&mut self, cx: &App) -> bool {
        let session = self.session.read(cx);
        let key = (self.session.entity_id(), session.shell_rev);
        if key.0 != self.rows_key.0 {
            // 別の会話の出力。行の番号が合わないので、全部を折り返す
            self.shell_rows.reset();
        }
        let synced = self.shell_rows.sync(
            session.shell_dropped,
            &session.shell,
            |line| line.text.as_ref(),
            self.shell_cols,
        );
        self.rows_key = key;
        // 上へスクロールして読んでいる間は、前の行が消えても、読んでいる行が動かないようにする。
        // 読んでいた行まで消えたときは、そのままの位置にする（いちばん上に引き戻し続けると、
        // 出力が続く間、下へスクロールしても戻れない）
        if synced.dropped > 0 && !self.shell_at_bottom() {
            let handle = self.shell_scroll.0.borrow().base_handle.clone();
            let mut offset = handle.offset();
            let kept = offset.y + SHELL_ROW * synced.dropped as f32;
            if kept <= px(0.) {
                offset.y = kept;
                handle.set_offset(offset);
            }
        }
        synced.changed
    }

    /// 折り返した行 `row` の、左の端から `x` の所。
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

    /// シェルの出力を押した。ドラッグで選び始める。
    fn shell_press(&mut self, row: usize, x: Pixels, cx: &mut Context<Self>) {
        let pos = self.shell_pos(row, x, cx);
        self.shell_sel = pos.map(|pos| (pos, pos));
        self.shell_dragging = pos.is_some();
        cx.notify();
    }

    /// ドラッグで、選ぶ所を広げる。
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

    /// 選んでいる文字。何も選んでいなければ `None`。
    pub fn shell_selection(&self, cx: &App) -> Option<String> {
        let sel = self.shell_sel.filter(|(a, b)| a != b)?;
        let session = self.session.read(cx);
        let lines: Vec<&str> = session.shell.iter().map(|l| l.text.as_ref()).collect();
        let text = selected_text(&lines, session.shell_dropped, sel);
        (!text.is_empty()).then_some(text)
    }

    /// 選んでいる文字をコピーする。選んでいなければ `false`。
    /// 会話の中を押したとき。入力欄にフォーカスがあれば、チャットへ移す。
    /// 返答（TextView）のように自分でフォーカスを取るものを押したときは、そのままにする。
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

    /// シェルの幅から、1 行に入る桁数を決める。
    fn set_shell_width(&mut self, width: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let family = cx.theme().mono_font_family.clone();
        let size = term_font(cx);
        let text = window.text_system();
        let cell = text
            .ch_advance(text.resolve_font(&font(family)), size)
            .unwrap_or(size * 0.6);
        // 全角の字が 2 桁より少し広い書体でも、はみ出さないように 1 桁あける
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

    /// シェルの入力行のコマンドを実行する。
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

    /// ↑↓ で、前に入力したコマンドを入力行に出す。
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
        // コピーできたことを、少しの間ボタンに出す
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1200))
                .await;
            // 画面がもうなければ、戻す先もない
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// ターミナルの画面。
    pub fn term_pane(&self) -> Entity<TermPane> {
        self.term.clone()
    }

    /// 会話の一覧を左に並べているか（広いチャット）。
    fn chats_column(&self, cx: &App) -> bool {
        self.chats_fit && self.session.read(cx).chats_shown
    }

    /// 出入りの動きを付けるか。メインの画面に合わせる。
    fn motion(&self, cx: &App) -> bool {
        self.main
            .as_ref()
            .and_then(|main| main.read_with(cx, |main, _| main.motion).ok())
            .unwrap_or(true)
    }

    /// 履歴のボタン。広いチャットでは一覧を左に並べ、狭いチャットでは左から重ねて出す。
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
            // Esc が一覧に届くようにする
            self.chats_focus.focus(window, cx);
            cx.notify();
        }
    }

    /// 左から重ねた会話の一覧を閉じる。左へ抜ける動きが終わるまでは描いておく。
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
            // チャットを閉じたあとなら、片付けるものがない
            let _ = this.update(cx, |this, cx| {
                if this.chats_turns == turn {
                    this.chats_closing = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 空の会話のアイコンを押した。アイコンと色を選ぶところを開け閉めする。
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

    /// 空の会話の名前を押した。その場で名前を書けるようにする。
    pub fn start_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(bot) = self.session.read(cx).current_bot(cx) else {
            return;
        };
        self.naming = true;
        self.bot_name.update(cx, |s, cx| {
            s.set_value(bot.name, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        cx.notify();
    }

    /// 書いた名前を保存する。空にしたときは、今の名前のまま。
    fn save_bot_name(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.naming) {
            return;
        }
        cx.notify();
        let name = self.bot_name.read(cx).value().trim().to_owned();
        let Ok(bot) = self.session.read(cx).current_bot(cx) else {
            return;
        };
        if name.is_empty() || name == bot.name {
            return;
        }
        self.settings
            .update(cx, |s, cx| s.rename_bot(&bot.id, &name, cx));
    }

    /// Esc。書きかけの名前を捨て、アイコンを選ぶところを閉じる。
    fn cancel_bot_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.naming && !self.face_edit {
            cx.propagate();
            return;
        }
        self.naming = false;
        self.face_edit = false;
        self.focus_input(window, cx);
        cx.notify();
    }

    /// 空の会話の、bot のアイコンと名前。アイコンを押すとアイコンと色を選び、名前を押すとその場で書ける。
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
                gpui_kit::component::tooltip::Tooltip::new("アイコン").build(window, cx)
            })
            .on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.toggle_face_edit(window, cx)),
            )
            .test_support();
        // 読むときと同じ位置・大きさのまま書けるように、書いている名前と同じ幅の箱に入力欄を重ねる
        let shown: SharedString = if self.naming {
            self.bot_name.read(cx).value()
        } else {
            bot.name.clone().into()
        };
        let name =
            div()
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
                        .when(self.naming, |d| d.invisible().whitespace_nowrap())
                        .child(shown),
                )
                .when(self.naming, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            // 変換中の文字が入るように、右へ広げておく
                            .right(px(-NAME_SLACK))
                            .child(
                                Input::new(&self.bot_name)
                                    .id("ai-empty-name-input")
                                    .aria_label("bot の名前")
                                    .appearance(false)
                                    .text_sm()
                                    .px_0()
                                    .py_0()
                                    .h_full(),
                            ),
                    )
                })
                .when(!self.naming, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.text_color(theme.muted_foreground))
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("名前").build(window, cx)
                        })
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.start_naming(window, cx)
                        }))
                })
                .test_support();
        let error = if looks.is_some() {
            // 選ぶところの中に出る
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
            // ほかの場所を押したら、選ぶところを閉じる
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

    /// 設定を閉じてチャットに戻る。書きかけの名前や本文は保存する。
    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings.update(cx, |s, cx| s.save_open(cx));
        }
        self.settings_open = false;
        cx.notify();
    }

    pub fn focus_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |s, cx| s.focus(window, cx));
    }

    /// ドラッグしてきたタスクを、この bot の入力欄に添える。
    pub fn attach_task(&mut self, id: &str, title: SharedString, cx: &mut Context<Self>) {
        self.session
            .update(cx, |s, cx| s.attach_task(id, title, cx));
    }

    /// ドラッグしてきたワークスペースを、この bot の入力欄に添える。
    pub fn attach_workspace(&mut self, id: &str, name: SharedString, cx: &mut Context<Self>) {
        self.session
            .update(cx, |s, cx| s.attach_workspace(id, name, cx));
    }

    /// コメントを、この bot の入力欄に添える。
    pub fn attach_comment(&mut self, id: &str, name: SharedString, cx: &mut Context<Self>) {
        self.session
            .update(cx, |s, cx| s.attach_comment(id, name, cx));
    }

    /// ドラッグしているタスクかワークスペースが、この画面の上にある。
    pub fn drop_over(&self) -> bool {
        self.drop_over
    }

    /// この画面の会話。
    pub fn session(&self) -> &Entity<Session> {
        &self.session
    }

    /// 設定や実行の履歴を開いていれば閉じて会話を出し、入力欄にフォーカスを移す。
    pub fn reveal_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.side = None;
        self.close_settings(cx);
        self.focus_input(window, cx);
    }

    /// ファイルを選んで、入力欄に添える。
    pub fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("添える".into()),
        });
        let session = self.session.clone();
        cx.spawn_in(window, async move |_, cx| {
            let paths = match chosen.await {
                Ok(Ok(Some(paths))) => paths,
                // 選ばずに閉じた
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    session.update(cx, |s, cx| {
                        s.set_error(
                            Some(format!("ファイルを選べませんでした: {error}").into()),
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

    /// OS の音声入力を始める。話した言葉は、OS が入力欄に打ち込む。
    pub fn dictate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |s, cx| s.focus(window, cx));
        if let Err(error) = crate::dictation::start() {
            self.session
                .update(cx, |s, cx| s.set_error(Some(error.into()), cx));
        }
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 貼ってすぐ送っても、リンクはタスクとして添える
        self.absorb_task_links(window, cx);
        let text = self.input.read(cx).value().to_string();
        if self.send_text(&text, cx) {
            self.input.update(cx, |s, cx| s.set_value("", window, cx));
            // 送った発言と返事が見えるように、エージェントとのやりとりからチャットに戻る
            self.talk = None;
        }
    }

    /// 今見ている場所を添えて、AI に送る。
    /// 自分の発言 `ix` を、その場で書き直し始める。
    fn start_edit(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        // ほかの bot が送った指示は、ユーザーの発言ではないので書き直せない
        if session.asked.contains_key(&ix) {
            return;
        }
        let Some(Item::User(text)) = session.items.get(ix) else {
            return;
        };
        let text = text.to_string();
        self.editing = Some(ix);
        self.reacting = None;
        self.edit_input.update(cx, |s, cx| {
            let end = text.len();
            s.set_value(text, window, cx);
            // 続きを書けるように、カーソルは文の終わりに置く
            s.set_selected_range_with_direction(end..end, false, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    /// 書き直した発言を保存する。変わっていれば、bot が読み直して答え直す。
    fn commit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.editing.take() else {
            return;
        };
        let text = self.edit_input.read(cx).value().to_string();
        self.session
            .update(cx, |s, cx| s.edit_message(ix, &text, cx));
        self.end_edit(window, cx);
    }

    /// Esc。書きかけを捨てて、発言を元のままにする。
    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            self.end_edit(window, cx);
        }
    }

    fn end_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 書き直す入力欄にフォーカスが残っていれば、いつもの入力欄へ戻す
        if self.edit_input.read(cx).focus_handle(cx).is_focused(window) {
            self.input.update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }

    fn send_text(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let place = self
            .main
            .as_ref()
            .and_then(|main| main.read_with(cx, |main, _| main.ai_place()).ok())
            // 別ウィンドウのチャットでも、メインのウィンドウで見ている場所を伝える
            .or_else(|| Some(self.session.read(cx).place.clone()).filter(|p| !p.is_empty()))
            .unwrap_or_else(|| "ユーザーは、チャットだけのウィンドウを開いています。".to_owned());
        // アプリ内ブラウザで見ているページ
        let place = match crate::browser::ai_place(cx) {
            Some(page) => format!("{place}\n{page}"),
            None => place,
        };
        // ペイン用の会話は、送る前に今のサービス・モデル・キーを写す（共有の会話なら何もしない）
        let session = self.session.clone();
        ai::shared(cx).update(cx, |s, cx| s.refresh_guest(&session, cx));
        self.session.update(cx, |s, cx| s.send(text, place, cx))
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| s.stop(cx));
    }

    /// 別のウィンドウに出す。
    fn detach(&mut self, what: PaneMode, cx: &mut Context<Self>) {
        match crate::open_ai_window_anywhere(what, cx) {
            // 別のプロセスで開いた。開いたウィンドウが自分で知らせる
            Ok(None) => {}
            Ok(Some(handle)) => self.session.update(cx, |s, cx| match what {
                PaneMode::ChatWindow => s.set_chat_window(Some(handle), cx),
                PaneMode::ShellWindow => s.set_shell_place(ShellPlace::Window(handle), cx),
                PaneMode::Docked | PaneMode::Threads | PaneMode::Pane | PaneMode::ShellPane => {}
            }),
            Err(e) => self.session.update(cx, |s, cx| {
                s.set_error(
                    Some(format!("ウィンドウを開けませんでした: {e}").into()),
                    cx,
                )
            }),
        }
    }

    /// シェルのボタン。閉じていれば開き、開いていれば閉じる。別ウィンドウなら手前に出す。
    /// 開くときは、AI のタブ（bot が動かしたコマンドの出力）を並べて見せる。
    fn toggle_shell(&mut self, cx: &mut Context<Self>) {
        let place = self.session.read(cx).shell_place;
        if place != ShellPlace::Docked {
            term::shared(cx).update(cx, |terms, cx| terms.show_ai(cx));
        }
        match place {
            ShellPlace::Window(handle) => {
                let shown = crate::ipc::window_op(handle, crate::ipc::WinOp::Activate, cx);
                if !shown {
                    // そのウィンドウはもうない
                    self.set_shell_place(ShellPlace::Docked, cx);
                }
            }
            ShellPlace::Docked => self.set_shell_place(ShellPlace::Closed, cx),
            // ペインに置いてあるターミナルは、チャットの横へ移す
            ShellPlace::Closed | ShellPlace::Pane(_) => {
                self.set_shell_place(ShellPlace::Docked, cx)
            }
        }
    }

    /// この会話の AI のタブ（コマンドやエージェントの出力）を開く。右のチャットの会話は、
    /// シェルの場所を見える所に出す。bot のペインの会話は、自分の出力をこのペインのチャットの横に出す。
    fn show_own_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session == ai::shared(cx) {
            show_ai_shell(window, cx);
            return;
        }
        term::shared(cx).update(cx, |terms, cx| terms.show_ai(cx));
        self.set_shell_place(ShellPlace::Docked, cx);
    }

    fn set_shell_place(&mut self, place: ShellPlace, cx: &mut Context<Self>) {
        self.session
            .update(cx, |s, cx| s.set_shell_place(place, cx));
    }

    // ---- 設定 ----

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

    // ---- チャット ----

    /// チャットからタスクを開く。メインのウィンドウに置いたチャットでだけ動く。
    fn open_task(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        crate::in_main(self.main.as_ref(), window, cx, |main, window, cx| {
            main.open_panel(id, window, cx)
        });
    }

    fn run_title(run_kind: ai::RunKind, tasks: &[(String, SharedString)]) -> String {
        let titles: Vec<&str> = tasks.iter().map(|(_, title)| title.as_ref()).collect();
        if titles.is_empty() {
            run_kind.label().to_owned()
        } else {
            format!("{}: {}", run_kind.label(), titles.join("、"))
        }
    }

    /// 入力欄の上に出す、動いている実行と失敗した実行。
    fn render_tray(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
        // 自動の実行と並列の会話は共有の会話が持ち、出しているのと同じ bot の会話にだけ出す。
        // ペインに置いた bot も、ウィンドウのチャットも同じ。ほかの bot の作業は出さない
        let bot = session.bot.clone();
        let host_entity = self.tray_host(cx);
        let host = host_entity.read(cx);
        // アプリが始めた実行は、メインの bot がする
        let autos = host.shows_autos(bot.as_deref(), cx);
        let running: Vec<_> = if autos {
            host.autos_running()
                .into_iter()
                .map(|(kind, tasks)| (Self::run_title(kind, tasks), tasks.first().cloned()))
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
        // 考え中に送った発言は会話に出すので、ここに出すのは会話に出していないもの（自動の実行の間に送ったもの）だけ
        let routing = session.routing_off_chat();
        let queued: Vec<(usize, SharedString)> = session
            .queued
            .iter()
            .enumerate()
            .filter(|(_, q)| !q.in_chat())
            .map(|(ix, q)| (ix, q.text.clone().into()))
            .collect();
        let can_parallel = session.can_parallel();
        // 並列の会話はメインの会話が持つ。結果を元の会話に出し終えたものと、ほかの bot が
        // 頼んだものは、ここには出さない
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
                    // 続きは頼んだ元の会話に入るので、その会話を出しているところでだけ移せる
                    p.movable() && p.origin() == session.chat_id(),
                    worker.chat_id().to_owned(),
                    worker.doing().filter(|_| !p.done),
                    malakt_core::view::chat_elapsed_label(p.elapsed(now)).filter(|_| !p.done),
                )
            })
            .collect();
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
        // アプリが始めた実行は、メインの bot がする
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
                            .child(format!("振り分け中: {}", one_line(text))),
                    ),
            );
        }
        for (ix, text) in queued {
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
                            .child(format!("続き: {}", one_line(&text))),
                    )
                    .when(can_parallel, |el| {
                        el.child(feel::gloss(
                            button(("ai-queued-parallel", ix))
                                .icon(app_icon("split"))
                                .ghost()
                                .xsmall()
                                .tooltip("並列にする")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.session
                                        .update(cx, |s, cx| s.queued_to_parallel(ix, cx));
                                })),
                        ))
                    })
                    .child(feel::gloss(
                        button(("ai-queued-remove", ix))
                            .icon(app_icon("x"))
                            .ghost()
                            .xsmall()
                            .tooltip("取り消す")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session.update(cx, |s, cx| s.unqueue(ix, cx));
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
                .child(div().flex_1().min_w_0().truncate().child({
                    let label = match doing {
                        // 今していることを、題の後ろに出す
                        Some(doing) => format!("並列: {title} ・ {doing}"),
                        None => format!("並列: {title}"),
                    };
                    label
                }))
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
                // 動いている間は、別ウィンドウで中身を見る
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
                            .tooltip("別ウィンドウで開く")
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.open_thread(&chat, cx)),
                            ),
                    ))
                    // 続きは、頼んだ元の会話に入る。ほかの会話（ペインとウィンドウのチャット）では出さない
                    .when(movable, |el| {
                        el.child(feel::gloss(
                            button(("ai-parallel-continue", ix))
                                .icon(app_icon("merge"))
                                .ghost()
                                .xsmall()
                                .tooltip("続きにする")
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
                            .tooltip(if done { "表示を消す" } else { "停止" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tray_host(cx)
                                    .update(cx, |s, cx| s.dismiss_parallel(ix, cx));
                            })),
                    )),
            );
        }
        for (ix, run) in failed.into_iter().enumerate() {
            let detail = run.error.clone().unwrap_or_default();
            let task = run.tasks.first().map(|(id, _)| id.clone());
            let (retry, dismiss) = (run.id.clone(), run.id.clone());
            tray = tray.child(
                line()
                    .bg(theme.danger.opacity(0.12))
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
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(Self::run_title(run.kind, &run.tasks)),
                            )
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(detail.clone())
                                    .build(window, cx)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| match &task {
                                Some(id) => this.open_task(id, window, cx),
                                None => {
                                    this.side = Some(Side::Runs);
                                    cx.notify();
                                }
                            }))
                            .test_support(),
                    )
                    .child(feel::gloss(
                        button(("ai-failed-retry", ix))
                            .icon(app_icon("refresh-cw"))
                            .ghost()
                            .xsmall()
                            .tooltip("もう一度実行")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tray_host(cx)
                                    .update(cx, |s, cx| s.retry_run(&retry, cx));
                            })),
                    ))
                    .child(feel::gloss(
                        button(("ai-failed-dismiss", ix))
                            .icon(app_icon("x"))
                            .ghost()
                            .xsmall()
                            .tooltip("表示を消す")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tray_host(cx)
                                    .update(cx, |s, cx| s.dismiss_run(&dismiss, cx));
                            })),
                    )),
            );
        }
        Some(tray.test_support().into_any_element())
    }

    /// 保存してある会話の一覧。
    fn render_chats(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
        let now = malakt_core::now_ms();
        let mut list = col().gap_1().p_2();
        // 会話の左には、その会話の bot のアイコンを出す。bot が決まっていない会話と、消した bot の
        // 会話は、メインの bot のものにする。読めなければ、もとの印を出す（失敗は bot を使う所で出る）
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
        // 会話の一覧は共有の会話が持ち、どこに置いた bot の画面でも全 bot の会話を出す（左に bot の顔）
        let shared = ai::shared(cx).read(cx);
        let chats: Vec<&ai::ChatInfo> = shared.chats.iter().collect();
        // 検索欄に書いた文字で絞る（題と最後の発言）
        let query = self.chats_search.read(cx).value().trim().to_lowercase();
        let chats: Vec<&ai::ChatInfo> = chats
            .into_iter()
            .filter(|c| {
                query.is_empty()
                    || c.title.to_lowercase().contains(&query)
                    || c.preview.to_lowercase().contains(&query)
            })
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
                        "会話はまだありません"
                    } else {
                        "見つかりません"
                    })
                    .test_support(),
            );
        }
        for (ix, chat) in chats.into_iter().enumerate() {
            let (open, delete) = (chat.id.clone(), chat.id.clone());
            let active = session.chat_id() == chat.id;
            // 裏で動いている会話、ペインで開いて答えている会話、この画面で答えている会話
            let running = shared.chat_running(&chat.id)
                || shared.pane_chat_busy(&chat.id, cx)
                || (active && session.busy);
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
                                // タスクの会話は、タスクの印のまま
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
                                            // 動いている会話（開いていない間も裏で続く）には、時刻の代わりに印を出す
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
                                    // 最後の発言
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
                            .tooltip("会話を消す")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                // 会話の一覧は、共有の会話が持っている
                                ai::shared(cx).update(cx, |s, cx| s.delete_chat(&delete, cx));
                            })),
                    )),
            );
        }
        // 上に検索と bot の追加、その下に bot を並べる。bot は押すと切り替わる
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
                            .aria_label("検索")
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
                icon_button("ai-side-add-bot", "plus", "bot を追加").on_click(cx.listener(
                    |this, _, window, cx| {
                        this.settings_open = true;
                        // 足した bot と、そのまま話せるようにする
                        if let Some(bot) = this.settings.update(cx, |s, cx| s.add_bot(window, cx)) {
                            this.pick_bot(&bot.id, cx);
                        }
                        cx.notify();
                    },
                )),
            ));
        let current = session.current_bot(cx).map(|b| b.id).ok();
        let main_id = main.as_ref().map(|b| b.id.as_str());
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
                    // メインの bot には、右下に星を付ける
                    .child(crate::bot_look::with_main(
                        "ai-side-bot-main",
                        crate::bot_look::face(
                            ("ai-side-bot-face", ix),
                            bot,
                            px(40.),
                            picked && session.busy,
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

    /// アプリが自動で始めた実行の履歴。新しいものが上。
    fn render_runs(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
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
                    .child("実行はまだありません")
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
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .child(Self::run_title(run.kind, &run.tasks)),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(malakt_core::view::format_relative(run.at, now)),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.run_open =
                                        if this.run_open.as_deref() == Some(toggle.as_str()) {
                                            None
                                        } else {
                                            Some(toggle.clone())
                                        };
                                    cx.notify();
                                }))
                                .test_support(),
                        )
                        .when(failed, |d| {
                            d.child(feel::gloss(
                                button(("ai-run-retry", ix))
                                    .icon(app_icon("refresh-cw"))
                                    .ghost()
                                    .xsmall()
                                    .tooltip("もう一度実行")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.session.update(cx, |s, cx| s.retry_run(&retry, cx));
                                    })),
                            ))
                        })
                        .when_some(task, |d, task| {
                            d.child(feel::gloss(
                                button(("ai-run-task", ix))
                                    .icon(app_icon("list-todo"))
                                    .ghost()
                                    .xsmall()
                                    .tooltip("タスクを開く")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_task(&task, window, cx);
                                    })),
                            ))
                        }),
                );
            if opened {
                entry = entry.child(
                    run_details(run, &theme)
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

    /// 入力欄に貼られたタスク・ワークスペース・コメントのリンクを、ドラッグしたときと同じように入力欄に添える。
    /// リンクの文字は入力欄から消す。見つからないリンクは、文字のまま残す。
    fn absorb_task_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let mut found: Vec<(String, SharedString)> = Vec::new();
        let mut workspaces: Vec<(String, SharedString)> = Vec::new();
        let mut comments: Vec<(String, SharedString)> = Vec::new();
        {
            let store = &self.db.read(cx).store;
            for id in malakt_core::tasklink::find(&text) {
                if let Ok(task) = store.task(id) {
                    found.push((id.to_owned(), task.title.into()));
                }
            }
            for id in malakt_core::wslink::find(&text) {
                if let Ok(ws) = store.workspace(id) {
                    workspaces.push((id.to_owned(), ws.name.into()));
                }
            }
            for id in malakt_core::commentlink::find(&text) {
                if let Ok(comment) = store.comment(id) {
                    let name = malakt_core::commentlink::label(&comment.body);
                    comments.push((id.to_owned(), name.into()));
                }
            }
        }
        if found.is_empty() && workspaces.is_empty() && comments.is_empty() {
            return;
        }
        // 添えたものは、リンクの文字を消す
        let (tasks, workspaces, comments) = self.session.update(cx, |s, cx| {
            let tasks: Vec<String> = found
                .into_iter()
                .map(|(id, title)| {
                    s.attach_task(&id, title, cx);
                    malakt_core::tasklink::url(&id)
                })
                .collect();
            let workspaces: Vec<String> = workspaces
                .into_iter()
                .map(|(id, name)| {
                    s.attach_workspace(&id, name, cx);
                    malakt_core::wslink::url(&id)
                })
                .collect();
            let comments: Vec<String> = comments
                .into_iter()
                .map(|(id, name)| {
                    s.attach_comment(&id, name, cx);
                    malakt_core::commentlink::url(&id)
                })
                .collect();
            (tasks, workspaces, comments)
        });
        // 長いリンクから消すと、頭が同じ別の ID のリンクを壊さない
        let mut links: Vec<String> = tasks
            .into_iter()
            .chain(workspaces)
            .chain(comments)
            .collect();
        links.sort_by_key(|link| std::cmp::Reverse(link.len()));
        let mut rest = text;
        for link in &links {
            rest = rest.replace(link.as_str(), "");
        }
        let rest = rest.trim().to_owned();
        self.input.update(cx, |s, cx| s.set_value(rest, window, cx));
        cx.notify();
    }

    /// 発言と返答の本文を描く Markdown にする（日本語まで続いた URL を切る）。発言は、打った改行を
    /// そのまま改行にする。返答は、そのまま書いたタスクへのリンクと、issue や PR の書き方（「issue #3851」
    /// 「ha5ppzohjmvae9xd#2604」）をリンクの形にする（画面でチップになる）。チップの間の「、」は空白にする。
    /// 本文が同じ間は作り直さない（issue や PR のチップは、タスクが変わると作り直す）。
    fn md_text(&self, ix: usize, text: &SharedString, mine: bool, cx: &App) -> SharedString {
        let mut cache = self.md_cache.borrow_mut();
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
            (out, refs)
        };
        let out: SharedString = out.into();
        cache.insert(ix, (text.clone(), out.clone(), refs));
        out
    }

    /// この会話に出てきた GitHub のリンクとリポジトリ。リポジトリを書いていない「issue #12」の行き先にする。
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

    /// 発言と返事に、付いたリアクションと、乗せると出る「リアクションを付ける」ボタンを足す。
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
        // 同じ絵文字は 1 つにまとめ、付けた人の数を出す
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
                None => chips.push((r.emoji.clone(), !r.by_bot, r.by_bot)),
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
                                (true, true) => format!("あなたと {bot_name}").into(),
                                (true, false) => "あなた".into(),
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
                                    // チャットを閉じたあとなら、反映する先がない
                                    let _ = session
                                        .update(cx, |s, cx| s.toggle_reaction(ix, &toggle, cx));
                                })
                                .test_support()
                        }),
                )
        });
        let editing = self.editing == Some(ix);
        let edited = (mine && session.edited.contains(&ix)).then(|| {
            row().justify_end().child(
                div()
                    .id(("ai-edited", ix))
                    .pt_0p5()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("（編集済み）")
                    .test_support(),
            )
        });
        // ほかの bot が送った指示には、編集のボタンを出さない
        let edit = (mine && !editing && !session.asked.contains_key(&ix)).then(|| {
            button(("ai-edit", ix))
                .icon(app_icon("pencil"))
                .ghost()
                .xsmall()
                .rounded_full()
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .tooltip("編集")
                .on_click({
                    let pane = pane.clone();
                    move |_, window, cx| {
                        // チャットを閉じたあとなら、反映する先がない
                        let _ = pane.update(cx, |this, cx| this.start_edit(ix, window, cx));
                    }
                })
        });
        let open = self.reacting == Some(ix);
        let session = self.session.downgrade();
        // 下の発言でも隠れないように、ボタンの上に開く
        let picker = gpui_kit::component::popover::Popover::new(("ai-react-picker", ix))
            .anchor(Anchor::BottomRight)
            .open(open)
            .on_open_change({
                let pane = pane.clone();
                move |open, _, cx| {
                    let open = *open;
                    // チャットを閉じたあとなら、反映する先がない
                    let _ = pane.update(cx, |this, cx| {
                        this.reacting = open.then_some(ix);
                        cx.notify();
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
                    .tooltip("リアクションを付ける")
                    .on_click({
                        let pane = pane.clone();
                        move |_, _, cx| {
                            // チャットを閉じたあとなら、反映する先がない
                            let _ = pane.update(cx, |this, cx| {
                                this.reacting = Some(ix);
                                cx.notify();
                            });
                        }
                    }),
            )
            .content(move |_, _, cx| {
                let theme = cx.theme().clone();
                let (pane, session) = (pane.clone(), session.clone());
                div()
                    .id(("ai-react-menu", ix))
                    .w(px(318.))
                    .max_h(px(300.))
                    .overflow_y_scrollbar()
                    .child(col().gap_2().children(crate::reactions::GROUPS.iter().map(
                        |(name, list)| {
                            col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(*name),
                                )
                                .child(row().flex_wrap().children(list.iter().map(|emoji| {
                                    let (pane, session) = (pane.clone(), session.clone());
                                    let emoji: &'static str = emoji;
                                    crate::reactions::emoji_font(div())
                                        .id(SharedString::from(format!("ai-react-pick-{emoji}")))
                                        .size(px(31.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(feel::md())
                                        .text_lg()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(theme.secondary_hover))
                                        .child(emoji)
                                        .on_click(move |_, _, cx| {
                                            // チャットを閉じたあとなら、反映する先がない
                                            let _ = session.update(cx, |s, cx| {
                                                s.toggle_reaction(ix, emoji, cx)
                                            });
                                            let _ = pane.update(cx, |this, cx| {
                                                this.reacting = None;
                                                cx.notify();
                                            });
                                        })
                                        .test_support()
                                })))
                        },
                    )))
            });
        div()
            .relative()
            .group(group.clone())
            .child(element)
            .children(edited)
            .children(row_of_chips)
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
                        .children(edit)
                        .child(picker),
                )
            })
            .into_any_element()
    }

    /// bot が出した選択肢。押すと、その文を自分の発言として送る。答えたあとは押せず、
    /// 選んだものに印を付ける。
    fn render_choices(
        &self,
        ix: usize,
        options: &[SharedString],
        pane: &WeakEntity<AiPane>,
        cx: &App,
    ) -> AnyElement {
        let session = self.session.read(cx);
        // 返事の本文のすぐ後ろにない選択肢（前の版で残ったもの）は出さない
        if !ai::choices_follow_reply(session.shown_items(), ix) {
            return div().into_any_element();
        }
        let open = session.open_choices() == Some(ix);
        // 答えた選択肢は、すぐ後ろの自分の発言と同じ文のもの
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
                        // チャットを閉じたあとなら、送る先がない
                        let _ = pane.update(cx, |this, cx| this.send_text(&text, cx));
                    }),
            ));
        }
        list.test_support().into_any_element()
    }

    /// エージェントの CLI の返事。区切りの行を押すと、そのエージェントとのやりとりだけを開く。
    /// 返事は引用で出し、その会話の最後の返事には、続きを開くチップを付ける。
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
                        .child(format!("{name} の返事"))
                        .child(app_icon("chevron-right").size_3p5())
                        .on_click(move |_, _, cx| {
                            // チャットを閉じたあとなら、開く先がない
                            let _ = pane.update(cx, |this, cx| {
                                this.talk = Some(key.clone());
                                cx.notify();
                            });
                        })
                        .test_support(),
                ),
            )
            .child(
                div()
                    .id(("ai-talk-reply", ix))
                    .ml_2()
                    .pl_3()
                    .border_l_2()
                    .border_color(theme.border)
                    .text_sm()
                    .child(
                        crate::md_copy::markdown(
                            ("ai-talk-text", ix),
                            self.md_text(ix, reply, false, cx),
                        )
                        .style(crate::render::md_style())
                        .markdown_extensions(crate::task_chip::extensions(self.main.clone()))
                        .on_link_click(crate::browser::on_link),
                    )
                    .test_support()
                    .right_menu({
                        let text = reply.clone();
                        move |menu, window, cx| copy_menu(menu, "返事をコピー", &text, window, cx)
                    }),
            )
            .children(
                last.then(|| {
                    crate::agent_chip::chip(("ai-agent-row", ix), ("ai-agent", ix), run, false, cx)
                })
                .flatten(),
            )
            .into_any_element()
    }

    /// 並列の別の会話の結果。区切りの行を押すと、その会話を別ウィンドウで開く（続きも頼める）。
    /// 結果は引用で出す。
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
            .markdown_extensions(crate::task_chip::extensions(self.main.clone()))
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
                                .child(format!("並列: {}", result.title)),
                        )
                        .children(
                            malakt_core::view::chat_elapsed_label(result.ms)
                                .map(|elapsed| div().flex_none().mono_font(cx).child(elapsed)),
                        )
                        .child(app_icon("picture-in-picture-2").size_3p5().flex_none())
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("別ウィンドウで開く")
                                .build(window, cx)
                        })
                        .on_click(move |_, _, cx| {
                            // チャットを閉じたあとなら、開く元がない
                            let _ = pane.update(cx, |this, cx| this.open_thread(&chat, cx));
                        })
                        .test_support(),
                ),
            )
            .child(
                div()
                    .id(("ai-thread-reply", ix))
                    .ml_2()
                    .pl_3()
                    .border_l_2()
                    .border_color(if failed { theme.danger } else { theme.border })
                    .text_sm()
                    .child(body)
                    .test_support()
                    .right_menu(move |menu, window, cx| {
                        copy_menu(menu, "結果をコピー", &copied, window, cx)
                    }),
            )
            .into_any_element()
    }

    /// 並列の会話の一覧。動いているものは経過時間が進み、押すとその会話に替わる。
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

    /// bot とエージェントの CLI のやりとりだけを並べる。下の「チャットを閉じる」で元のチャットに戻る。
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
                            .markdown_extensions(crate::task_chip::extensions(self.main.clone()))
                            .on_link_click(crate::browser::on_link),
                        )
                        .test_support(),
                );
            chip = crate::agent_chip::chip("ai-talk-agent-row", "ai-talk-agent", run, false, cx);
        }
        list.children(chip).child(
            row().justify_center().pt_3().child(feel::gloss(
                button("ai-talk-close")
                    .label("チャットを閉じる")
                    .outline()
                    .rounded(ButtonRounded::Large)
                    .on_click({
                        let pane = pane.clone();
                        move |_, _, cx| {
                            // チャットを閉じたあとなら、戻る先がない
                            let _ = pane.update(cx, |this, cx| {
                                this.talk = None;
                                cx.notify();
                            });
                        }
                    }),
            )),
        )
    }

    /// 添えて送ったタスクかワークスペース。アイコンと名前のチップで出し、押すと開く。
    /// ワークスペースのアイコンと色は、今のものを出す。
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
            // 1 つの発言に添えられるのは 100 より少ないので、発言ごとに番号が重ならない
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
        let main = self.main.clone();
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
                    RefKind::Task => "タスクを開く",
                    RefKind::Workspace => "ワークスペースを開く",
                    RefKind::Comment => "コメントを開く",
                })
                .build(window, cx)
            })
            .on_click(move |_, window, cx| {
                if !exists {
                    // チャットがもうなければ、知らせる先もない
                    let _ = session.update(cx, |s, cx| s.ref_gone(kind, &name, cx));
                    return;
                }
                crate::in_main(main.as_ref(), window, cx, |main, window, cx| match kind {
                    RefKind::Task => main.open_panel(&id, window, cx),
                    RefKind::Workspace => main.go(Nav::Workspace(id.clone()), cx),
                    RefKind::Comment => main.open_comment(&id, window, cx),
                });
            })
            .test_support()
            .into_any_element()
    }

    /// 考え中に送って会話に出した発言の下に出す、bot に渡すまでの様子。送信待ちの発言は並列にする・取り消すができ、
    /// 並列の会話に回した発言は、押すとその会話を別ウィンドウで開く。
    fn waiting_mark(&self, ix: usize, pane: &WeakEntity<AiPane>, cx: &App) -> Option<AnyElement> {
        let theme = cx.theme();
        let session = self.session.read(cx);
        let waiting = session.waiting_at(ix, cx)?;
        let can_parallel = session.can_parallel();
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
                .child("振り分け中")
                .test_support(),
            ai::Waiting::Unread => line()
                .id(("ai-waiting", ix))
                .child(app_icon("circle-alert").size_3p5())
                .child("未送信")
                .test_support(),
            ai::Waiting::Queued(_) => line()
                .id(("ai-waiting", ix))
                .child(app_icon("clock").size_3p5())
                .child("送信待ち")
                .when(can_parallel, |el| {
                    let session = self.session.clone();
                    el.child(feel::gloss(
                        button(("ai-waiting-parallel", ix))
                            .icon(app_icon("split"))
                            .ghost()
                            .xsmall()
                            .tooltip("並列にする")
                            .on_click(move |_, _, cx| {
                                session.update(cx, |s, cx| s.waiting_to_parallel(ix, cx));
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
                            .tooltip("取り消す")
                            .on_click(move |_, _, cx| {
                                session.update(cx, |s, cx| s.cancel_waiting(ix, cx));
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
                        .child(div().min_w_0().truncate().child(format!("並列: {title}")))
                        .child(app_icon("picture-in-picture-2").size_3p5().flex_none())
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("別ウィンドウで開く")
                                .build(window, cx)
                        })
                        .on_click(move |_, _, cx| {
                            // チャットを閉じたあとなら、開く元がない
                            let _ = pane.update(cx, |this, cx| this.open_thread(&chat, cx));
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
                                .tooltip("続きにする")
                                .on_click(move |_, _, cx| {
                                    session.update(cx, |s, cx| s.waiting_back(ix, cx));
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
            Item::Agent(run) => {
                crate::agent_chip::chip(("ai-agent-row", ix), ("ai-agent", ix), run, false, cx)
                    .unwrap_or_else(|| div().into_any_element())
            }
            Item::AgentTalk { run, reply, .. } => self.render_talk(ix, run, reply, pane, cx),
            Item::Agents(batch) => self.render_agents(ix, batch, cx),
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
                            // 吹き出しの色の上では、キャレットと選んだ所が見えない。書いている間は
                            // 地の色にして、枠で吹き出しの形を残す（文字の大きさと位置は変えない）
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
                            // 見えない写しで、吹き出しを書いている文と同じ大きさにする。
                            // 入力欄は、その上に重ねる
                            .child(
                                div()
                                    .min_w(px(24.))
                                    .line_height(relative(EDIT_LINE_HEIGHT))
                                    .opacity(0.)
                                    .child(SharedString::from(format!("{value}\u{200b}"))),
                            )
                            .child(
                                div()
                                    .id(("ai-user-edit", ix))
                                    .absolute()
                                    // 入力欄の行は少し低いので、1 行の発言が同じ高さに来るように下げる
                                    .top(px(1.))
                                    .bottom_0()
                                    .left(px(6.))
                                    // 入力欄はキャレットの分だけ早く折り返すので、右の余白まで使う
                                    .right(px(-4.))
                                    .child(
                                        Textarea::new(&self.edit_input).appearance(false).text_sm(),
                                    )
                                    .test_support(),
                            )
                            // Esc は、書きかけを捨てる。チャットは閉じない
                            .on_action({
                                let pane = pane.clone();
                                move |_: &crate::Dismiss, window, cx| {
                                    // チャットを閉じたあとなら、取り消す先がない
                                    let _ =
                                        pane.update(cx, |this, cx| this.cancel_edit(window, cx));
                                }
                            })
                            .on_action({
                                let pane = pane.clone();
                                move |_: &gpui_kit::base::actions::Cancel, window, cx| {
                                    // チャットを閉じたあとなら、取り消す先がない
                                    let _ =
                                        pane.update(cx, |this, cx| this.cancel_edit(window, cx));
                                }
                            }),
                    )
                    .into_any_element()
            }
            Item::User(text) => {
                // ほかの bot が送った指示には、送った bot の名前を出す
                let from = self.session.read(cx).asked.get(&ix).cloned();
                let bubble = row().justify_end().child(
                    div()
                        .id(("ai-user", ix))
                        .max_w(relative(0.85))
                        .px_4()
                        .py_2()
                        .rounded(BUBBLE)
                        .bg(theme.primary)
                        .text_color(theme.primary_foreground)
                        .text_sm()
                        // 返事と同じ Markdown。ドラッグで選んでコピーできる。`style` を付けると文字の色が
                        // テーマのものに戻るので付けない（リンク・コード・選んだ所の色は、吹き出しの
                        // 文字の色から決まる）
                        .child(
                            crate::md_copy::markdown(
                                ("ai-user-text", ix),
                                self.md_text(ix, text, true, cx),
                            )
                            .on_link_click(crate::browser::on_link),
                        )
                        .test_support()
                        // 右クリックで、選んだ所か発言を丸ごとコピーする
                        .right_menu({
                            let text = text.clone();
                            let pane = pane.clone();
                            let asked = from.is_some();
                            move |menu, window, cx| {
                                let pane = pane.clone();
                                let menu = copy_menu(menu, "発言をコピー", &text, window, cx);
                                if asked {
                                    return menu;
                                }
                                menu.item(PopupMenuItem::new("編集").on_click(
                                    move |_, window, cx| {
                                        // チャットを閉じたあとなら、反映する先がない
                                        let _ = pane
                                            .update(cx, |this, cx| this.start_edit(ix, window, cx));
                                    },
                                ))
                            }
                        }),
                );
                // 考え中に送った発言は、bot に渡すまでの様子を下に出す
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
            // AI の返答は、ペインの幅いっぱいの角の丸いカードに出す
            Item::Assistant(text) => row()
                .items_start()
                .child(
                    div()
                        .id(("ai-assistant", ix))
                        .flex_1()
                        .min_w_0()
                        .px_4()
                        .py_3()
                        .rounded(BUBBLE)
                        .bg(theme.secondary)
                        .text_sm()
                        // ドラッグで選んでコピーできる
                        .child(
                            crate::md_copy::markdown(
                                ("ai-text", ix),
                                self.md_text(ix, text, false, cx),
                            )
                            .style(crate::render::md_style())
                            .markdown_extensions(crate::task_chip::extensions(self.main.clone()))
                            .on_link_click(crate::browser::on_link),
                        )
                        .test_support()
                        // 右クリックで、選んだ所か回答を丸ごとコピーする
                        .right_menu({
                            let text = text.clone();
                            move |menu, window, cx| {
                                copy_menu(menu, "回答をコピー", &text, window, cx)
                            }
                        }),
                )
                .into_any_element(),
            Item::Tool { summary, state } => {
                let (mark, color, detail): (&str, Hsla, Option<SharedString>) = match state {
                    ToolState::Running => ("…", theme.muted_foreground, None),
                    ToolState::Done => ("✓", theme.success, None),
                    ToolState::Failed(e) => ("×", theme.danger, Some(e.clone())),
                    ToolState::Denied => ("×", theme.muted_foreground, Some("拒否しました".into())),
                };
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
                    .into_any_element()
            }
            // アプリからの知らせは、真ん中に小さく
            Item::Notice(text) => row()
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
                        .map(|d| match crate::ai::stopped_parts(text) {
                            // 中止の知らせは、実行時間の数字を等幅で並べる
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
                        .test_support(),
                )
                .into_any_element(),
            Item::Error(text) => div()
                .id(("ai-error", ix))
                .px_2()
                .py_1()
                .rounded(feel::md())
                .bg(theme.danger)
                .text_color(theme.danger_foreground)
                .text_sm()
                .child(
                    crate::render::selectable_text(("ai-error-text", ix), text.clone(), cx)
                        .selection_color(theme.danger_foreground.opacity(0.35)),
                )
                .test_support()
                .into_any_element(),
        }
    }

    /// 並列で頼んだ作業の進み具合。作業の名前を押すとタスクが開き、終わった作業には
    /// 会話の続きを開くボタンが付く。
    fn render_agents(&self, ix: usize, batch: &AgentBatch, cx: &App) -> AnyElement {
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
        for (label, n) in [("実行中", running), ("待ち", waiting), ("失敗", failed)] {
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
                            .child(format!("エージェント {settled} / {total}"))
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
            // まとまりごとに番号が重ならないようにする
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
                // 実行中は、時計が進むたびにこの行を描き直す
                let ended = job.ended.unwrap_or_else(crate::part::live_now_ms);
                malakt_core::view::chat_elapsed_label(ended - began)
            });
            let title = div()
                .id(("ai-agent-job", key))
                .min_w_0()
                .truncate()
                .child(job.title.clone());
            let title = {
                let main = self.main.clone();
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
                        gpui_kit::component::tooltip::Tooltip::new("タスクを開く").build(window, cx)
                    })
                    .on_click(move |_, window, cx| {
                        if !exists {
                            // チャットがもうなければ、知らせる先もない
                            let _ =
                                session.update(cx, |s, cx| s.ref_gone(RefKind::Task, &name, cx));
                            return;
                        }
                        crate::in_main(main.as_ref(), window, cx, |main, window, cx| {
                            main.open_panel(&id, window, cx)
                        });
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

    /// ツールの行（続けて実行したものは 1 つにまとめる）。押すと、1 つずつの中身が開く。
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
        // コマンドやエージェントへの依頼の出力は、その会話の AI のタブに出ている。見たいときだけ開く。
        // 並列の会話を見るウィンドウには、シェルを出す場所がない
        let in_shell = self.mode != PaneMode::Threads
            && tools.iter().any(|item| match item {
                Item::Tool { summary, .. } => malakt_ai::tools::shows_in_shell(summary),
                _ => false,
            });
        let (shell_from, menu_from) = (pane.clone(), pane.clone());
        // 畳んだ行に出すのは 1 行目だけ（改行のあるコマンドで行が増えないように）
        let last: SharedString = match tools.last() {
            Some(Item::Tool { summary, .. }) => summary
                .lines()
                .next()
                .unwrap_or_default()
                .to_string()
                .into(),
            _ => SharedString::default(),
        };
        // かかった時間は、最初のツールを始めてから最後のツールが終わるまで（実行中は今まで）
        let spans: Vec<(i64, Option<i64>)> = {
            let session = self.session.read(cx);
            (start..start + tools.len())
                .filter_map(|ix| session.tool_spans.get(&ix).copied())
                .collect()
        };
        let elapsed = spans.iter().map(|span| span.0).min().and_then(|began| {
            let ended = spans
                .iter()
                // 実行中は、時計が進むたびにこの行を描き直す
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
                            .child(format!("ツール {} 件", tools.len())),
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
                                .icon(app_icon("square-terminal"))
                                .tooltip("ターミナルで見る")
                                .ghost()
                                .xsmall()
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    // チャットを閉じたあとなら、開く先がない
                                    let _ = shell_from
                                        .update(cx, |this, cx| this.show_own_shell(window, cx));
                                }),
                        ))
                    })
                    .on_click(move |_: &ClickEvent, _, cx| {
                        // チャットを閉じたあとなら、開く先がない
                        let _ = pane.update(cx, |this, cx| {
                            if !this.open_tools.remove(&start) {
                                this.open_tools.insert(start);
                            }
                            cx.notify();
                        });
                    })
                    .test_support()
                    .map(|d| {
                        if !in_shell {
                            return d.into_any_element();
                        }
                        d.right_menu(move |menu, _, _| {
                            let from = menu_from.clone();
                            menu.item(
                                PopupMenuItem::new("ターミナルで見る")
                                    .icon(app_icon("square-terminal"))
                                    .on_click(move |_, window, cx| {
                                        // チャットを閉じたあとなら、開く先がない
                                        let _ = from
                                            .update(cx, |this, cx| this.show_own_shell(window, cx));
                                    }),
                            )
                        })
                        .into_any_element()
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

    /// サービス・モデル・effort を、押してその場で選ぶボタン。
    fn render_pills(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let session = self.session.read(cx);
        let provider = session.provider;
        let model = session.model().to_owned();
        let effort = session.effort;
        let pane = cx.entity().downgrade();
        // 乗せたときの面が文字に詰まらないよう、ボタンの内側を広めに取る。
        // 名前は上の入力欄に重ならないよう、右に出す
        let pill = |id: &'static str, label: SharedString, tip: SharedString| {
            button(id)
                .ghost()
                .small()
                .h(px(28.))
                .px_2p5()
                .label(label)
                .dropdown_caret(true)
                .tooltip(tip)
                .tooltip_placement(Placement::Right)
        };
        let mut pills = Vec::new();
        let open = self.picker.read(cx).open();
        let focus = self.picker.read(cx).focus_handle(cx);
        // 押すと、検索できる一覧が上に開く
        let picker = |id: &'static str, kind: Kind, trigger: Unpressed| {
            let (shown, changed) = (self.picker.clone(), self.picker.downgrade());
            gpui_kit::component::popover::Popover::new(id)
                .anchor(Anchor::BottomLeft)
                .open(open == Some(kind))
                .track_focus(&focus)
                .p_0()
                .w(px(280.))
                // ボタンを押す、外を押す、Esc で、ポップオーバーが開け閉めを知らせる
                .on_open_change(move |open, window, cx| {
                    let open = *open;
                    // チャットを閉じたあとなら、開け閉めする一覧もない
                    let _ = changed.update(cx, |picker, cx| {
                        if open {
                            picker.show(kind, window, cx);
                        } else {
                            picker.hide(kind, cx);
                        }
                    });
                })
                // 開け閉めはポップオーバーがする
                .trigger(trigger.on_click(|_, _, _| {}))
                .content(move |_, _, _| shown.clone().into_any_element())
        };
        pills.push(
            picker(
                "ai-pick-provider-menu",
                Kind::Service,
                pill(
                    "ai-pick-provider",
                    provider.label().into(),
                    "サービス".into(),
                ),
            )
            .into_any_element(),
        );
        pills.push({
            // 名前を出し、ID はホバーで出す
            let (shown, tip): (SharedString, SharedString) = if !model.is_empty() {
                (session.model_label(&model), model.clone().into())
            } else if provider.compat().is_some() {
                ("未選択".into(), "モデル".into())
            } else {
                ("標準のモデル".into(), "モデル".into())
            };
            div()
                .min_w_0()
                .overflow_hidden()
                .child(picker(
                    "ai-pick-model-menu",
                    Kind::Model,
                    pill("ai-pick-model", shown, tip),
                ))
                .into_any_element()
        });
        if provider.supports_effort() {
            let allowed = Effort::ALL.map(|e| session.effort_allowed(e));
            pills.push(
                pill("ai-pick-effort", effort.label().into(), "考える深さ".into())
                    .pop_menu_at(Anchor::BottomLeft, move |mut menu, _, _| {
                        for (e, allowed) in Effort::ALL.into_iter().zip(allowed) {
                            let pane = pane.clone();
                            menu = menu.item(
                                // 選べない値は、文字を薄くして押せなくする
                                (if allowed {
                                    PopupMenuItem::new(e.label())
                                } else {
                                    PopupMenuItem::element(move |_, cx| {
                                        div()
                                            .text_color(cx.theme().muted_foreground.opacity(0.5))
                                            .child(e.label())
                                    })
                                })
                                .checked(e == effort)
                                // 今のモデルで選べない値は押せない
                                .disabled(!allowed)
                                .on_click(move |_, _, cx| {
                                    let _ = pane.update(cx, |this, cx| {
                                        this.session.update(cx, |s, cx| s.set_effort(e, cx));
                                    });
                                }),
                            );
                        }
                        menu
                    })
                    .into_any_element(),
            );
        }
        pills
    }

    /// 上のバーの、今の bot。押すと bot を選ぶメニューが開く。考えている間は bot が動く。
    fn bot_picker(
        &self,
        bot: Option<&AiBot>,
        bots: &[AiBot],
        busy: bool,
        pane: WeakEntity<AiPane>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let name: SharedString = bot.map_or("AI bot".into(), |b| b.name.clone().into());
        let current = bot.map(|b| b.id.clone());
        let bots: Vec<AiBot> = bots.to_vec();
        let main = db::shared(cx)
            .read(cx)
            .store
            .main_ai_bot()
            .map(|b| b.id)
            .ok();
        let face = match bot {
            // メインの bot なら、顔の右下に星を付ける
            Some(bot) => crate::bot_look::with_main(
                "ai-bot-pick-main",
                crate::bot_look::face("ai-bot-face", bot, px(24.), busy, cx),
                px(24.),
                main.as_deref() == Some(bot.id.as_str()),
                cx,
            ),
            None => app_icon("bot").size_4().into_any_element(),
        };
        // まるい顔と名前の、まるいボタン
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
            .tooltip("bot を選ぶ")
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
                                // メインの bot には星を付ける
                                .when(is_main, |d| d.child(crate::bot_look::main_star()))
                        })
                        .checked(current.as_deref() == Some(bot.id.as_str()))
                        .on_click(move |_, _, cx| {
                            // チャットを閉じたあとなら、反映する先がない
                            let _ = pane.update(cx, |this, cx| this.pick_bot(&id, cx));
                        }),
                    );
                }
                let (add, edit) = (pane.clone(), pane.clone());
                let editing = current.clone();
                menu.separator()
                    .item(
                        PopupMenuItem::new("bot を追加")
                            .icon(app_icon("plus"))
                            .on_click(move |_, window, cx| {
                                let _ = add.update(cx, |this, cx| {
                                    this.settings_open = true;
                                    // メニューから足した bot と、そのまま話せるようにする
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
                        PopupMenuItem::new("bot を編集")
                            .icon(app_icon("square-pen"))
                            .on_click(move |_, window, cx| {
                                let editing = editing.clone();
                                let _ = edit.update(cx, |this, cx| {
                                    this.settings_open = true;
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

    /// 書きかけの返事のカード（[`Streaming`] が描く）。
    fn render_streaming(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
        let n = session.shown_items().len();
        let Some(text) = session
            .streaming
            .as_ref()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
        else {
            return div().into_any_element();
        };
        let text: SharedString = text.to_owned().into();
        row()
            .items_start()
            .child(
                div()
                    .id("ai-streaming")
                    .flex_1()
                    .min_w_0()
                    .px_4()
                    .py_3()
                    .rounded(BUBBLE)
                    .bg(theme.secondary)
                    .text_sm()
                    .child(
                        crate::md_copy::markdown(("ai-text", n), self.md_text(n, &text, false, cx))
                            .style(crate::render::md_style())
                            .markdown_extensions(crate::task_chip::extensions(self.main.clone()))
                            .on_link_click(crate::browser::on_link),
                    )
                    .test_support(),
            )
            .into_any_element()
    }

    /// チャットの発言の行。行ごとに描き、時計が進んだ行やホバーした行だけを描き直す
    /// （長い会話でも、経過時間が進むたびに全部の発言を作り直さない）。
    fn chat_rows(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.talk.is_some() {
            return None;
        }
        *self.row_bot.borrow_mut() = self
            .session
            .read(cx)
            .current_bot(cx)
            .ok()
            .map_or("AI bot".into(), |b| b.name.into());
        // 行の頭の番号と、その前に出す日時の区切り
        let plan: Vec<(usize, Option<i64>)> = {
            let session = self.session.read(cx);
            let items = session.shown_items();
            let mut plan = Vec::new();
            let mut last_at = None;
            let mut ix = 0;
            while ix < items.len() {
                // 間があいた発言の前に、日時の区切りを出す
                let mut time = None;
                if let Some(&at) = session.item_times.get(&ix) {
                    if malakt_core::view::chat_time_break(last_at, at) {
                        time = Some(at);
                    }
                    last_at = Some(at);
                }
                plan.push((ix, time));
                // 続けて実行したツールは 1 つの行にまとめる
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
        let mut rows = self.rows.borrow_mut();
        rows.begin(Some(&self.chat_scroll));
        let placed: Vec<AnyElement> = plan
            .iter()
            .enumerate()
            .map(|(n, (start, _))| rows.place(n, *start, Self::draw_row, cx))
            .collect();
        (!placed.is_empty()).then(|| rows.list(placed).gap_2().into_any_element())
    }

    /// `start` 番目の発言から始まる行（続けて実行したツールは 1 つにまとめる）。
    fn draw_row(&mut self, start: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
        // 新しく出た行だけ、ふわっと出す。遠い行は空きにしているので、スクロールで見えるところへ
        // 戻った行は描き直すが、出てくる動きはもう付けない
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

    fn render_chat(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        // 空の会話でアイコンを押したときの、アイコンと色を選ぶところ
        let mut looks = self
            .face_edit
            .then(|| self.session.read(cx).current_bot(cx).ok())
            .flatten()
            .map(|bot| self.settings.update(cx, |s, cx| s.bot_looks(&bot, cx)));
        let rows = self.chat_rows(cx);
        let session = self.session.read(cx);
        let busy = session.busy;
        let typed = !self.input.read(cx).value().trim().is_empty();
        let auto_run = session.auto_run;
        let shell_label = match session.shell_place {
            ShellPlace::Closed => "シェルを開く",
            ShellPlace::Docked => "シェルを閉じる",
            ShellPlace::Window(_) | ShellPlace::Pane(_) => "シェルを表示",
        };
        let mode = self.mode;
        let pane = cx.entity().downgrade();
        let pane_for_picker = pane.clone();
        // 今の会話の bot。読めなければ、名前だけの bot として出し、上に理由を出す
        let (bot, bots, bot_error) = {
            let store = &self.db.read(cx).store;
            match session
                .current_bot(cx)
                .and_then(|bot| Ok((bot, store.ai_bots().map_err(|e| e.to_string())?)))
            {
                Ok((bot, bots)) => (Some(bot), bots, None),
                Err(error) => (None, Vec::new(), Some(SharedString::from(error))),
            }
        };
        let close = (mode == PaneMode::Docked).then(|| {
            feel::gloss(
                round_button("ai-close", "x", "閉じる", cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(main) = &this.main {
                            // メインの画面がもうなければ、閉じる先もない
                            let _ = main.update(cx, |main, cx| {
                                main.ai_open = false;
                                cx.notify();
                            });
                            this.session.update(cx, |s, cx| s.set_open(false, cx));
                        }
                    },
                )),
            )
        });
        let bar = || {
            row()
                .flex_none()
                .h_10()
                .pl_3()
                .pr_2()
                .gap_0p5()
                .border_b_1()
                .border_color(theme.border)
        };
        // オート実行の印。ほかのボタンと同じ大きさのまる。名前は乗せたときに出す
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
                    gpui_kit::component::tooltip::Tooltip::new("オート実行").build(window, cx)
                })
                .test_support()
        });
        // 右に並ぶまるの数。左右をこの幅より狭くしない（狭いときは bot のボタンが縮む）
        let right_items = 2 + usize::from(badge.is_some()) + usize::from(close.is_some());
        // 設定・会話・実行履歴を開いている間の右上の × は、その画面を閉じてチャットに戻る。
        // チャットごと閉じる × と同じ場所に出すので、設定を終えて押してもチャットは消えない
        let sub_close = || {
            feel::gloss(
                round_button("ai-sub-close", "x", "閉じる", cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.close_settings(cx);
                        this.side = None;
                        cx.notify();
                    },
                )),
            )
        };
        let header =
            if mode == PaneMode::Threads {
                // 見ている並列の会話の題と、進み具合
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
            } else if self.settings_open {
                // 設定の間は、戻るボタンと「設定」だけにする
                bar()
                    .pl_2()
                    .child(feel::gloss(
                        icon_button("ai-settings-toggle", "arrow-left", "チャットに戻る")
                            .on_click(cx.listener(|this, _, _, cx| this.close_settings(cx))),
                    ))
                    .child(div().flex_1().min_w_0().pl_1().text_sm().child("AI の設定"))
                    .children(badge)
                    .child(sub_close())
            } else if let Some(side) = self.side {
                bar()
                    .pl_2()
                    .child(feel::gloss(
                        icon_button("ai-side-back", "arrow-left", "チャットに戻る").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.side = None;
                                cx.notify();
                            }),
                        ),
                    ))
                    .child(div().flex_1().min_w_0().pl_1().text_sm().child(match side {
                        Side::Runs => "AI の実行履歴",
                    }))
                    .children(badge)
                    .child(sub_close())
            } else {
                // 左に会話の一覧、真ん中に bot、右に新しいチャットとメニュー。
                // 左右を同じ幅にして、bot のボタンをバーの真ん中に置く
                let side = |items: usize| {
                    row()
                        .flex_1()
                        .flex_shrink_0()
                        .min_w(round_row(items))
                        .gap(ROUND_GAP)
                };
                let menu = round_button("ai-menu", "ellipsis", "メニュー", cx).pop_menu_at(
                    Anchor::TopRight,
                    move |menu, _, _| {
                        let item = |label: &'static str,
                                icon: &str,
                                run: fn(&mut AiPane, &mut Window, &mut Context<AiPane>)| {
                        let pane = pane.clone();
                        PopupMenuItem::new(label).icon(app_icon(icon)).on_click(
                            move |_, window, cx| {
                                // チャットを閉じたあとなら、反映する先がない
                                let _ = pane.update(cx, |this, cx| run(this, window, cx));
                            },
                        )
                    };
                        let menu = menu.item(item("設定", "settings", |this, _, cx| {
                            this.settings_open = true;
                            cx.notify();
                        }));
                        let history = item("AI の実行履歴", "list-todo", |this, _, cx| {
                            this.side = Some(Side::Runs);
                            cx.notify();
                        });
                        // ペインの会話では、シェルと別ウィンドウは、ペインのバーとメニューから
                        if mode == PaneMode::Pane {
                            return menu.item(history);
                        }
                        menu.item(item(shell_label, "terminal", |this, _, cx| {
                            this.toggle_shell(cx)
                        }))
                        .item(if mode == PaneMode::ChatWindow {
                            item(
                                "メインウィンドウに戻す",
                                "panel-right",
                                |_, window, _| window.remove_window(),
                            )
                        } else {
                            item(
                                "別ウィンドウで開く",
                                "picture-in-picture-2",
                                |this, _, cx| this.detach(PaneMode::ChatWindow, cx),
                            )
                        })
                        .item(history)
                    },
                );
                bar()
                    .h(px(48.))
                    .pl_2()
                    .gap_2()
                    .child(side(1).child(feel::gloss(
                        round_button("ai-chats", "history", "会話の一覧", cx).on_click(
                            cx.listener(|this, _, window, cx| this.toggle_chats(window, cx)),
                        ),
                    )))
                    .child(
                        // flex にしない。メニューの入れ物ごと、この幅に合わせて縮むようにする
                        div()
                            .flex_shrink(1.)
                            .max_w(px(220.))
                            .min_w_0()
                            .child(self.bot_picker(bot.as_ref(), &bots, busy, pane_for_picker, cx)),
                    )
                    .child(
                        side(right_items)
                            .justify_end()
                            .children(badge)
                            .child(feel::gloss(
                                round_button(
                                    "ai-new-chat",
                                    "message-square-plus",
                                    "新しいチャット",
                                    cx,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.new_chat_here(cx))),
                            ))
                            .child(menu)
                            .children(close),
                    )
            };

        let mut list = col().gap_2().p_3();
        if session.shown_items().is_empty() {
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
            // ローカル AI は、サーバーとモデルが見つかってから使える
            let local = session.provider == malakt_ai::Provider::Local;
            let local_ready = session.local_server.is_some();
            if local && !local_ready && session.local_searching {
                start = start.child(Spinner::new().small());
            } else if local && !local_ready {
                start = start
                    .child(feel::gloss(
                        button("ai-empty-server")
                            .icon(app_icon("server"))
                            .label("サーバーを設定")
                            .outline()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings_open = true;
                                cx.notify();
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
            } else if !has_key {
                start = start.child(feel::gloss(
                    button("ai-empty-key")
                        .icon(app_icon("settings"))
                        .label("API キーを設定")
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.settings_open = true;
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
        // エージェントとのやりとりを開いている間は、チャットの代わりにそれだけを出す
        let talking = self.talk.clone();
        if let Some((cli, id)) = &talking {
            list = list.child(self.render_talk_view(cli, id, &bot_name, &pane, cx));
        } else {
            list = list.children(rows);
        }
        // AI が書いている途中の返事は、届いたところまでを返事と同じカードに出す
        if talking.is_none()
            && session
                .streaming
                .as_ref()
                .is_some_and(|t| !t.trim().is_empty())
        {
            list = list.child(self.streaming.clone());
        }
        // 自動の実行は、入力欄の上に出す
        if busy
            && !session.own_command
            && session.pending.is_none()
            && session.auto_running().is_none()
        {
            list = list.child(
                // 文字は発言と同じ大きさ、アイコンは文字より一回り大きく
                row()
                    .id("ai-working")
                    .gap_3()
                    .items_center()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .px_1()
                    .py_1()
                    .child(match &bot {
                        // 考えている間は、bot が動く
                        Some(bot) => {
                            crate::bot_look::avatar("ai-working-bot", bot, px(24.), true, cx)
                        }
                        None => Spinner::new().into_any_element(),
                    })
                    // 動いているのは bot のアイコン（画面を作り直さずに動く）。文字は止めておく
                    .child(
                        div()
                            .id("ai-working-text")
                            .child(if session.command_running() {
                                "コマンドを実行中"
                            } else if session.streaming.is_some() {
                                "書いています"
                            } else {
                                "考え中"
                            }),
                    )
                    .when_some(
                        session.busy_since.and_then(|since| {
                            malakt_core::view::chat_elapsed_label(malakt_core::now_ms() - since)
                        }),
                        |d, elapsed| {
                            d.child(
                                div()
                                    .id("ai-working-time")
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
                            button("ai-allow").label("許可").primary().small().on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.session
                                        .update(cx, |s, cx| s.answer(Decision::Allow, cx));
                                }),
                            ),
                        ))
                        .child(feel::gloss(
                            button("ai-allow-always")
                                .label("このチャットでは常に許可")
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.session
                                        .update(cx, |s, cx| s.answer(Decision::AllowAlways, cx));
                                })),
                        ))
                        .child(feel::gloss(
                            button("ai-deny")
                                .label("拒否")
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
        // 並列の会話は、頼んだときのサービスとモデルで動く
        let pills = match mode {
            PaneMode::Threads => Vec::new(),
            _ => self.render_pills(cx),
        };
        let attached = self.session.read(cx).attached.clone();
        let files = self.session.read(cx).files.clone();
        let files_loading = self.session.read(cx).files_loading();
        // 添えたワークスペースは、左のメニューと同じアイコンで出す。消えたものは、ふつうのアイコンで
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

        let body = col()
            .flex_1()
            .min_w_0()
            .min_h_0()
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
                    // 設定を開いている間は、設定がチャットの場所を全部使う
                    .when(self.settings_open || self.side.is_some(), |d| d.hidden())
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("ai-messages")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.chat_scroll)
                            // 会話の文字を選び始めたら、Ctrl+C（⌘C）がその文字のコピーになるようにする。
                            // 入力欄にフォーカスがあると入力欄が Ctrl+C を受けるので、フォーカスを
                            // チャットへ移す。シェルで選んでいた所は外す
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                                    this.leave_input_for_chat(window, cx)
                                }),
                            )
                            .child(list),
                    )
                    .child(self.chat_bar.clone()),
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
                    .child(
                        // 添付・入力欄・音声入力・送信を、1 本のまるい欄にまとめる
                        col()
                            .id("ai-composer")
                            .rounded(COMPOSER)
                            .border_1()
                            .border_color(theme.input)
                            .bg(theme.secondary)
                            // ドラッグ中のタスクが上にある間は、色を付ける
                            .when(dropping, |d| {
                                d.border_color(theme.primary)
                                    .bg(theme.primary.opacity(0.15))
                            })
                            .elevate(Elevation::Mid, cx)
                            .p_1()
                            .gap_1()
                            // ファイルをドラッグしている間も、落とせることを色で出す
                            .drag_over::<ExternalPaths>(|style, _, _, cx| {
                                style
                                    .border_color(cx.theme().primary)
                                    .bg(cx.theme().primary.opacity(0.15))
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
                                                                "タスクを外す",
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
                                                                "ワークスペースを外す",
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
                                                                "コメントを外す",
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
                                // ＋・入力欄・マイク・送信を 1 行に置く
                                row()
                                    .gap_1()
                                    .items_end()
                                    .child(
                                        div().child(feel::gloss(
                                            icon_button(
                                                "ai-attach-file",
                                                "plus",
                                                "ファイルを添える",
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
                                            // 何も書いていないときの ↑ は、最後に送った発言を書き直す
                                            .capture_action(cx.listener(
                                                |this, _: &MoveUp, window, cx| {
                                                    if !this.input.read(cx).value().is_empty() {
                                                        return;
                                                    }
                                                    let last = this
                                                        .session
                                                        .read(cx)
                                                        .shown_items()
                                                        .iter()
                                                        .rposition(|i| matches!(i, Item::User(_)));
                                                    // ほかの bot が送った指示は、書き直せない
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
                                            icon_button("ai-dictate", "mic", "音声入力")
                                                .size(px(32.))
                                                .rounded_full()
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.dictate(window, cx)
                                                })),
                                        ))
                                    })
                                    .when(busy && !typed, |d| {
                                        d.child(feel::gloss(
                                            icon_button("ai-stop", "square", "停止（Ctrl+C）")
                                                .size(px(32.))
                                                .rounded_full()
                                                .danger()
                                                .on_click(
                                                    cx.listener(|this, _, _, cx| this.stop(cx)),
                                                ),
                                        ))
                                    })
                                    .when(!busy || typed, |d| {
                                        d.child(feel::gloss(
                                            icon_button("ai-send", "arrow-up", "送信（Enter）")
                                                .size(px(32.))
                                                .rounded_full()
                                                .primary()
                                                // ファイルを読み込んでいる間は、読み込み終わるまで送らない
                                                .loading(files_loading)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.submit(window, cx)
                                                })),
                                        ))
                                    }),
                            ),
                    )
                    // サービス・モデル・effort は、入力欄の下の細い行に。
                    // 入力欄の影が下に落ちるので、影の分だけあけてから並べる
                    .child(row().pt_2p5().gap_1().min_w_0().children(pills)),
            );
        // 会話の一覧は、チャットだけを出している間に出す
        let plain = !self.settings_open && self.side.is_none() && mode != PaneMode::Threads;
        let column_on = plain && self.chats_column(cx);
        let motion = self.motion(cx);
        // 広いチャットでは、左に並べる。開け閉めのときは幅を動かす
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
        // 狭いチャットでは、チャットの上に左から重ねる。外を押すか Esc で閉じる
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
            // ファイルはチャットのどこに落としても添える
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                let paths = paths.paths().to_vec();
                this.session.update(cx, |s, cx| s.attach_paths(paths, cx));
            }))
            .on_action(cx.listener(|this, _: &StopAi, window, cx| {
                // 会話の文字を選んでいれば、Ctrl+C はコピーにする（macOS のコピーは ⌘C のまま）
                if cfg!(not(target_os = "macos")) && copy_chat_selection(window, cx) {
                    return;
                }
                this.stop(cx)
            }))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(header)
            .child(
                row()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .children(column)
                    .child(body)
                    .children(drawer),
            )
            .test_support()
            .track_focus(&self.focus)
            .into_any_element()
    }

    // ---- シェル ----

    /// 別ウィンドウの上の細いバー。ウィンドウの名前と、最小化・最大化・閉じるのボタンを出す。
    /// 空いているところを掴むと、ウィンドウを動かせる。右に置いているときは出さない。
    /// 右クリックで、ウィンドウのメニュー（ロック・最小化・閉じるなど）が開く。
    /// このウィンドウのペイン。最初に使うときに作る。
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
        // ペインを分けたり閉じたり、ペインの中身を替えたりしたら、描き直して、配置を覚える。
        // ペインの中の bot の会話が進んだだけでは、このチャットは作り直さない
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

    /// ペインの配置と中身を覚える。保存は、画面の状態と一緒にまとめてする（`ai::flush`）。
    fn remember_panes(&mut self, panes: &Entity<MainView>, cx: &mut Context<Self>) {
        let now = {
            let p = panes.read(cx);
            (p.layout.panes().len() > 1)
                .then(|| {
                    let mut state = p.session_state(cx);
                    // まだ話していない会話は、戻すときに新しい会話として始まるので、ID を覚えない
                    // （開き直すたびに ID が変わって、書き込みが増えないようにする）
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

    /// このウィンドウのペイン。分けたことがなければ `None`。
    pub fn panes(&self) -> Option<Entity<MainView>> {
        self.panes.clone()
    }

    /// 覚えていたペインの配置と中身に戻す。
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

    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let title: SharedString = match self.mode {
            // タブの場所だけのウィンドウは、見ているタブの名前
            PaneMode::ShellWindow => term::shared(cx).read(cx).active_label(cx),
            PaneMode::ChatWindow => "bots".into(),
            PaneMode::Threads => THREADS_TITLE.into(),
            PaneMode::Docked | PaneMode::Pane | PaneMode::ShellPane => return None,
        };
        // OS がタイトルバーを描いているときは、そちらに任せる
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
            // 空いているところに乗せるとうっすら、つまんでいる間は少し濃くなる
            .grip(cx)
            .when(cfg!(target_os = "windows"), |d| {
                d.window_control_area(WindowControlArea::Drag)
            })
            .when(!cfg!(target_os = "windows"), |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        // ボタンが受けた押下では動かさない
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
                    // macOS は左に信号機ボタンが乗るので、その分を空ける
                    .when(cfg!(target_os = "macos"), |d| d.pl(px(84.)))
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(title),
            )
            // バーの判定に取られないよう、ボタンのある場所はマウスを受け止める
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

    fn render_shell(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
        let running = session.command_running();
        let prompt: SharedString = term::ai_shell(cx)
            .prompt(&short_path(&session.cwd_label()))
            .into();
        let count = self.shell_rows.len();
        let detached = self.mode == PaneMode::ShellWindow;
        let in_pane = self.mode == PaneMode::ShellPane;
        let in_bot_pane = self.mode == PaneMode::Pane;
        let pane = cx.entity();
        let caret_of = self.shell_input.clone();
        // 並べていない AI のタブを見ていることになっていたら、ほかのタブを見せる
        term::shared(cx).update(cx, |terms, _| terms.settle_active());
        // 見ているのが AI のタブか、ターミナルか、ブラウザか
        let (on_ai, on_term) = {
            let terms = term::shared(cx).read(cx);
            (terms.active.is_none(), terms.active_tab().is_some())
        };
        // 失敗を先に出す。なければ、うまくいったことの知らせ
        let (term_error, term_failed, term_closing) = {
            let terms = term::shared(cx).read(cx);
            match (&terms.error, &terms.notice) {
                (Some(error), _) => (Some(error.clone()), true, terms.notice_closing),
                (None, notice) => (notice.clone(), false, terms.notice_closing),
            }
        };

        // タブの上下にすき間を取り、上のバー（ペインのタブ）とくっつかないようにする
        let header = row()
            .flex_none()
            .h_12()
            .pl_3()
            .pr_2()
            .gap_0p5()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(self.render_term_tabs(cx))
            .when(running && on_ai, |d| {
                d.child(feel::gloss(
                    icon_button("ai-shell-kill", "square", "強制終了（Ctrl+C）")
                        .danger()
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                ))
            })
            .when(on_ai, |d| {
                d.child(feel::gloss(
                    icon_button(
                        "ai-shell-copy",
                        if self.copied { "check" } else { "copy" },
                        "すべてコピー",
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.copy_shell(cx))),
                ))
                .child(feel::gloss(
                    icon_button("ai-shell-clear", "eraser", "クリア（Ctrl+L）").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.session.update(cx, |s, cx| s.clear_shell(cx));
                        }),
                    ),
                ))
            })
            // ペインでは、広げる・別のウィンドウに出す・閉じるは、ペインのバーにある。
            // bot のペインの会話の出力は、そのペインの中で閉じるだけ
            .when(!detached && !in_pane && !in_bot_pane, |d| {
                d.child(feel::gloss(
                    icon_button(
                        "ai-shell-wide",
                        if self.shell_wide {
                            "minimize-2"
                        } else {
                            "maximize-2"
                        },
                        if self.shell_wide {
                            "元の大きさに戻す"
                        } else {
                            "チャットの場所まで広げる"
                        },
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shell_wide = !this.shell_wide;
                        cx.notify();
                    })),
                ))
                .child(feel::gloss(
                    icon_button(
                        "ai-shell-detach",
                        "picture-in-picture-2",
                        "別ウィンドウで開く",
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.detach(PaneMode::ShellWindow, cx))),
                ))
            })
            .when(!detached && !in_pane, |d| {
                d.child(feel::gloss(
                    icon_button("ai-shell-close", "x", "閉じる").on_click(
                        cx.listener(|this, _, _, cx| this.set_shell_place(ShellPlace::Closed, cx)),
                    ),
                ))
            })
            .when(detached, |d| {
                d.child(feel::gloss(
                    icon_button("ai-shell-attach", "panel-right", "チャットの横に戻す")
                        .on_click(|_, window, _| window.remove_window()),
                ))
            });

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
                            // 先頭の `$` や `PS>`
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
                        // 選んでいる所の背景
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
                            // 字のない右の所でも、押したりドラッグしたりできるように
                            .w_full()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                    this.shell_press(ix, e.position.x, cx);
                                    // 選んだらすぐ Ctrl+C でコピーできるよう、シェルにフォーカスを置く
                                    window.focus(&this.shell_focus, cx);
                                }),
                            )
                            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                                if e.pressed_button == Some(MouseButton::Left) {
                                    this.shell_drag(ix, e.position.x, cx)
                                }
                            }))
                            .h(SHELL_ROW)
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
        // 入力行は出力のすぐ下に続く。画面がいっぱいになったら、出力の側が送られる
        let lines = div()
            .relative()
            .h(SHELL_ROW * count as f32)
            .flex_shrink(1.)
            .min_h_0()
            .child(lines)
            .child(scroll::bar_on_dark("ai-shell", &self.shell_scroll));

        col()
            .id("ai-shell")
            .key_context("AiShell")
            // macOS では Ctrl+C がコピーの割り当てにならず、ここに届く。選んでいればコピーにする
            .on_action(cx.listener(|this, _: &StopAi, _, cx| {
                if !this.copy_selection(cx) {
                    this.stop(cx);
                }
            }))
            // タブの列のキー。AI のタブ・ターミナル・ブラウザのどこでも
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
            // 入力行にいても、コマンドが動いている間の Ctrl+C は強制終了にする
            // 出力を選んでいれば、Ctrl+C（macOS は ⌘C）はコピーにする。選んでいないときに
            // コマンドが動いていれば、入力行にいても強制終了にする
            .capture_action(cx.listener(|this, _: &CopyText, window, cx| {
                if this.copy_selection(cx) {
                    cx.stop_propagation();
                } else if TextSelection::has_selection(window, cx) {
                    // 会話の文字を選んでいれば、コマンドが動いていてもコピーにする
                } else if this.session.read(cx).command_running() {
                    this.stop(cx);
                    cx.stop_propagation();
                }
            }))
            // どこにフォーカスがあっても、選んでいる間の Ctrl+C・Ctrl+Shift+C・⌘C はコピーにする
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let m = &e.keystroke.modifiers;
                if e.keystroke.key == "c" && (m.control || m.platform) && this.copy_selection(cx) {
                    cx.stop_propagation();
                }
            }))
            // 選び終わったら入力行に戻す。そのまま Ctrl+C でコピーでき、続けて打てる
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if std::mem::take(&mut this.shell_dragging) {
                        this.shell_input.update(cx, |s, cx| s.focus(window, cx));
                    }
                }),
            )
            // ↑↓ は前に入力したコマンドを出す。入力行の先頭・末尾へは動かさない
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
            .child(header)
            .when_some(term_error, |d, error| {
                let line = div().flex_none().child(
                    row()
                        .id("term-error")
                        .flex_none()
                        .px_3()
                        .py_1()
                        .gap_2()
                        .text_xs()
                        .text_color(if term_failed {
                            theme.danger
                        } else {
                            theme.muted_foreground
                        })
                        .child(div().flex_1().min_w_0().child(error))
                        .child(feel::gloss(
                            button("term-error-close")
                                .icon(app_icon("x"))
                                .tooltip("閉じる")
                                .ghost()
                                .xsmall()
                                .on_click(|_, _, cx| {
                                    term::shared(cx).update(cx, |terms, cx| terms.clear_line(cx))
                                }),
                        ))
                        .on_hover(|hovered, _, cx| {
                            let hovered = *hovered;
                            term::shared(cx).update(cx, |terms, cx| terms.hover_notice(hovered, cx))
                        })
                        .test_support(),
                );
                // 時間がたった知らせは、薄くなって消える
                if term_closing {
                    d.child(line.with_animation(
                        "term-notice-out",
                        Animation::new(crate::state::NOTICE_FADE).with_easing(ease_in_out),
                        |d, t| d.opacity(1. - t),
                    ))
                } else {
                    d.child(line)
                }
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
                        // どこをクリックしても、入力行に打てる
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
                                    // ターミナルを開くと、この場所に出る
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
                                                .aria_label("コマンド")
                                                .appearance(false)
                                                .text_color(rgb(TERM_FG)),
                                        )
                                        .test_support(),
                                ),
                        )
                        // 入力欄のカーソルはテーマの色（明るいテーマでは黒）なので、見える色で重ねて描く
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
                                            Bounds::new(at.origin, size(px(2.), at.size.height)),
                                            rgb(TERM_FG),
                                        ));
                                    }
                                },
                            )
                            .absolute()
                            .size_full(),
                        ),
                )
            })
            .test_support()
            .track_focus(&self.shell_focus)
            .into_any_element()
    }

    /// シェルの上に並べるタブ。AI のタブと、開いているターミナルとブラウザ。
    fn render_term_tabs(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let shared = term::shared(cx);
        let terms = shared.read(cx);
        let active = terms.active;
        // MCP の登録は、ターミナルを見ているときだけ
        let on_term = terms.active_tab().is_some();
        // ブラウザのタブのように、名前が読める幅を取る。全部を名前つきで並べられない
        // ほど狭いときは、見ていないタブをアイコンだけにする（名前はホバーで出す）。
        // それでも並びきらないときは、横にスクロールする
        // 広さは、タブの形で変わらない場所（AI のタブと並びを合わせた場所）で測る
        let area = self.tab_area.get();
        let count = terms
            .order()
            .into_iter()
            .filter(|id| terms.tab(*id).is_some() || terms.page(*id).is_some())
            .count();
        let compact = area > px(0.)
            && area
                < crate::render::px(TAB_READABLE)
                    * (count + usize::from(terms.ai_visible())) as f32;
        let tab = |id: ElementId, icon: &str, label: SharedString, on: bool| {
            let small = compact && !on;
            let tip = label.clone();
            row()
                .id(id)
                .flex_none()
                .h_8()
                .rounded(feel::md())
                .text_sm()
                .cursor_pointer()
                .active(|s| s.opacity(0.6))
                .when(on, |d| d.bg(theme.secondary))
                .when(!on, |d| {
                    d.text_color(theme.muted_foreground)
                        .lit(theme.secondary_hover, cx)
                })
                .when(small, |d| {
                    d.w_9()
                        .justify_center()
                        .child(app_icon(icon).size_4().flex_none())
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                .build(window, cx)
                        })
                })
                .when(!small, |d| {
                    d.flex_shrink(1.)
                        .min_w(rems(4.5))
                        .max_w(px(220.))
                        .pl_3()
                        .pr_1p5()
                        .gap_2()
                        .child(app_icon(icon).size_4().flex_none())
                        .child(div().min_w_0().truncate().child(label))
                })
        };
        // AI のタブは、開いたときだけ左に並べる。ほかのタブがなければ、AI のタブだけを出す
        let ai_visible = terms.ai_visible();
        // ほかのタブがあれば、AI のタブも閉じられる（並びから外すだけで、出力は残る）
        let ai_closable = !terms.order().is_empty();
        let ai_label = terms.ai_label(cx);
        let ai_tab = ai_visible.then(|| {
            tab(
                "term-tab-ai".into(),
                "bot",
                // AI のタブは、話している bot の名前で出す
                ai_label.clone(),
                active.is_none(),
            )
            .when((!compact || active.is_none()) && !ai_closable, |d| d.pr_3())
            // 狭いときは、ほかのタブより先に名前を縮める。AI のタブの名前が長くても
            // （bot の名前が長いときなど）、ほかのタブが隠れない
            .when(!compact || active.is_none(), |d| d.flex_shrink(1000.))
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
            .when(ai_closable && (!compact || active.is_none()), |d| {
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
            // 並べたタブの幅を取る。狭いときは、AI のタブが縮みきってから縮む
            .flex_auto()
            .min_w_0()
            .gap_1()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll)
            .test_support();
        // 見ているタブが変わったら、そのタブが見えるところまでスクロールする
        let scroll_to = (self.tab_shown.get() != Some(active)).then_some(active);
        self.tab_shown.set(Some(active));
        let mut shown = 0;
        for id in terms.order() {
            let (element_id, icon, label, loading) = match terms.tab(id) {
                Some(item) => (("term-tab", id as usize), "terminal", item.label(), false),
                None => match terms.page(id) {
                    Some(page) => (
                        ("browser-tab", id as usize),
                        "globe",
                        page.label(),
                        page.loading,
                    ),
                    None => continue,
                },
            };
            if scroll_to == Some(Some(id)) {
                self.tab_scroll.scroll_to_item(shown);
            }
            shown += 1;
            let on = active == Some(id);
            let mut item = tab(element_id.into(), icon, label, on);
            if loading && !(compact && !on) {
                // 読み込んでいる間は、アイコンの代わりに回る印
                item = item.child(div().flex_none().child(Spinner::new().xsmall()));
            }
            let is_term = terms.tab(id).is_some();
            let built = item
                .on_click({
                    let shared = shared.clone();
                    move |_, _, cx| shared.update(cx, |terms, cx| terms.activate(Some(id), cx))
                })
                // ホイールクリックで閉じる
                .on_mouse_up(MouseButton::Middle, {
                    let shared = shared.clone();
                    move |_, _, cx| {
                        cx.stop_propagation();
                        shared.update(cx, |terms, cx| terms.close(id, cx));
                    }
                })
                .when(!compact || on, |d| {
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
            tabs = tabs.child(if is_term {
                // 右クリックで、シェルを起こし直す・閉じる
                let shared = shared.clone();
                built
                    .right_menu(move |menu, _, _| {
                        let (restart, close) = (shared.clone(), shared.clone());
                        menu.item(
                            PopupMenuItem::new("再起動")
                                .icon(app_icon("rotate-ccw"))
                                .on_click(move |_, _, cx| {
                                    restart.update(cx, |terms, cx| {
                                        terms.activate(Some(id), cx);
                                        terms.restart(id, cx);
                                    })
                                }),
                        )
                        .item(
                            PopupMenuItem::new("タブを閉じる")
                                .icon(app_icon("x"))
                                .on_click(move |_, _, cx| {
                                    close.update(cx, |terms, cx| terms.close(id, cx))
                                }),
                        )
                    })
                    .into_any_element()
            } else {
                built.into_any_element()
            });
        }
        let profiles: Vec<(SharedString, SharedString)> = terms
            .profiles()
            .iter()
            .map(|p| (p.id.clone().into(), p.name.clone().into()))
            .collect();
        let chosen: Option<SharedString> = terms.default_profile().map(|p| p.id.clone().into());
        let new_tip: SharedString = match terms.default_profile() {
            Some(profile) => format!("新しいターミナル（{}）", profile.name).into(),
            None => "新しいターミナル".into(),
        };
        row()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
                row()
                    .id("term-tab-area")
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .relative()
                    .child({
                        // 描いた広さを覚えておく
                        let area = self.tab_area.clone();
                        canvas(
                            move |bounds, _, _| area.set(bounds.size.width),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full()
                    })
                    .children(ai_tab)
                    .child(tabs)
                    .child(crate::scroll::bar_x("term-tabs", &self.tab_scroll)),
            )
            .child(feel::gloss(
                button("term-new")
                    .icon(app_icon("plus"))
                    .tooltip(new_tip)
                    .ghost()
                    .small()
                    .on_click({
                        let shared = shared.clone();
                        move |_, _, cx| {
                            shared.update(cx, |terms, cx| {
                                terms.open(None, None, cx);
                            })
                        }
                    }),
            ))
            .child(feel::gloss(
                button("browser-new")
                    .icon(app_icon("globe"))
                    .tooltip("新しいブラウザのタブ")
                    .ghost()
                    .small()
                    .on_click({
                        let shared = shared.clone();
                        move |_, _, cx| {
                            shared.update(cx, |terms, cx| {
                                terms.open_page(crate::browser::BLANK, cx);
                            })
                        }
                    }),
            ))
            .child(
                icon_button("term-shells", "chevron-down", "シェルを選ぶ").pop_menu_at(
                    Anchor::TopRight,
                    move |mut menu, _, _| {
                        // 並べていない AI のタブは、ここから開く
                        if !ai_visible {
                            let shared = shared.clone();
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
                        for (id, name) in &profiles {
                            let (shared, id) = (shared.clone(), id.clone());
                            menu = menu.item(
                                PopupMenuItem::new(name.clone())
                                    // 「＋」で開くシェルに印を付ける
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
                ),
            )
            .when(on_term, |d| {
                d.child(icon_button("term-mcp", "plug", "MCP に登録").pop_menu_at(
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
                            PopupMenuItem::new(name).icon(app_icon(icon)).on_click(
                                move |_, _, cx| crate::open_settings_in(None, Some(section), cx),
                            )
                        };
                        menu.label("MCP に登録")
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
                            .label("設定")
                            .item(settings(
                                "アクセスキー",
                                "key-round",
                                CustomizeSection::AccessKeys,
                            ))
                            .item(settings(
                                "MCP の接続",
                                "plug",
                                CustomizeSection::McpConnection,
                            ))
                    },
                ))
            })
    }
}

impl Render for AiPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = self.render_pane(window, cx);
        div()
            .relative()
            .size_full()
            .child(pane)
            .child(self.pulse.clone())
    }
}

impl AiPane {
    fn render_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        // AI が動いている間は、経過時間を 1 秒ごとに描き直す
        if self.mode == PaneMode::Threads && !self.follow_thread(cx) {
            // 見る会話がなくなったら、ウィンドウを閉じる
            window.remove_window();
            return div().into_any_element();
        }
        if self.mode == PaneMode::Pane && !ai::shared(cx).read(cx).holds_guest(&self.session) {
            // 出していた会話を消したら、同じ bot の新しい会話にする
            let bot = self.pane_bot(cx);
            let guest = ai::shared(cx).update(cx, |s, cx| match bot {
                Some(bot) => Ok(s.new_guest(&bot, cx)),
                None => Err(s.current_bot(cx).map(|b| s.new_guest(&b.id, cx))),
            });
            match guest {
                Ok(guest) | Err(Ok(guest)) => self.set_guest(guest, cx),
                // bot を読めないときは、理由をチャットの上に出す
                Err(Err(error)) => self
                    .session
                    .update(cx, |s, cx| s.set_error(Some(error.into()), cx)),
            }
        }
        if self.mode == PaneMode::ChatWindow {
            // このウィンドウで見ている bot を伝える。左のメニューの選択中の印に使う
            let (bot, pane) = crate::bot_focus::of_chat_window(self, cx);
            crate::bot_focus::report(bot, pane, window, cx);
        }
        if self.clock.is_none() && self.ticking(cx) {
            self.clock = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let busy = this.update(cx, |this, cx| {
                    let busy = this.ticking(cx);
                    if busy {
                        // 変わるのは経過時間の数字だけ。チャットの外枠と、実行中の行だけを作り直す
                        crate::part::quiet_redraw(&this.pulse, cx);
                        let live = this.rows.borrow().live(cx);
                        for row in &live {
                            crate::part::quiet_redraw(row, cx);
                        }
                    }
                    busy
                });
                // 画面がもうなければ、描き直す先もない
                if !busy.unwrap_or(false) {
                    // 次に動き始めたときに、また時計を始める
                    let _ = this.update(cx, |this, _| this.clock = None);
                    break;
                }
            }));
        }
        if self.mode == PaneMode::ShellWindow {
            // タスクバーや Alt+Tab に出る名前も、見ているタブに合わせる
            let title = term::shared(cx).read(cx).active_label(cx);
            if title != self.window_title {
                window.set_window_title(&crate::window_title(&title));
                self.window_title = title;
            }
        }
        // 入力欄の「〇〇に聞く」を、今の bot の名前にそろえる。読めないときは、上のバーに理由が出る
        if let Ok(bot) = self.session.read(cx).current_bot(cx) {
            let asking = ask_placeholder(&bot.name);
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
                        .child("ロックされています。メインのウィンドウで解除してください。"),
                )
                .child(crate::browser::frame_end(true, window, cx))
                .into_any_element();
        }
        // AI のタブに切り替えたら（Ctrl+Tab など）、続けて入力行に書ける
        let shell_shown = self.mode == PaneMode::ShellWindow
            || self.session.read(cx).shell_place
                == ShellPlace::Pane(crate::ipc::view_ref(cx.entity_id(), cx))
            || self.session.read(cx).shell_place == ShellPlace::Docked;
        // 出していないシェルの行は折り返さない。出したときに、たまった分をまとめて折り返す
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
        // ペインに分けているときは、このチャットのペインの幅で決める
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
        // シェルを広げている間は、チャットを出さない
        let wide = self.shell_wide && shell_docked;
        // ドラッグしたタスクとワークスペースは、この bot に落とせる（右のチャット、ペイン、bots のウィンドウ）
        self.drops.begin(crate::drops::CHAT);
        let chat_drop =
            (!matches!(self.mode, PaneMode::ShellWindow | PaneMode::ShellPane)).then(|| {
                // 受け取るのはこの画面。タスクの画面がない bots のウィンドウでは、持ち主の画面はない
                let owner = self.main.clone().unwrap_or_else(WeakEntity::new_invalid);
                self.drops.mark(
                    owner,
                    Some(DropTarget::Chat(cx.entity().downgrade())),
                    false,
                )
            });
        // bots のウィンドウをペインに分けているときは、このチャットのペインだけを落とし先にする
        // （ほかのペインに置いた bot は、それぞれが落とし先になる）
        let (chat_drop, own_drop) = if self.mode == PaneMode::ChatWindow && self.panes.is_some() {
            (None, chat_drop)
        } else {
            (chat_drop, None)
        };
        // タスクの画面の中（右のチャット、ペイン）か、別のウィンドウか
        let inside_main = matches!(
            self.mode,
            PaneMode::Docked | PaneMode::Pane | PaneMode::ShellPane
        );
        // AI bot のウィンドウの中のペインでは、ウィンドウがもう地を塗っている。
        // パネルを浮かせているときは、ペインのカードが地を塗っている（角の丸みをカードに合わせる）
        let painted =
            self.mode == PaneMode::Pane && (self.main.is_none() || crate::theme::floating(cx));
        // 別のウィンドウでは、ホイールクリックの自動スクロールもここで見る（タスクの画面の中ではタスクの画面が見る）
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
            // 別のウィンドウでは、ここでもマウスの操作を見張る（自動でロックするまでの時間）
            .when(!inside_main, |d| {
                d.child(crate::db::input_watcher())
                    // 別のウィンドウでは、キー操作の一覧もここで開く（タスクの画面の中ではタスクの画面が開く）
                    .on_action(|_: &crate::shortcuts::ShowKeys, window, cx| {
                        crate::keys_help::toggle(window, cx)
                    })
            });
        let keys_open = !inside_main
            && (crate::keys_help::is_open(window, cx) || crate::image_view::is_open(window, cx));
        match self.mode {
            PaneMode::ShellWindow => base
                .size_full()
                .flex_col()
                .children(title_bar)
                .child(self.render_shell(cx))
                .children(crate::keys_help::overlay(window, cx))
                .children(crate::image_view::overlay(window, cx))
                // ブラウザのページを見せるかは、いちばん最後に決める
                .child(crate::browser::frame_end(keys_open, window, cx))
                .into_any_element(),
            PaneMode::ChatWindow => {
                // ウィンドウが狭ければ、シェルはチャットの下に置く
                let side_by_side = width >= px(640.);
                // シェルを右に並べている間は、チャットはその残りの幅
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
                    .when(!wide, |d| d.child(self.render_chat(cx)))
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
                // ペインに分けていれば、このチャットを 1 つ目のペインの中身にして並べる
                let body = match self.panes.clone() {
                    Some(panes) => {
                        let top = if title_bar.is_some() {
                            TITLE_BAR_HEIGHT
                        } else {
                            px(0.)
                        };
                        let view = window.viewport_size();
                        let area = Bounds::new(
                            point(px(0.), top),
                            size(view.width, (view.height - top).max(px(0.))),
                        );
                        // 分けているときは、ほかのペインに置いた bot と同じく、浮かせたカードの枠の内側に収める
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
                        // 隠れたタブのペインに置いた bot の場所は残さない。見えているものは、このあと描くときに覚え直す
                        panes.read(cx).forget_pane_drops(cx);
                        let (inner, overlay) = panes.update(cx, |p, cx| {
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
                    // Ctrl+B でペインのキーを待つ。ペインの入れ物は、最初に使うときに作る
                    .on_action(cx.listener(|this, _: &crate::PanePrefix, window, cx| {
                        let panes = this.window_panes(window, cx);
                        panes.update(cx, |p, cx| {
                            p.pane_prefix = true;
                            cx.notify();
                        });
                    }))
                    .on_action(cx.listener(|this, _: &crate::ClosePane, window, cx| {
                        if let Some(panes) = this.panes.clone() {
                            panes.update(cx, |p, cx| p.close_pane(p.layout.focus(), window, cx));
                        }
                    }))
                    // Ctrl+B のあとのキーとリサイズモードのキーは、入力欄より先に受ける
                    .when(prefix, |d| {
                        d.capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                            let Some(panes) = this.panes.clone() else {
                                return;
                            };
                            if panes.update(cx, |p, cx| p.pane_key(&event.keystroke, window, cx)) {
                                crate::caret::cancel(cx);
                                cx.stop_propagation();
                            }
                        }))
                    })
                    // ペインの境界は、ドラッグで動かせる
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
                    .child(crate::browser::frame_end(keys_open, window, cx))
                    .into_any_element()
            }
            PaneMode::Threads => {
                // ウィンドウが狭ければ、一覧は会話の上に置く
                let side_by_side = width >= px(560.);
                base.size_full()
                    .flex_col()
                    .children(title_bar)
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .when(side_by_side, |d| d.flex_row())
                            .when(!side_by_side, |d| d.flex_col())
                            .child(self.render_threads(side_by_side, cx))
                            .child(self.render_chat(cx)),
                    )
                    .children(crate::keys_help::overlay(window, cx))
                    .children(crate::image_view::overlay(window, cx))
                    .child(crate::browser::frame_end(keys_open, window, cx))
                    .into_any_element()
            }
            PaneMode::ShellPane => {
                let here = self.session.read(cx).shell_place
                    == ShellPlace::Pane(crate::ipc::view_ref(cx.entity_id(), cx));
                base.size_full()
                    .flex_col()
                    .when(here, |d| d.child(self.render_shell(cx)))
                    // ほかの場所へ移したあとは、ここへ戻すボタンだけを出す
                    .when(!here, |d| {
                        d.items_center().justify_center().child(
                            button("pane-term-here")
                                .on_click(cx.listener(|this, _, _, cx| this.claim_shell(cx)))
                                .label("ターミナル")
                                .icon(app_icon("square-terminal")),
                        )
                    })
                    .into_any_element()
            }
            PaneMode::Pane => {
                // ペインは狭いことが多いので、会話の一覧はいつも左から重ねる
                self.chats_fit = false;
                base.size_full()
                    .flex_col()
                    .child(self.render_chat(cx))
                    // この会話の AI のタブを開いたら、チャットの下に出す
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
                                // チャットを閉じたあとなら、変える先がない
                                let _ = pane.update(cx, |this, cx| {
                                    if twice {
                                        // ダブルクリックで最初の幅に戻す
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
                        // タスクの画面の上に乗って見えるように、左に影を落とす
                        d.relative()
                            .w(w)
                            .border_l_1()
                            .border_color(theme.border)
                            .elevate(Elevation::High, cx)
                    })
                    .when(docked.is_none(), |d| {
                        // 上のバーとタスクの画面を残して、右に重ねる
                        d.absolute()
                            .top_0()
                            .bottom_0()
                            .right_0()
                            // 重ねるときは、タスクの画面が左に見える幅までにする
                            .w(px(widths.0.min(ai::CHAT_MIN_WIDTH + 60.)))
                            .max_w_full()
                            .border_l_1()
                            .border_color(theme.border)
                            .elevate(Elevation::High, cx)
                    })
                    .when(side_by_side, |d| d.flex_row())
                    .when(!side_by_side, |d| d.flex_col())
                    // 左の境界をドラッグして幅を変える
                    .child(edge("ai-resize", Resize::Chat))
                    // ドラッグしている間は、ウィンドウのどこにマウスがあっても幅を追う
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
                                            // チャットを閉じたあとなら、変える先がない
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
                    .when(!wide, |d| d.child(self.render_chat(cx)))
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
                                        // チャットとシェルの境界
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

#[cfg(test)]
mod tests {
    use super::{
        byte_at, docked_chat_width, docked_width, mark_end, px, selected_text, short_path, ShellPos,
    };

    #[test]
    fn the_selection_follows_the_characters() {
        let cell = px(10.);
        // 全角の字は 2 桁。字の右半分を押すと、その字の後ろ
        assert_eq!(byte_at("aあb", 0..5, px(4.), cell), 0);
        assert_eq!(byte_at("aあb", 0..5, px(6.), cell), 1);
        assert_eq!(byte_at("aあb", 0..5, px(21.), cell), 4);
        assert_eq!(byte_at("aあb", 0..5, px(500.), cell), 5);
        // 折り返した 2 行目は、その行の頭から数える
        assert_eq!(byte_at("abcdef", 3..6, px(11.), cell), 4);

        let lines = ["$ echo hi", "hi", "done"];
        let at = |line, byte| ShellPos { line, byte };
        // 前から選んでも、後ろから選んでも同じ
        assert_eq!(
            selected_text(&lines, 10, (at(10, 2), at(11, 2))),
            "echo hi\nhi"
        );
        assert_eq!(
            selected_text(&lines, 10, (at(11, 2), at(10, 2))),
            "echo hi\nhi"
        );
        // 消えた行は飛ばす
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
        let long = short_path("/a/政は国民の厳粛な信託によるものであつてその権威は国民に由");
        assert_eq!(long.chars().count(), 23);
        assert!(long.starts_with('…') && long.ends_with("国民に由"));
    }

    #[test]
    fn the_pane_fits_the_window() {
        // 狭ければタスクの画面の右に重ねる
        assert_eq!(docked_width(px(800.), true, (380., 360.)), None);
        assert_eq!(docked_width(px(1179.), false, (380., 360.)), None);
        // 最初のウィンドウの幅（1180）でも、タスクの画面に 860 が残る
        assert_eq!(docked_width(px(1180.), true, (380., 360.)), Some(px(320.)));
        assert_eq!(docked_width(px(1300.), true, (380., 360.)), Some(px(380.)));
        // 広ければ、シェルをチャットの右に並べる
        assert_eq!(docked_width(px(1539.), true, (380., 360.)), Some(px(380.)));
        assert_eq!(docked_width(px(1540.), true, (380., 360.)), Some(px(680.)));
        assert_eq!(docked_width(px(1700.), true, (380., 360.)), Some(px(740.)));
        assert_eq!(docked_width(px(1700.), false, (380., 360.)), Some(px(380.)));
        // シェルを右に並べている間のチャットは、シェルの分を引いた残り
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
