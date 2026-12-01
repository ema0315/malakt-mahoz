//! アプリ内ブラウザ。ターミナルと同じ、シェルの場所のタブとして開く。
//!
//! ページは OS のブラウザの部品（[`crate::webview`]）で、ウィンドウの上に重なる。
//! 描いたときに場所を合わせ、描かなかったとき（ほかのタブ、閉じたシェル）と、
//! アプリのメニューやダイアログが上に出ているときは隠す。メニューやダイアログの間は、
//! 隠す前に撮ったページの画像を同じ場所に出すので、後ろのページは消えずに見えたままになる。
//!
//! ログインの情報（Cookie）は OS の部品がデータベースの隣の `browser` に保存する
//! （macOS は OS が決めた場所）。キャッシュは上限を超えたら、最初のページを開く前に消す。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Placement, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::feel;
use crate::render::{app_icon, col, row};
use crate::shadow::{Elevate, Elevation};
use crate::term::{self, Terms};

pub(crate) mod remote;

/// ホイールで押したリンクを小さなウィンドウで開いたあと、同じリンクの「新しいタブで開く」を捨てる時間。
/// ホイールでの押下を止められない部品では、両方が届く。
const POPUP_ECHO: Duration = Duration::from_secs(1);
/// ホイールや Shift でリンクを押してから、部品の「新しいウィンドウ」の頼みを小さなウィンドウで開く時間。
const PRESS_WINDOW: Duration = Duration::from_secs(1);
/// リンクを右クリックしてから、メニューの「新しいウィンドウで開く」を待つ時間。
const MENU_WINDOW: Duration = Duration::from_secs(120);
/// 閉じたタブを開き直せる数（Ctrl+Shift+T）。
const MAX_CLOSED: usize = 20;
/// 何も開いていないページ。
pub const BLANK: &str = "about:blank";
/// 開いているページの場所を残す設定。次に起動したときに、同じタブを並べる。
const TABS_SETTING: &str = "browser.tabs";
/// タブを開いたタスク。`browser.tabs` と同じ並びの `[タスクの ID か null, …]`。
/// タスクから開いたタブが 1 つもなければ残さない。
const TAB_TASKS_SETTING: &str = "browser.tab_tasks";
/// ページの右にタスクの詳細を並べているか（`"1"`）。
const TASK_SIDE_SETTING: &str = "browser.task_side";
/// ページの右に並べたタスクの詳細の幅。
const TASK_SIDE_WIDTH_SETTING: &str = "browser.task_side.width";
/// ページの右に並べたタスクの詳細の、最初の幅。
pub const TASK_SIDE_WIDTH: f32 = 420.;
/// ページの右に並べたタスクの詳細の、いちばん狭い幅。
pub const TASK_SIDE_MIN: f32 = 300.;
/// タスクの詳細を並べても、ページに残す幅。
pub const TASK_SIDE_PAGE_MIN: f32 = 320.;
/// キャッシュがこれより大きくなったら、最初のページを開く前に消す。ログインの情報は消さない。
pub const CACHE_LIMIT: u64 = 128 * 1024 * 1024;
/// AI がページの文字を読むツールの名前。読み終わるのを待つので、`ai.rs` で動かす。
pub const READ_TOOL: &str = "read_browser";
/// AI に渡すページの文字の上限。
const MAX_READ_CHARS: usize = 20_000;
/// 文字の検索に使うページ。URL でない言葉を URL の欄に書いたときに開く。
const SEARCH: &str = "https://www.google.com/search?q=";
/// メニューを開いてから、ページの画像が撮れるのを待つ長さ。撮れなければ画像なしで隠す。
const SHOT_WAIT: Duration = Duration::from_millis(300);
/// ページの幅がこれより広ければ、印刷のプレビューと設定を左右に並べる（狭ければ上下）。
const PREVIEW_SIDE_BY_SIDE: f32 = 760.;
/// 印刷の設定を変えてから、プレビューを作り直すまで待つ時間（書いている途中で何度も作らない）。
pub const PREVIEW_WAIT: Duration = Duration::from_millis(250);

/// ページの画像を受け取る関数。OS の部品が撮り終わったら呼ぶ。
pub type Shot = Box<dyn FnOnce(Result<Arc<RenderImage>, String>) + Send + 'static>;

/// ページの拡大率の段階。Ctrl+ホイールや Ctrl++ / Ctrl+- で 1 段ずつ動く。
pub const ZOOM_LEVELS: &[f64] = &[
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];
/// 拡大率を変えたあと、拡大率の表示を目立たせておく時間。100% に戻したときは、このあと消える。
pub const ZOOM_SHOWN: Duration = Duration::from_millis(1500);
/// 100% に戻した表示が消えるまでの時間。
const ZOOM_FADE: Duration = Duration::from_millis(200);

/// 拡大率の変え方。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Zoom {
    In,
    Out,
    /// 100% に戻す。
    Reset,
}

impl Zoom {
    /// ページから届いた知らせ（`zoom:in` など）を読む。
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "zoom:in" => Some(Zoom::In),
            "zoom:out" => Some(Zoom::Out),
            "zoom:reset" => Some(Zoom::Reset),
            _ => None,
        }
    }
}

/// `now` から 1 段動かした拡大率。端ではそのまま。
pub fn zoom_step(now: f64, step: Zoom) -> f64 {
    let first = ZOOM_LEVELS[0];
    let last = ZOOM_LEVELS[ZOOM_LEVELS.len() - 1];
    match step {
        Zoom::Reset => 1.0,
        Zoom::In => ZOOM_LEVELS
            .iter()
            .copied()
            .find(|level| *level > now + 0.001)
            .unwrap_or(last),
        Zoom::Out => ZOOM_LEVELS
            .iter()
            .rev()
            .copied()
            .find(|level| *level < now - 0.001)
            .unwrap_or(first),
    }
}

/// 拡大率の表示（`1.1` なら `110%`）。
pub fn zoom_label(zoom: f64) -> String {
    format!("{}%", (zoom * 100.).round() as i64)
}

fn is_actual_size(zoom: f64) -> bool {
    (zoom - 1.0).abs() < 0.001
}

/// OS のブラウザの部品からの知らせ。
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// 読み込みを始めた（`done` が `false`）、終わった。
    Load { done: bool, url: String },
    /// ページの題名が変わった。
    Title(String),
    /// ページを読み込まずに場所が変わった（`history.pushState`、戻る・進む、`#` の移動）。
    /// 場所は OS の部品から読む（ページが書いた文字は信じない）。
    Moved,
    /// ページが新しいウィンドウで開こうとした。アプリの新しいタブで開く。
    NewTab(String),
    /// ページの中のリンクをホイールで押した。小さなウィンドウで開く。
    Popup(String),
    /// ページの中で、リンクを新しいウィンドウで開く操作をした。続いて届く [`Event::NewTab`] を、
    /// タブではなく小さなウィンドウで開く（[`NewWindows`]）。
    WindowHint(WindowHint),
    /// アプリの中で開かないリンク（mailto: など）。OS に渡す。
    External(String),
    /// ページを押した、ページの中に入力が移った。
    Focused,
    /// マウスがページに入った（`true`）、出た（`false`）。
    Pointer(bool),
    /// ページの画像を撮り終わった。`gen` は撮り始めたときの [`Page`] の画像の回。
    Snapshot {
        gen: u64,
        image: Result<Arc<RenderImage>, String>,
    },
    /// ページの上で Ctrl+ホイールや Ctrl++ / Ctrl+- / Ctrl+0 を押した。
    Zoom(Zoom),
    /// ページの上でロックのキー（Ctrl+Shift+L / ⇧⌘L）を押した。
    Lock,
    /// ページの中でブラウザやアプリのキー（`ctrl-r` など、[`crate::shell_keys::page_keys`]）を押した。
    Key(String),
    /// アーティファクトのページ（場所が `from`）が、データを読むように頼んだ（[`crate::artifact::answer`]）。
    Data { from: String, asked: String },
    /// ページの中を探し終わった。`turn` は探し始めたときの [`Page`] の探した回。
    Found { turn: u64, found: bool },
    /// ファイルのダウンロードが始まった・進んだ・終わった。
    Download(crate::downloads::Note),
    /// ページを PDF に保存し終わった。
    PdfSaved {
        target: PdfFor,
        result: Result<(), String>,
        /// 保存した場所と、使った設定。仕上げ（ページを選ぶ・フォントを確かめる）に使う。
        path: std::path::PathBuf,
        setup: Box<crate::print_setup::PrintSetup>,
        /// ページの数を数えるための 1 回目か（ページを選んで 1 枚に何ページも並べるとき）。
        counting: bool,
    },
}

/// ページの中の、リンクを新しいウィンドウで開く操作。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WindowHint {
    /// リンクを Shift+クリック（ブラウザの「新しいウィンドウで開く」）で押した。すぐあとに部品から届く頼みを、
    /// 小さなウィンドウで開く。
    Pressed,
    /// このリンクで右クリックのメニューを開いた（`Some`）、そのメニューを閉じた（`None`）。
    /// メニューの「新しいウィンドウで開く」から届く同じリンクの頼みを、小さなウィンドウで開く。
    Menu(Option<String>),
}

/// ページが新しいウィンドウを頼んだときに、どう開くか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opens {
    /// アプリの新しいタブ。
    Tab,
    /// 小さなウィンドウ（[`crate::browser_popup`]）。
    Window,
    /// もう小さなウィンドウで開いた。同じ頼みは捨てる。
    Nothing,
}

/// ページが新しいウィンドウを頼んだとき（[`Event::NewTab`]）に、タブで開くか小さなウィンドウで開くかを、
/// その前に届いた知らせから決める。ウィンドウで開く操作はウィンドウ、そうでない操作（`target="_blank"`、
/// Ctrl+クリック）はタブ。
#[derive(Debug, Default)]
pub struct NewWindows {
    /// 最後にページの知らせで小さなウィンドウを開いたリンクと、その時刻。
    popup_sent: Option<(String, Instant)>,
    /// リンクを Shift+クリックで押したページと、その時刻。
    pressed: Option<(u64, Instant)>,
    /// 右クリックのメニューを開いたページとリンクと、その時刻。
    menu: Option<(u64, String, Instant)>,
}

impl NewWindows {
    /// ページの知らせ（[`Event::Popup`]）で `url` を小さなウィンドウで開いた。部品から同じリンクの
    /// 頼みが続いて届くことがあるので、それは捨てる。
    pub fn opened_popup(&mut self, url: &str, now: Instant) {
        self.popup_sent = Some((url.to_owned(), now));
        self.pressed = None;
    }

    /// `page` のページから届いた知らせ。ほかのページの頼みには使わない。
    pub fn hint(&mut self, page: u64, hint: WindowHint, now: Instant) {
        match hint {
            WindowHint::Pressed => self.pressed = Some((page, now)),
            WindowHint::Menu(url) => self.menu = url.map(|url| (page, url, now)),
        }
    }

    /// `page` のページを押した。前の Shift+クリックの知らせは、もう使わない（ページがその押下を止めて、
    /// 頼みが届かなかったときに、次の Ctrl+クリックをウィンドウで開かないため）。
    pub fn page_pressed(&mut self, page: u64) {
        if self.pressed.is_some_and(|(from, _)| from == page) {
            self.pressed = None;
        }
    }

    /// `page` のページが `url` を新しいウィンドウで開こうとした。
    pub fn asked(&mut self, page: u64, url: &str, now: Instant) -> Opens {
        let within = |at: Instant, limit: Duration| now.saturating_duration_since(at) < limit;
        if self
            .popup_sent
            .take()
            .is_some_and(|(sent, at)| sent == url && within(at, POPUP_ECHO))
        {
            return Opens::Nothing;
        }
        if !is_web(url) {
            return Opens::Tab;
        }
        if self
            .pressed
            .take()
            .is_some_and(|(from, at)| from == page && within(at, PRESS_WINDOW))
        {
            return Opens::Window;
        }
        if self.menu.as_ref().is_some_and(|(from, link, at)| {
            *from == page && link == url && within(*at, MENU_WINDOW)
        }) {
            self.menu = None;
            return Opens::Window;
        }
        Opens::Tab
    }
}

/// PDF を作る先。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfFor {
    /// ダウンロードの一覧のこの番号の項目として保存する。
    Download(u64),
    /// 印刷のプレビュー。番号はプレビューを作った回（[`Terms::preview_pdf`]）。
    Preview(u64),
}

/// 順番を待っている PDF の作成。OS の部品は 1 つのページで 1 度に 1 つしか印刷できないので、順に作る。
pub(crate) struct PdfJob {
    id: u64,
    target: PdfFor,
    path: PathBuf,
    setup: crate::print_setup::PrintSetup,
    /// ページの数を数えるための 1 回目か（ページを選んで 1 枚に何ページも並べるとき）。
    counting: bool,
    /// 作るページ（数えたあとの 2 回目）。
    pages: Option<Vec<u32>>,
}

/// 印刷のプレビュー（PDF に保存したときと同じ作り方で作った、ページの画像）。
#[derive(Default)]
pub struct Preview {
    /// 今出している回。
    gen: u64,
    /// 作り直している途中。前の回の画像は出したままにする。
    pub making: bool,
    pub pages: Vec<Arc<RenderImage>>,
    /// 作れなかった。
    pub error: Option<String>,
}

/// PDF に保存し終わったときに呼ぶ関数。
pub type PdfDone = Box<dyn FnOnce(Result<(), String>) + Send + 'static>;

/// 開いているページを動かす口。本物は [`crate::webview`]、テストでは差し替える。
pub trait Engine {
    fn load(&self, url: &str) -> Result<(), String>;
    fn back(&self) -> Result<(), String>;
    fn forward(&self) -> Result<(), String>;
    fn reload(&self) -> Result<(), String>;
    fn stop(&self) -> Result<(), String>;
    /// ウィンドウの中の場所に置く。
    fn place(&self, bounds: Bounds<Pixels>) -> Result<(), String>;
    fn show(&self, visible: bool) -> Result<(), String>;
    fn focus(&self) -> Result<(), String>;
    /// キーの入力先を、アプリの画面へ戻す。
    fn focus_parent(&self) -> Result<(), String>;
    fn url(&self) -> Option<String>;
    /// 戻れるか、進めるか。
    fn history(&self) -> (bool, bool);
    /// ページの文字を読む。`done` には JSON の文字列が届く。
    fn read(&self, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String>;
    /// ページの中でスクリプトを動かす。`done` には、結果を JSON にした文字列が届く。
    /// 見せずに読むページ（[`read_hidden`]）で使う。
    fn eval(&self, script: &str, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String>;
    /// ログインの情報とキャッシュを消す。
    fn clear_data(&self) -> Result<(), String>;
    /// 今見えている部分の画像を撮る。メニューやダイアログが上に出ている間、隠したページの代わりに出す。
    fn snapshot(&self, done: Shot) -> Result<(), String>;
    /// ページの拡大率を変える（`1.0` が 100%）。
    fn zoom(&self, factor: f64) -> Result<(), String>;
    /// 印刷するときのページの題名を読む。印刷のときだけ題名を変えるページ（`beforeprint` で
    /// PDF のファイル名にする題名に差し替える請求書など）の、差し替えた題名が `done` に届く。
    fn print_title(&self, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String>;
    /// 印刷のダイアログを出す。
    fn print(&self) -> Result<(), String>;
    /// ページを `setup` の設定で PDF にして `path` に保存する。終わったら `done` を呼ぶ。
    /// `pages` があればそのページ（1 から数える）だけ、なければすべてのページを出す。
    /// `setup` のページの選び方は見ない（呼ぶ側が `pages` にする）。
    fn save_pdf(
        &self,
        path: &std::path::Path,
        setup: &crate::print_setup::PrintSetup,
        pages: Option<&[u32]>,
        done: PdfDone,
    ) -> Result<(), String>;
    /// ページの中で `query` を探して選ぶ。`again` なら今選んでいる所の次から、でなければ頭から。
    /// `done` には見つかったかが届く。
    fn find(
        &self,
        query: &str,
        backwards: bool,
        again: bool,
        done: Box<dyn Fn(bool) + Send + 'static>,
    ) -> Result<(), String>;
}

/// ページを作るときに渡すもの。
pub struct Setup {
    pub id: u64,
    pub url: String,
    pub bounds: Bounds<Pixels>,
    pub events: async_channel::Sender<(u64, Event)>,
}

/// ページの部品を作る関数。アプリの状態を借りていない所で呼ぶ（[`crate::webview::create`]）。
pub type Build = Box<dyn FnOnce() -> Result<Rc<dyn Engine>, String>>;

type MakeEngine = dyn Fn(&mut Window, Setup) -> Result<Build, String>;

/// ページを作る関数。アプリは OS のブラウザの部品、テストでは偽物を使う。
pub struct Factory(pub Rc<MakeEngine>);

impl Global for Factory {}

/// OS のブラウザの部品でページを開くようにする。アプリの起動のときに呼ぶ。
pub fn use_system_browser(cx: &mut App) {
    cx.set_global(Factory(Rc::new(crate::webview::create)));
}

/// 開いているページ 1 つ。
pub struct Page {
    pub id: u64,
    /// 今の場所。
    pub url: String,
    /// ページの題名。
    pub title: Option<SharedString>,
    pub loading: bool,
    pub can_back: bool,
    pub can_forward: bool,
    /// 開けなかった理由。
    pub error: Option<SharedString>,
    /// タブではなく、小さなウィンドウで開いている。タブの並びには出さない。
    pub popup: bool,
    /// このページを開いたタスク。ページの右に、このタスクの詳細を並べられる。
    pub task: Option<String>,
    /// 小さなウィンドウ。開き終わるまでは `None`。
    pub(crate) popup_window: Option<AnyWindowHandle>,
    /// 見せずに読むためのページ（[`read_hidden`]）。作った時刻。タブにも AI の一覧にも出さない。
    pub(crate) reader: Option<Instant>,
    /// アーティファクトのページなら、最後に見た ID と変えた時刻。変わったら読み直す。
    pub(crate) artifact_at: Option<(String, Option<i64>)>,
    pub(crate) engine: Option<Rc<dyn Engine>>,
    /// ページを置いているウィンドウ。
    pub(crate) window: Option<WindowId>,
    /// 今見せているか。
    pub(crate) shown: bool,
    pub(crate) bounds: Option<Bounds<Pixels>>,
    /// 最後に描いたウィンドウと、その描いた回。
    pub(crate) painted: Option<(WindowId, u64)>,
    /// 作っている途中。
    pub(crate) creating: bool,
    /// 部品を作っている間に頼まれた移動先。作り終わったら、ここを開く。
    pub(crate) go_after: Option<String>,
    /// キーの入力先がページにある。
    pub(crate) focused: bool,
    /// 今のページの画像。隠している間、ページの代わりに出す。ページが変わったら捨てる。
    pub shot: Option<Arc<RenderImage>>,
    /// 画像の回。ページが変わるたびに増やし、撮っている途中の古い画像を捨てる。
    pub(crate) shot_gen: u64,
    /// 画像を撮っている途中なら、撮り始めた時刻。
    pub(crate) shooting: Option<Instant>,
    /// 画像を撮れなかった。このページでは、もう撮らずに画像なしで隠す。
    pub(crate) shot_failed: bool,
    /// 隠している間にページが変わった。今の画像は、ページを見せたら捨てる。
    pub(crate) shot_stale: bool,
    /// 拡大率（`1.0` が 100%）。
    pub zoom: f64,
    /// 拡大率を変えた回数。表示の動きを、変えるたびに始め直す。
    pub(crate) zoom_turn: u64,
    /// 拡大率の表示が出てきたときの `zoom_turn`。この回だけ、ふわっと出す。
    pub(crate) zoom_entered: u64,
    /// 拡大率を変えたばかりで、表示を目立たせている。
    pub zoom_recent: bool,
    /// 100% に戻した表示が、消えていく途中。
    pub(crate) zoom_leaving: bool,
    /// ページの中を探した回。古い結果を捨てる。
    pub(crate) find_turn: u64,
    /// 最後に探した言葉が、ページの中になかった。
    pub find_missing: bool,
    /// 印刷のダイアログやダウンロードの一覧を、ページの上に描いたウィンドウと、その描いた回。
    /// 描いている間は、ページを隠して画像を出す。描かなくなったら（閉じた、ダイアログの部品ごと
    /// なくなった）、次に描くときにはもう隠さない。
    pub(crate) covered: Option<(WindowId, u64)>,
    /// 部品を置いている子のプロセス（親）。部品は [`remote::RemoteEngine`]。
    pub(crate) host: Option<u64>,
    /// 子のプロセスが見ているページの場所と、戻れるか・進めるか（親）。
    pub(crate) seen: Option<Rc<RefCell<remote::Seen>>>,
    /// 部品を作るたびに増やす回（子）。持ち主が捨ててと頼んだ部品が、今の部品かを見分ける。
    pub(crate) host_gen: u64,
    /// 部品を置いている子のウィンドウが、このページを描いている（親）。
    pub(crate) host_shown: bool,
    /// 部品を置いているプロセスと、そのウィンドウがこのページを描いているか（写し。持ち主から届く）。
    /// 親は 0。
    pub(crate) held: Option<(u64, bool)>,
    /// 部品を置いたウィンドウが、最後に描いた回にこのページを描いた。
    pub(crate) wanted: bool,
}

/// ページの、別のプロセスの写しが読む項目（[`crate::term::mirror`]）。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PageShown {
    id: u64,
    url: String,
    title: Option<SharedString>,
    loading: bool,
    can_back: bool,
    can_forward: bool,
    error: Option<SharedString>,
    popup: bool,
    task: Option<String>,
    zoom: f64,
    zoom_recent: bool,
    find_missing: bool,
    held: Option<(u64, bool)>,
}

impl Page {
    /// 写しに送る項目。見せずに読むためのページは送らない。
    pub(crate) fn shown(&self) -> Option<PageShown> {
        self.reader.is_none().then(|| PageShown {
            id: self.id,
            url: self.url.clone(),
            title: self.title.clone(),
            loading: self.loading,
            can_back: self.can_back,
            can_forward: self.can_forward,
            error: self.error.clone(),
            popup: self.popup,
            task: self.task.clone(),
            zoom: self.zoom,
            zoom_recent: self.zoom_recent,
            find_missing: self.find_missing,
            held: match self.host {
                Some(child) => Some((child, self.host_shown)),
                // 作っている途中も、描くために作っている
                None => self
                    .window
                    .map(|_| (0, self.wanted || self.engine.is_none())),
            },
        })
    }

    /// ほかのウィンドウ（このプロセスのほか、別のプロセスのものも）がこのページを見せていて、
    /// ウィンドウ `here` には置かない。`me` はこのプロセスの番号（[`crate::ipc::here`]）。
    pub(crate) fn elsewhere(&self, here: WindowId, me: u64) -> bool {
        if self.window == Some(here) {
            return false;
        }
        if self.window.is_some() && self.shown {
            return true;
        }
        if self.host.is_some() {
            return self.host_shown;
        }
        self.engine.is_none() && self.held.is_some_and(|(at, shown)| at != me && shown)
    }

    fn take(&mut self, shown: PageShown) {
        self.url = shown.url;
        self.title = shown.title;
        self.loading = shown.loading;
        self.can_back = shown.can_back;
        self.can_forward = shown.can_forward;
        self.error = shown.error;
        self.popup = shown.popup;
        self.task = shown.task;
        self.zoom = shown.zoom;
        self.zoom_recent = shown.zoom_recent;
        self.find_missing = shown.find_missing;
        self.held = shown.held;
    }

    fn new(id: u64, url: String) -> Self {
        Self {
            id,
            url,
            title: None,
            loading: false,
            can_back: false,
            can_forward: false,
            error: None,
            popup: false,
            task: None,
            popup_window: None,
            reader: None,
            artifact_at: None,
            engine: None,
            window: None,
            shown: false,
            bounds: None,
            painted: None,
            creating: false,
            go_after: None,
            focused: false,
            shot: None,
            shot_gen: 0,
            shooting: None,
            shot_failed: false,
            shot_stale: false,
            zoom: 1.0,
            zoom_turn: 0,
            zoom_entered: 0,
            zoom_recent: false,
            zoom_leaving: false,
            find_turn: 0,
            find_missing: false,
            covered: None,
            host: None,
            seen: None,
            host_gen: 0,
            host_shown: false,
            held: None,
            wanted: false,
        }
    }

    /// ページが変わった（マウスが入った、読み込んだ、場所や大きさが変わった）。撮った画像を捨てる。
    /// 隠している間（メニューやダイアログの間）は、出している画像を見せたときまで残す。
    fn forget_shot(&mut self) {
        if self.shown {
            self.shot = None;
        } else {
            self.shot_stale = true;
        }
        self.shot_gen += 1;
        self.shooting = None;
    }

    /// 見せているページの画像を撮り始める。撮れたら `events` に届く。
    fn shoot(&mut self, events: &async_channel::Sender<(u64, Event)>) -> Result<(), String> {
        let Some(engine) = self.engine.clone() else {
            return Ok(());
        };
        if !self.shown || self.shot.is_some() || self.shooting.is_some() || self.shot_failed {
            return Ok(());
        }
        let (id, gen) = (self.id, self.shot_gen);
        let events = events.clone();
        self.shooting = Some(Instant::now());
        let started = engine.snapshot(Box::new(move |image| {
            // アプリを閉じている途中なら、受け取る先がない
            let _ = events.try_send((id, Event::Snapshot { gen, image }));
        }));
        if started.is_err() {
            self.shooting = None;
            self.shot_failed = true;
        }
        started
    }

    /// 拡大率の表示を出すか。100% でないあいだと、変えたばかりのとき。
    pub fn zoom_badge(&self) -> bool {
        !is_actual_size(self.zoom) || self.zoom_recent || self.zoom_leaving
    }

    /// タブに出す名前。題名、なければ場所。
    pub fn label(&self) -> SharedString {
        if let Some(title) = &self.title {
            return title.clone();
        }
        if self.url == BLANK || self.url.is_empty() {
            return "新しいタブ".into();
        }
        if crate::artifact::is_page(&self.url) {
            return "アーティファクト".into();
        }
        host(&self.url).unwrap_or(&self.url).to_owned().into()
    }

    /// AI に渡す、ページの説明。
    fn json(&self, active: bool) -> Value {
        json!({
            "tab": self.id,
            "url": self.url,
            "title": self.title.as_ref().map(|t| t.to_string()),
            "loading": self.loading,
            "shown": active,
            "window": self.popup,
            "zoom": zoom_label(self.zoom),
        })
    }
}

/// URL のホストの部分（`https://github.com/a` なら `github.com`）。
pub fn host(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    // ユーザー名は出さない
    let host = host.rsplit('@').next().unwrap_or(host);
    (!host.is_empty()).then_some(host)
}

/// アプリの中で開ける場所（http と https）か。
pub fn is_web(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// 手元のファイル（`file:` の URL）か。
pub fn is_file(url: &str) -> bool {
    url.trim().to_ascii_lowercase().starts_with("file:")
}

/// アプリ内ブラウザのタブで開ける場所（Web のページ、手元のファイル、アーティファクト）か。
pub fn opens_inside(url: &str) -> bool {
    is_web(url) || is_file(url) || crate::artifact::is_page(url)
}

/// パスを URL の中に書ける形にする。
fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'~'
            | b'/'
            | b':'
            | b'!'
            | b'$'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b';'
            | b'='
            | b'@' => out.push(byte as char),
            b'\\' => out.push('/'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `C:\…` や `C:/…` のように、ドライブから始まるパスか。
fn has_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

/// 手元のファイルの場所を `file:` の URL にする。`file:` の URL、`C:\…`、`\\server\share\…`、
/// `/…`、`~/…` を受ける。ファイルの場所でなければ `None`。
fn file_url(text: &str, home: Option<&std::path::Path>) -> Option<String> {
    // エクスプローラーの「パスのコピー」は、パスを " で囲む
    let text = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(text)
        .trim();
    if text.len() >= 5 && text.as_bytes()[..5].eq_ignore_ascii_case(b"file:") {
        let rest = text[5..].replace('\\', "/");
        let slashes = rest.len() - rest.trim_start_matches('/').len();
        let path = &rest[slashes..];
        if path.is_empty() {
            return None;
        }
        if slashes == 2 {
            // file://localhost/… は、このコンピューターのファイル
            if let Some(local) = path.strip_prefix("localhost/") {
                return Some(format!("file:///{local}"));
            }
            // file://server/share/… は、ほかのコンピューターのファイル
            if !has_drive(path) {
                return Some(format!("file://{path}"));
            }
        }
        return Some(format!("file:///{path}"));
    }
    if has_drive(text) {
        return Some(format!("file:///{}", encode_path(text)));
    }
    if let Some(share) = text.strip_prefix("\\\\") {
        return (!share.is_empty()).then(|| format!("file://{}", encode_path(share)));
    }
    if text.starts_with('/') && !text.starts_with("//") {
        return Some(format!("file://{}", encode_path(text)));
    }
    if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        let home = home?.to_str()?.trim_end_matches(['/', '\\']);
        let root = if home.starts_with('/') { "" } else { "/" };
        return Some(format!(
            "file://{root}{}/{}",
            encode_path(home),
            encode_path(rest)
        ));
    }
    None
}

/// URL の欄に書いたものを、開く場所にする。手元のファイルのパスは `file:` の URL にし、
/// URL らしくなければ検索する。
pub fn normalize(input: &str) -> String {
    let text = input.trim();
    if text.is_empty() {
        return BLANK.to_owned();
    }
    // アーティファクトは、文章に書くリンクでもページの場所でも、そのページを開く
    if let Some(url) = crate::artifact::target(text) {
        return url;
    }
    if let Some(url) = file_url(text, dirs::home_dir().as_deref()) {
        return url;
    }
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("about:")
        || lower.starts_with("data:")
    {
        return text.to_owned();
    }
    let looks_like_host = !text.contains(char::is_whitespace)
        && (text.contains('.') || text.starts_with("localhost"))
        && !text.starts_with('.')
        && !text.ends_with('.');
    if looks_like_host {
        let local = lower.starts_with("localhost") || lower.starts_with("127.");
        return format!("{}://{text}", if local { "http" } else { "https" });
    }
    let mut query = String::new();
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                query.push(*byte as char)
            }
            b' ' => query.push('+'),
            _ => query.push_str(&format!("%{byte:02X}")),
        }
    }
    format!("{SEARCH}{query}")
}

// ---- 開いているページ（ターミナルと同じ一覧に入る） ----

impl Terms {
    /// 写しで、届いたページの一覧に合わせる。
    pub(crate) fn take_pages(&mut self, pages: Vec<PageShown>) {
        let mut old = std::mem::take(&mut self.pages);
        for shown in pages {
            let mut page = match old.iter().position(|p| p.id == shown.id) {
                Some(at) => old.remove(at),
                None => Page::new(shown.id, shown.url.clone()),
            };
            page.take(shown);
            self.pages.push(page);
        }
    }

    pub fn page(&self, id: u64) -> Option<&Page> {
        self.pages.iter().find(|page| page.id == id)
    }

    pub(crate) fn page_mut(&mut self, id: u64) -> Option<&mut Page> {
        self.pages.iter_mut().find(|page| page.id == id)
    }

    /// 見ているページ。ターミナルか AI のタブを見ていれば `None`。
    pub fn active_page(&self) -> Option<&Page> {
        self.active.and_then(|id| self.page(id))
    }

    /// ページを新しいタブで開いて、そのタブを見せる。同じ場所のタブがあれば、それを見せる。
    pub fn open_page(&mut self, url: &str, cx: &mut Context<Self>) -> Option<u64> {
        self.open_page_for(url, None, cx)
    }

    /// [`Terms::open_page`] の、タスク `task` から開く形。ページは開いたタスクを覚え、
    /// 右にそのタスクの詳細を並べられる。同じ場所のタブがあれば、そのタブがこのタスクを覚える。
    pub fn open_page_for(
        &mut self,
        url: &str,
        task: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if self.ask_owner(cx, || term::mirror::Cmd::OpenPage {
            url: url.to_owned(),
            task: task.map(str::to_owned),
        }) {
            return None;
        }
        self.error = None;
        if !self.db.read(cx).unlocked {
            return None;
        }
        let url = normalize(url);
        if url != BLANK {
            let same = self.pages.iter_mut().find(|p| !p.popup && p.url == url);
            if let Some(page) = same {
                let id = page.id;
                if let Some(task) = task {
                    page.task = Some(task.to_owned());
                }
                self.activate(Some(id), cx);
                self.save_pages(cx);
                return Some(id);
            }
        }
        let id = self.next;
        self.next += 1;
        let mut page = Page::new(id, url.clone());
        page.task = task.map(str::to_owned);
        self.pages.push(page);
        self.active = Some(id);
        self.focus_wanted = false;
        // 何も開いていないタブは、すぐに場所を書けるようにする
        self.focus_bar = url == BLANK;
        self.save_pages(cx);
        cx.notify();
        Some(id)
    }

    /// ページの右に、そのページを開いたタスクの詳細を並べる・並べるのをやめる。
    pub fn set_task_side(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::SetTaskSide { on }) {
            return;
        }
        if self.task_side == on {
            return;
        }
        let saved = self.db.update(cx, |db, _| {
            db.store.set_setting(TASK_SIDE_SETTING, on.then_some("1"))
        });
        match saved {
            Ok(()) => self.task_side = on,
            Err(e) => self.fail(format!("タスクの詳細の表示を保存できませんでした: {e}"), cx),
        }
        cx.notify();
    }

    /// ページの右に並べたタスクの詳細の幅を変える。ドラッグの途中は `save` なしで呼び、
    /// 放したときに保存する。
    pub fn set_task_side_width(&mut self, width: f32, save: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::SetTaskSideWidth { width, save }) {
            return;
        }
        let width = width.max(TASK_SIDE_MIN).round();
        if width != self.task_side_width {
            self.task_side_width = width;
            cx.notify();
        }
        if !save {
            return;
        }
        let text = width.to_string();
        let value = (width != TASK_SIDE_WIDTH).then_some(text.as_str());
        let saved = self.db.update(cx, |db, _| {
            db.store.set_setting(TASK_SIDE_WIDTH_SETTING, value)
        });
        if let Err(e) = saved {
            self.fail(format!("タスクの詳細の幅を保存できませんでした: {e}"), cx);
        }
    }

    /// ページの右にタスクの詳細を並べているかと、その幅を読む。
    pub(crate) fn restore_task_side(&mut self, cx: &mut Context<Self>) {
        let read = {
            let store = &self.db.read(cx).store;
            store
                .setting(TASK_SIDE_SETTING)
                .and_then(|on| Ok((on, store.setting(TASK_SIDE_WIDTH_SETTING)?)))
        };
        match read {
            Ok((on, width)) => {
                self.task_side = on.as_deref() == Some("1");
                self.task_side_width = width
                    .and_then(|w| w.parse::<f32>().ok())
                    .filter(|w| w.is_finite())
                    .map_or(TASK_SIDE_WIDTH, |w| w.max(TASK_SIDE_MIN));
            }
            Err(e) => self.fail(format!("タスクの詳細の表示を読めませんでした: {e}"), cx),
        }
    }

    /// ページを小さなウィンドウ用に作る。タブの並びには出さず、場所も残さない。
    /// ウィンドウは [`crate::browser_popup::open`] が開く。
    pub(crate) fn open_popup_page(&mut self, url: &str, cx: &mut Context<Self>) -> Option<u64> {
        if self.ask_owner(cx, || term::mirror::Cmd::OpenPopupPage {
            url: url.to_owned(),
        }) {
            return None;
        }
        self.error = None;
        if !self.db.read(cx).unlocked {
            return None;
        }
        let id = self.next;
        self.next += 1;
        let mut page = Page::new(id, normalize(url));
        page.popup = true;
        self.pages.push(page);
        cx.notify();
        Some(id)
    }

    /// 小さなウィンドウのページを、ブラウザのタブに移して見せる。ウィンドウは閉じる。
    /// 戻すウィンドウは `None`。開いていたウィンドウ（閉じたあとに呼んだときは `None`）を返す。
    pub(crate) fn dock_popup(
        &mut self,
        id: u64,
        cx: &mut Context<Self>,
    ) -> Option<AnyWindowHandle> {
        let page = self.page_mut(id).filter(|p| p.popup)?;
        page.popup = false;
        let window = page.popup_window.take();
        // ウィンドウを閉じる前に部品を捨てる。タブで見せるときに、そのウィンドウで作り直す
        page.engine = None;
        page.window = None;
        page.shown = false;
        page.focused = false;
        page.bounds = None;
        page.forget_shot();
        self.activate(Some(id), cx);
        self.save_pages(cx);
        cx.notify();
        window
    }

    /// ウィンドウを閉じる前に、そこに置いたページの部品を捨てる。
    /// タブのページは、ほかのウィンドウで見せるときに作り直す。
    pub(crate) fn drop_engines_in(&mut self, window: WindowId, cx: &mut Context<Self>) {
        let remote = self.remote;
        for page in &mut self.pages {
            if page.window != Some(window) {
                continue;
            }
            if remote && page.engine.is_some() {
                // 持ち主に、このページを動かす口を捨ててもらう
                let cmd = term::mirror::Cmd::Released { page: page.id };
                if !crate::ipc::call(term::mirror::KEY, &cmd, cx) {
                    eprintln!(
                        "ページを閉じたことを、シェルを動かしているウィンドウに送れませんでした"
                    );
                }
            }
            page.engine = None;
            page.window = None;
            page.shown = false;
            page.focused = false;
            page.bounds = None;
            page.forget_shot();
        }
    }

    /// 見ているページか、`id` のページ。
    fn target_page(&self, id: Option<u64>) -> Option<u64> {
        id.or(self.active)
            .filter(|id| self.page(*id).is_some_and(|p| p.reader.is_none()))
    }

    /// 見せずに読むページを足す。タブの並びには出さず、場所も残さない。
    /// 部品は [`watch_reader`] が作る（描かないページなので、描くときには作られない）。
    fn open_reader(&mut self, url: &str) -> Result<u64, String> {
        // 読み終わる前に捨てられた（チャットを止めた）ページを片付ける
        let old: Vec<u64> = self
            .pages
            .iter()
            .filter(|p| p.reader.is_some_and(|born| born.elapsed() > READER_LIFE))
            .map(|p| p.id)
            .collect();
        for id in old {
            self.close_reader(id);
        }
        let id = self.next;
        self.next += 1;
        let mut page = Page::new(id, url.to_owned());
        page.popup = true;
        page.reader = Some(Instant::now());
        page.bounds = Some(Bounds {
            origin: Point::default(),
            size: gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(900.)),
        });
        self.pages.push(page);
        Ok(id)
    }

    /// 見せずに読むページを捨てる。
    fn close_reader(&mut self, id: u64) {
        self.pages.retain(|p| p.id != id || p.reader.is_none());
    }

    /// 場所を開く。URL らしくなければ検索する。
    pub fn navigate(&mut self, id: u64, input: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::Navigate {
            id,
            input: input.to_owned(),
        }) {
            return;
        }
        let url = normalize(input);
        let Some(page) = self.page_mut(id) else {
            return;
        };
        page.url = url.clone();
        page.title = None;
        let failed = match page.engine.clone() {
            Some(engine) => {
                page.loading = true;
                engine.load(&url).err()
            }
            // まだ作っていなければ、作るときにこの場所を開く。作っている途中なら、作り終わってから開く
            None => {
                if page.creating {
                    page.go_after = Some(url.clone());
                }
                None
            }
        };
        if let Some(error) = failed {
            self.fail(format!("{url} を開けませんでした: {error}"), cx);
        }
        self.save_pages(cx);
        cx.notify();
    }

    /// 戻る・進む・読み込み直す・止める。
    pub fn page_step(&mut self, id: u64, step: Step, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::PageStep { id, step }) {
            return;
        }
        let Some(page) = self.page_mut(id) else {
            return;
        };
        if step == Step::Reload && page.engine.is_none() {
            // 開けなかったページは、もう一度作る
            page.error = None;
            cx.notify();
            return;
        }
        let Some(engine) = page.engine.clone() else {
            return;
        };
        let result = match step {
            Step::Back => engine.back(),
            Step::Forward => engine.forward(),
            Step::Reload => engine.reload(),
            Step::Stop => engine.stop(),
        };
        match result {
            Ok(()) => {
                if step == Step::Stop {
                    page.loading = false;
                }
            }
            Err(e) => self.fail(format!("{}できませんでした: {e}", step.label()), cx),
        }
        cx.notify();
    }

    /// ページの拡大率を 1 段変える・100% に戻す。変えたら、拡大率を少しのあいだ目立たせて出す。
    pub fn zoom_page(&mut self, id: u64, step: Zoom, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || term::mirror::Cmd::ZoomPage { id, step }) {
            return;
        }
        let Some(page) = self.page_mut(id) else {
            return;
        };
        let to = zoom_step(page.zoom, step);
        if let Some(engine) = page.engine.clone() {
            if let Err(e) = engine.zoom(to) {
                self.fail(format!("ページの拡大率を変更できませんでした: {e}"), cx);
                return;
            }
        }
        let entering = !page.zoom_badge();
        page.zoom = to;
        // 拡大率が変わると見た目も変わるので、撮った画像を捨てる
        page.forget_shot();
        page.zoom_turn += 1;
        if entering {
            page.zoom_entered = page.zoom_turn;
        }
        page.zoom_recent = true;
        page.zoom_leaving = false;
        let turn = page.zoom_turn;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ZOOM_SHOWN).await;
            // タブを閉じていれば、何もしない
            let leaving = this
                .update(cx, |this, cx| {
                    let page = this.page_mut(id).filter(|p| p.zoom_turn == turn)?;
                    page.zoom_recent = false;
                    page.zoom_leaving = is_actual_size(page.zoom);
                    cx.notify();
                    Some(page.zoom_leaving)
                })
                .ok()
                .flatten()
                .unwrap_or(false);
            if !leaving {
                return;
            }
            cx.background_executor().timer(ZOOM_FADE).await;
            // タブを閉じていれば、何もしない
            let _ = this.update(cx, |this, cx| {
                if let Some(page) = this.page_mut(id).filter(|p| p.zoom_turn == turn) {
                    page.zoom_leaving = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// アーティファクトのページが頼んだデータを読み、ページに答える。頼んだあとでページがほかの場所へ
    /// 移っていたら答えない。
    fn answer_data(&mut self, id: u64, from: &str, asked: &str, cx: &mut Context<Self>) {
        let Some(page) = self.page(id) else {
            return;
        };
        let same = crate::artifact::host(from).is_some()
            && crate::artifact::host(&page.url) == crate::artifact::host(from);
        let Some(engine) = page.engine.clone().filter(|_| same) else {
            return;
        };
        let Some(shared) = cx.try_global::<crate::db::Shared>().map(|s| s.0.clone()) else {
            return;
        };
        let script = shared.update(cx, |db, _| {
            let unlocked = db.unlocked;
            crate::artifact::answer(asked, &mut db.store, unlocked)
        });
        let Some(script) = script else {
            return;
        };
        // 答えはページの中で受ける。スクリプトの結果は使わない
        if let Err(error) = engine.eval(&script, Box::new(|_| {})) {
            self.error =
                Some(format!("アーティファクトのページにデータを渡せませんでした: {error}").into());
            cx.notify();
        }
    }

    /// ページの中で押したキーを、そのページを置いているウィンドウのブラウザの画面で押したものとして扱う。
    /// アプリのキー（F11、Ctrl+J など）も、ここからいつもどおりに働く。
    fn page_key(&mut self, id: u64, key: &str, cx: &mut Context<Self>) {
        // ページのスクリプトは、どんな文字でも送れる。知らせると決めたキーだけを受ける
        if !crate::shell_keys::is_page_key(key) {
            return;
        }
        let Some(keystroke) = crate::shell_keys::keystroke(key) else {
            return;
        };
        let Some(here) = self.page(id).and_then(|p| p.window) else {
            return;
        };
        self.browser_focus
            .retain(|(_, focus)| focus.upgrade().is_some());
        let focus = self
            .browser_focus
            .iter()
            .find(|(window, _)| *window == here)
            .and_then(|(_, focus)| focus.upgrade());
        let Some(window) = cx.windows().into_iter().find(|w| w.window_id() == here) else {
            return;
        };
        // 押したキーの働きは、この一覧（Terms）を書き換えることがあるので、書き換え終わってから動かす
        cx.defer(move |cx| {
            // ウィンドウを閉じたばかりなら、押した先がない
            let _ = window.update(cx, |_, window, cx| {
                if let Some(focus) = &focus {
                    if !focus.contains_focused(window, cx) {
                        window.focus(focus, cx);
                    }
                }
                window.dispatch_keystroke(keystroke, cx);
            });
        });
    }

    /// ブラウザの画面のキーの入力先を覚える。ページの中で押したキーを、ここに届ける。
    pub(crate) fn note_browser_focus(&mut self, window: WindowId, focus: &FocusHandle) {
        self.browser_focus
            .retain(|(w, f)| *w != window && f.upgrade().is_some());
        self.browser_focus.push((window, focus.downgrade()));
    }

    /// ページにあるキーの入力先を、アプリの画面へ戻す（URL の欄や検索の欄に書くとき）。
    pub(crate) fn release_page(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(page) = self.page_mut(id) else {
            return;
        };
        if !std::mem::take(&mut page.focused) {
            return;
        }
        if let Some(engine) = page.engine.clone() {
            if let Err(e) = engine.focus_parent() {
                self.fail(format!("キーの入力先を戻せませんでした: {e}"), cx);
            }
        }
    }

    /// キーの入力先をページに移す。まだ見せていなければ、見せたときに移す。
    pub(crate) fn focus_page(&mut self, id: u64, cx: &mut Context<Self>) {
        self.focus_page = Some(id);
        cx.notify();
    }

    /// 最後に閉じたブラウザのタブを開き直す。
    pub fn reopen_page(&mut self, cx: &mut Context<Self>) -> Option<u64> {
        if self.ask_owner(cx, || term::mirror::Cmd::ReopenPage) {
            return None;
        }
        let (url, task) = self.closed_pages.pop()?;
        // 開いたタスクも戻す（右に並べる詳細も、閉じる前と同じ）
        let opened = self.open_page_for(&url, task.as_deref(), cx);
        match opened {
            // 閉じる前と同じく、ページの中でキーを使える
            Some(id) => self.focus_page = Some(id),
            // 開けなかったら（タブが多すぎるなど）、次にまた開き直せるように戻す
            None => self.closed_pages.push((url, task)),
        }
        opened
    }

    /// ページの中で `query` を探す。見つからなければ、検索の欄に出す。
    pub fn find_in_page(
        &mut self,
        id: u64,
        query: &str,
        backwards: bool,
        again: bool,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(cx, || term::mirror::Cmd::FindInPage {
            id,
            query: query.to_owned(),
            backwards,
            again,
        }) {
            return;
        }
        let events = self.page_events.clone();
        let Some(page) = self.page_mut(id) else {
            return;
        };
        page.find_turn += 1;
        page.find_missing = false;
        let Some(engine) = page.engine.clone().filter(|_| !query.is_empty()) else {
            cx.notify();
            return;
        };
        let turn = page.find_turn;
        let done = Box::new(move |found| {
            // アプリを閉じている途中なら、受け取る先がない
            let _ = events.try_send((id, Event::Found { turn, found }));
        });
        if let Err(e) = engine.find(query, backwards, again, done) {
            self.fail(format!("ページの中を検索できませんでした: {e}"), cx);
        }
        cx.notify();
    }

    /// ページを印刷する（OS の印刷のダイアログ）。
    pub fn print_page(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(engine) = self.page(id).and_then(|p| p.engine.clone()) else {
            return;
        };
        if let Err(e) = engine.print() {
            self.fail(format!("ページを印刷できませんでした: {e}"), cx);
        }
    }

    /// ページを PDF にして、ダウンロードの保存先（設定の決まりのフォルダ）に `name` で保存する。
    /// 同じ名前があれば番号を付ける。保存したファイルは、ダウンロードの一覧に出る。
    pub fn save_page_pdf(
        &mut self,
        id: u64,
        name: &str,
        setup: &crate::print_setup::PrintSetup,
        cx: &mut Context<Self>,
    ) {
        let dir = match crate::downloads::download_dir(cx) {
            Ok(dir) => dir,
            Err(e) => {
                self.fail(format!("PDF を保存できませんでした: {e}"), cx);
                return;
            }
        };
        let path = crate::downloads::unique_path(&dir, &crate::downloads::pdf_name(name));
        self.save_page_pdf_at(id, path, setup, cx);
    }

    /// ページを PDF にして `path` に保存する（保存先を聞いて選ばれた場所など）。
    pub fn save_page_pdf_at(
        &mut self,
        id: u64,
        path: PathBuf,
        setup: &crate::print_setup::PrintSetup,
        cx: &mut Context<Self>,
    ) {
        let Some(url) = self
            .page(id)
            .filter(|p| p.engine.is_some())
            .map(|p| p.url.clone())
        else {
            return;
        };
        if let Some(dir) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                self.fail(
                    format!("{} に PDF を保存できませんでした: {e}", dir.display()),
                    cx,
                );
                return;
            }
        }
        let downloads = crate::downloads::shared(cx);
        let item = downloads.update(cx, |d, cx| d.pdf_started(url, path.clone(), cx));
        // ページを選んで 1 枚に何ページも並べるときは、並べる前のページの数が要るので、先に 1 回数える。
        // それ以外は 1 回で作り、ページは保存したあとで選ぶ
        let counting = !setup.every_page() && setup.per_sheet() > 1;
        self.queue_pdf(
            PdfJob {
                id,
                target: PdfFor::Download(item),
                path,
                setup: setup.clone(),
                counting,
                pages: None,
            },
            cx,
        );
    }

    /// 印刷のプレビューを `setup` で作り直す。できるまでは前の画像を出したままにする。
    pub fn preview_pdf(
        &mut self,
        id: u64,
        setup: &crate::print_setup::PrintSetup,
        cx: &mut Context<Self>,
    ) {
        if self.page(id).and_then(|p| p.engine.as_ref()).is_none() {
            return;
        }
        self.preview_gen += 1;
        let gen = self.preview_gen;
        let preview = self.previews.entry(id).or_default();
        preview.gen = gen;
        preview.making = true;
        // まだ始めていない古いプレビューは作らない
        self.pdf_jobs
            .retain(|job| !(job.id == id && matches!(job.target, PdfFor::Preview(_))));
        self.queue_pdf(
            PdfJob {
                id,
                target: PdfFor::Preview(gen),
                path: crate::print_preview::temp_path(),
                setup: setup.clone(),
                counting: !setup.every_page() && setup.per_sheet() > 1,
                pages: None,
            },
            cx,
        );
        cx.notify();
    }

    /// ページの印刷のプレビュー。
    pub fn preview(&self, id: u64) -> Option<&Preview> {
        self.previews.get(&id)
    }

    /// 印刷のダイアログを閉じた。作っている途中のプレビューは、できても捨てる。
    pub fn end_preview(&mut self, id: u64) {
        self.previews.remove(&id);
        self.pdf_jobs
            .retain(|job| !(job.id == id && matches!(job.target, PdfFor::Preview(_))));
    }

    fn preview_current(&self, id: u64, gen: u64) -> bool {
        self.previews.get(&id).is_some_and(|p| p.gen == gen)
    }

    /// PDF の作成を順番に並べ、作れるものから始める。
    fn queue_pdf(&mut self, job: PdfJob, cx: &mut Context<Self>) {
        self.pdf_jobs.push_back(job);
        self.next_pdf(cx);
    }

    /// 作っている途中でないページの、次の PDF を始める。
    fn next_pdf(&mut self, cx: &mut Context<Self>) {
        while let Some(at) = self
            .pdf_jobs
            .iter()
            .position(|job| !self.pdf_running.contains(&job.id))
        {
            let Some(job) = self.pdf_jobs.remove(at) else {
                return;
            };
            let started = match self.page(job.id).and_then(|p| p.engine.clone()) {
                Some(engine) => self.pdf_pass(&engine, &job),
                None => Err("PDF にするページが閉じられました".to_owned()),
            };
            match started {
                Ok(()) => {
                    self.pdf_running.insert(job.id);
                }
                Err(e) => self.pdf_failed(job.id, job.target, &job.path, job.counting, e, cx),
            }
        }
    }

    /// PDF を作れなかった。保存なら一覧に、プレビューならダイアログに出す。
    fn pdf_failed(
        &mut self,
        id: u64,
        target: PdfFor,
        path: &std::path::Path,
        counting: bool,
        e: String,
        cx: &mut Context<Self>,
    ) {
        match target {
            PdfFor::Download(item) => {
                if counting {
                    crate::print_setup::discard(path);
                }
                crate::downloads::shared(cx).update(cx, |d, cx| d.pdf_done(item, Err(e), cx));
            }
            PdfFor::Preview(gen) => {
                crate::print_setup::discard(path);
                if let Some(preview) = self.previews.get_mut(&id).filter(|p| p.gen == gen) {
                    preview.making = false;
                    preview.pages.clear();
                    preview.error = Some(e);
                    cx.notify();
                }
            }
        }
    }

    /// PDF を 1 回作り始める。終わると [`Event::PdfSaved`] が届く。
    fn pdf_pass(&self, engine: &Rc<dyn Engine>, job: &PdfJob) -> Result<(), String> {
        let events = self.page_events.clone();
        let (id, target, counting) = (job.id, job.target, job.counting);
        let (saved, kept) = (job.path.clone(), Box::new(job.setup.clone()));
        let done: PdfDone = Box::new(move |result| {
            // アプリを閉じている途中なら、受け取る先がない
            let _ = events.try_send((
                id,
                Event::PdfSaved {
                    target,
                    result,
                    path: saved,
                    setup: kept,
                    counting,
                },
            ));
        });
        let mut pass = job.setup.clone();
        if counting {
            pass.per_sheet = 1;
        }
        engine.save_pdf(&job.path, &pass, job.pages.as_deref(), done)
    }

    /// PDF ができた（[`Event::PdfSaved`]）。数えた 1 回目なら作り直し、できたら仕上げる。
    fn pdf_saved(&mut self, job: PdfJob, result: Result<(), String>, cx: &mut Context<Self>) {
        let PdfJob {
            id,
            target,
            path,
            setup,
            counting,
            ..
        } = job;
        if let PdfFor::Preview(gen) = target {
            if !self.preview_current(id, gen) {
                crate::print_setup::discard(&path);
                return;
            }
        }
        if let Err(e) = result {
            self.pdf_failed(id, target, &path, counting, e, cx);
            return;
        }
        if counting {
            // 数えたページの数から選んだページを決めて、もう 1 回作る
            let counted = {
                let (path, setup) = (path.clone(), setup.clone());
                cx.background_spawn(async move {
                    let count = crate::print_setup::page_count(&path);
                    crate::print_setup::discard(&path);
                    setup.selected(count?)
                })
            };
            cx.spawn(async move |this, cx| {
                let pages = counted.await;
                // アプリを閉じている途中なら、作る先がない
                let _ = this.update(cx, |this, cx| match pages {
                    Ok(pages) => this.queue_pdf(
                        PdfJob {
                            id,
                            target,
                            path,
                            setup,
                            counting: false,
                            pages: Some(pages),
                        },
                        cx,
                    ),
                    Err(e) => this.pdf_failed(id, target, &path, false, e, cx),
                });
            })
            .detach();
            return;
        }
        // ページを選び、フォントを埋め込んでいるかを確かめてから、できたことにする
        let select = !setup.every_page() && setup.per_sheet() == 1;
        match target {
            PdfFor::Download(item) => {
                let downloads = crate::downloads::shared(cx);
                let finished = cx.background_spawn(async move {
                    crate::print_setup::finish(&path, &setup, select)
                });
                cx.spawn(async move |_, cx| {
                    let result = finished.await;
                    downloads.update(cx, |d, cx| d.pdf_done(item, result, cx));
                })
                .detach();
            }
            PdfFor::Preview(gen) => {
                // 保存するときと同じように仕上げてから、ページの画像にする。PDF は残さない
                let made = cx.background_spawn(async move {
                    let pages = crate::print_setup::finish(&path, &setup, select)
                        .and_then(|()| crate::print_preview::render(&path));
                    crate::print_setup::discard(&path);
                    pages
                });
                cx.spawn(async move |this, cx| {
                    let pages = made.await;
                    // アプリを閉じている途中なら、出す先がない
                    let _ = this.update(cx, |this, cx| {
                        let Some(preview) = this.previews.get_mut(&id).filter(|p| p.gen == gen)
                        else {
                            return;
                        };
                        preview.making = false;
                        match pages {
                            Ok(pages) => {
                                preview.pages = pages;
                                preview.error = None;
                            }
                            Err(e) => {
                                preview.pages.clear();
                                preview.error = Some(e);
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    /// 印刷のダイアログやダウンロードの一覧を、ページの上に描く。描く前（prepaint）に、描くたびに呼ぶ。
    /// 描いている間は、ページを隠して画像を出す。
    fn cover_page(&mut self, id: u64, window: &Window) {
        let here = window.window_handle().window_id();
        let frame = *self.frames.entry(here).or_default();
        if let Some(page) = self.page_mut(id) {
            page.covered = Some((here, frame));
        }
    }

    /// ページを閉じる（[`Terms::close`] から呼ぶ）。
    pub(crate) fn remove_page(&mut self, id: u64, cx: &mut Context<Self>) -> bool {
        let Some(at) = self.pages.iter().position(|page| page.id == id) else {
            return false;
        };
        // 部品を捨てると、ウィンドウからも消える
        let page = self.pages.remove(at);
        // 待っている PDF は作れない。作っている途中のものは、部品と一緒に終わる
        self.pdf_running.remove(&id);
        self.previews.remove(&id);
        let (waiting, rest) = std::mem::take(&mut self.pdf_jobs)
            .into_iter()
            .partition::<Vec<_>, _>(|job| job.id == id);
        self.pdf_jobs = rest.into();
        for job in waiting {
            self.pdf_failed(
                job.id,
                job.target,
                &job.path,
                job.counting,
                "PDF にするページが閉じられました".to_owned(),
                cx,
            );
        }
        if opens_inside(&page.url) {
            self.closed_pages.push((page.url, page.task));
            let over = self.closed_pages.len().saturating_sub(MAX_CLOSED);
            self.closed_pages.drain(..over);
        }
        self.save_pages(cx);
        true
    }

    /// 開いているページの場所を残す。
    fn save_pages(&mut self, cx: &mut Context<Self>) {
        // 保存するのは持ち主
        if self.remote {
            return;
        }
        let urls: Vec<&str> = self
            .pages
            .iter()
            .filter(|p| !p.popup)
            .map(|p| p.url.as_str())
            .filter(|url| *url != BLANK && opens_inside(url))
            .collect();
        let value = (!urls.is_empty()).then(|| json!(urls).to_string());
        // タスクから開いたタブは、開いたタスクも残す。タブと同じ並びで、タスクのないタブは null。
        // 同じ場所のタブが 2 つあっても、どちらのタブのタスクか分かる
        let tasks: Vec<Option<&str>> = self
            .pages
            .iter()
            .filter(|p| !p.popup && p.url != BLANK && opens_inside(&p.url))
            .map(|p| p.task.as_deref())
            .collect();
        let tasks = tasks
            .iter()
            .any(Option::is_some)
            .then(|| json!(tasks).to_string());
        if value != self.saved_pages {
            let saved = self.db.update(cx, |db, _| {
                db.store.set_setting(TABS_SETTING, value.as_deref())
            });
            match saved {
                Ok(()) => self.saved_pages = value,
                Err(e) => self.fail(format!("ブラウザのタブを保存できませんでした: {e}"), cx),
            }
        }
        if tasks != self.saved_page_tasks {
            let saved = self.db.update(cx, |db, _| {
                db.store.set_setting(TAB_TASKS_SETTING, tasks.as_deref())
            });
            match saved {
                Ok(()) => self.saved_page_tasks = tasks,
                Err(e) => self.fail(format!("ブラウザのタブを保存できませんでした: {e}"), cx),
            }
        }
    }

    /// 開いているアーティファクトのページを、中身が変わっていたら読み直す。データが変わるたびに呼ぶ。
    pub(crate) fn refresh_artifacts(&mut self, cx: &mut Context<Self>) {
        // 読み直すのは持ち主（写しの部品には、持ち主から頼みが届く）
        if self.remote {
            return;
        }
        if !self.pages.iter().any(|p| crate::artifact::is_page(&p.url)) {
            return;
        }
        let mut failed = None;
        {
            let store = &self.db.read(cx).store;
            for page in &mut self.pages {
                let Some(id) = crate::artifact::id_in(&page.url) else {
                    page.artifact_at = None;
                    continue;
                };
                // 消されたアーティファクトは、見つからないページに読み直す
                let now = match store.artifact_stamp(&id) {
                    Ok(stamp) => (id, stamp),
                    Err(e) => {
                        failed = Some(format!("アーティファクトを読めませんでした: {e}"));
                        continue;
                    }
                };
                let before = page.artifact_at.replace(now.clone());
                if before.is_some_and(|before| before != now) {
                    if let Some(engine) = page.engine.clone() {
                        page.forget_shot();
                        if let Err(e) = engine.reload() {
                            failed = Some(format!("アーティファクトを読み直せませんでした: {e}"));
                        }
                    }
                }
            }
        }
        if let Some(text) = failed {
            self.fail(text, cx);
        }
    }

    /// 前に開いていたページを並べる。ページは見せるときに作る。
    pub(crate) fn restore_pages(&mut self, cx: &mut Context<Self>) {
        let saved: Option<String> = match self.db.read(cx).store.setting(TABS_SETTING) {
            Ok(saved) => saved,
            Err(e) => {
                self.fail(format!("ブラウザのタブを読めませんでした: {e}"), cx);
                return;
            }
        };
        let Some(saved) = saved else {
            return;
        };
        let urls: Vec<String> = match serde_json::from_str(&saved) {
            Ok(urls) => urls,
            Err(e) => {
                self.fail(format!("ブラウザのタブを読めませんでした: {e}"), cx);
                return;
            }
        };
        // タブを開いたタスク。読めなければ、タブだけを戻して、読めなかったことを出す
        let saved_tasks = match self.db.read(cx).store.setting(TAB_TASKS_SETTING) {
            Ok(saved) => saved,
            Err(e) => {
                self.fail(format!("ブラウザのタブのタスクを読めませんでした: {e}"), cx);
                None
            }
        };
        let tasks: Vec<Option<String>> = match saved_tasks.as_deref() {
            Some(text) => match serde_json::from_str(text) {
                Ok(tasks) => tasks,
                Err(e) => {
                    self.fail(format!("ブラウザのタブのタスクを読めませんでした: {e}"), cx);
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        // タスクはタブと同じ並び。数が合わなければ（ほかの版が書いたなど）、タスクは戻さない
        let tasks = if tasks.len() == urls.len() {
            tasks
        } else {
            if !tasks.is_empty() {
                self.fail(
                    "ブラウザのタブのタスクが、タブの数と合わないので読めませんでした".to_owned(),
                    cx,
                );
            }
            vec![None; urls.len()]
        };
        for (url, task) in urls.into_iter().zip(tasks) {
            if !opens_inside(&url) {
                continue;
            }
            let id = self.next;
            self.next += 1;
            let mut page = Page::new(id, url);
            page.task = task;
            self.pages.push(page);
        }
        self.saved_pages = Some(saved);
        self.saved_page_tasks = saved_tasks;
    }

    /// OS の部品からの知らせ。
    pub(crate) fn on_page_event(&mut self, id: u64, event: Event, cx: &mut Context<Self>) {
        if self.remote {
            // ページの様子とタブの操作は持ち主へ回す。キー・拡大・マウス・画像は、このウィンドウで扱う
            if let Some(note) = remote::Note::of(&event) {
                let engine = self.page(id).and_then(|p| p.engine.clone());
                let url = engine.as_ref().and_then(|e| e.url());
                let history = engine.map_or((false, false), |e| e.history());
                self.ask_owner(cx, || term::mirror::Cmd::PageNote {
                    page: id,
                    note,
                    url,
                    history,
                });
            }
            if !matches!(
                event,
                Event::Focused
                    | Event::Pointer(_)
                    | Event::Snapshot { .. }
                    | Event::Zoom(_)
                    | Event::Lock
                    | Event::Key(_)
            ) {
                return;
            }
        }
        // 見せずに読むページは、タブや外のアプリを開かない（Slack のページは Slack のアプリを開こうとする）。
        // 受けるのは、読み込みの知らせとダウンロードだけ
        if self.page(id).is_some_and(|p| p.reader.is_some())
            && !matches!(event, Event::Load { .. } | Event::Download(_))
        {
            return;
        }
        if event == Event::Focused {
            self.new_windows.page_pressed(id);
        }
        match event {
            Event::NewTab(url) => {
                let opens = self.new_windows.asked(id, &url, Instant::now());
                if opens == Opens::Window {
                    // 部品の頼みそのものなので、同じ頼みはもう届かない。続けて押した同じリンクも開く
                    self.open_popup(id, url, cx);
                    return;
                }
                let echo = opens == Opens::Nothing;
                // Web のページからは、手元のファイルを開かせない
                let from_file = self.page(id).is_some_and(|p| is_file(&p.url));
                // ページが開けるのは Web のページだけ（検索や、ほかのアーティファクトにはしない）
                let from_artifact = self
                    .page(id)
                    .is_some_and(|p| crate::artifact::is_page(&p.url));
                if from_artifact && !is_web(&url) {
                    return;
                }
                if !echo && (!is_file(&url) || from_file) {
                    self.open_page(&url, cx);
                }
                return;
            }
            Event::Popup(url) => {
                if is_web(&url) {
                    self.new_windows.opened_popup(&url, Instant::now());
                    self.open_popup(id, url, cx);
                }
                return;
            }
            Event::WindowHint(hint) => {
                self.new_windows.hint(id, hint, Instant::now());
                return;
            }
            Event::External(url) => {
                cx.open_url(&url);
                return;
            }
            Event::Zoom(step) => {
                self.zoom_page(id, step, cx);
                return;
            }
            // ページに入力が移っているとキーはアプリに届かないので、ページから知らせを受ける
            Event::Lock => {
                // 設定を開くときはこの一覧も読むので、更新を終えてから
                cx.defer(crate::lock_now_or_settings);
                return;
            }
            Event::Key(key) => {
                self.page_key(id, &key, cx);
                return;
            }
            Event::Data { from, asked } => {
                self.answer_data(id, &from, &asked, cx);
                return;
            }
            Event::Found { turn, found } => {
                if let Some(page) = self.page_mut(id).filter(|p| p.find_turn == turn) {
                    page.find_missing = !found;
                    cx.notify();
                }
                return;
            }
            // ページを閉じたあとに終わったものも、一覧には出す
            Event::Download(note) => {
                crate::downloads::shared(cx).update(cx, |d, cx| d.on_note(note, cx));
                return;
            }
            Event::PdfSaved {
                target,
                result,
                path,
                setup,
                counting,
            } => {
                self.pdf_running.remove(&id);
                let job = PdfJob {
                    id,
                    target,
                    path,
                    setup: *setup,
                    counting,
                    pages: None,
                };
                self.pdf_saved(job, result, cx);
                self.next_pdf(cx);
                return;
            }
            _ => {}
        }
        let events = self.page_events.clone();
        let Some(page) = self.page_mut(id) else {
            return;
        };
        let failed = match event {
            Event::Pointer(true) => {
                page.forget_shot();
                return;
            }
            // メニューを開くときはマウスがページの外にあるので、出たときに撮っておく
            Event::Pointer(false) => page.shoot(&events).err(),
            Event::Snapshot { gen, image } => {
                if gen != page.shot_gen {
                    // 撮っている間にページが変わった
                    return;
                }
                page.shooting = None;
                match image {
                    Ok(image) => {
                        page.shot = Some(image);
                        None
                    }
                    Err(e) => {
                        page.shot_failed = true;
                        Some(e)
                    }
                }
            }
            event => {
                self.on_page_change(id, event, cx);
                return;
            }
        };
        if let Some(e) = failed {
            self.fail(
                format!("メニューの後ろに出すページの画像を作れませんでした: {e}"),
                cx,
            );
        }
        cx.notify();
    }

    /// ページの場所・題名・読み込みの知らせ。
    fn on_page_change(&mut self, id: u64, event: Event, cx: &mut Context<Self>) {
        // 読み込みが始まったときのアーティファクトの版。あとで変わったら読み直す（refresh_artifacts）
        let started = matches!(event, Event::Load { done: false, .. });
        let Some(page) = self.page_mut(id) else {
            return;
        };
        match event {
            Event::Load { done, url } => {
                page.forget_shot();
                page.loading = !done;
                if !url.is_empty() {
                    page.url = url;
                }
            }
            Event::Title(title) => {
                let title = title.trim();
                page.title = (!title.is_empty()).then(|| title.to_owned().into());
            }
            Event::Focused => {
                page.focused = true;
                page.forget_shot();
            }
            // 場所は下で OS の部品から読む
            Event::Moved => {}
            Event::NewTab(_)
            | Event::Popup(_)
            | Event::WindowHint(_)
            | Event::External(_)
            | Event::Zoom(_)
            | Event::Lock
            | Event::Key(_)
            | Event::Data { .. }
            | Event::Found { .. }
            | Event::Download(_)
            | Event::PdfSaved { .. }
            | Event::Pointer(_)
            | Event::Snapshot { .. } => {}
        }
        if let Some(engine) = page.engine.clone() {
            // ページの中だけで場所が変わるもの（GitHub など）は、読み込みの知らせが来ない
            if let Some(url) = engine.url().filter(|url| !url.is_empty()) {
                page.url = url;
            }
            (page.can_back, page.can_forward) = engine.history();
        }
        let shown = crate::artifact::id_in(&page.url);
        let known = page.artifact_at.as_ref().map(|(id, _)| id);
        if shown.is_none() {
            page.artifact_at = None;
        } else if started || shown.as_ref() != known {
            self.stamp_artifact(id, cx);
        }
        self.save_pages(cx);
        cx.notify();
    }

    /// 開いたアーティファクトの今の版を覚える。
    fn stamp_artifact(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.remote {
            return;
        }
        let Some(shown) = self
            .page_mut(id)
            .and_then(|page| crate::artifact::id_in(&page.url))
        else {
            return;
        };
        match self.db.read(cx).store.artifact_stamp(&shown) {
            Ok(stamp) => {
                // 開いたアーティファクトには、ページの保存先ができる。消したあとで片付けられるように覚える
                // （見せずに開くページは、その片付けのためのもの）
                let reader = self.page(id).is_some_and(|p| p.reader.is_some());
                if stamp.is_some() && !reader {
                    let remembered = self.db.update(cx, |db, _| {
                        crate::artifact::remember_opened(&mut db.store, &shown)
                    });
                    if let Err(e) = remembered {
                        self.fail(
                            format!("開いたアーティファクトを保存できませんでした: {e}"),
                            cx,
                        );
                    }
                }
                if let Some(page) = self.page_mut(id) {
                    page.artifact_at = Some((shown, stamp));
                }
            }
            Err(e) => self.fail(format!("アーティファクトを読めませんでした: {e}"), cx),
        }
    }

    /// 描いたページの場所。描く前（prepaint）に呼ぶ。まだ部品がなければ、描き終わってから作る。
    fn place_page(&mut self, id: u64, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let here = window.window_handle().window_id();
        let frame = *self.frames.entry(here).or_default();
        let Some(page) = self.page_mut(id) else {
            return;
        };
        page.painted = Some((here, frame));
        if page.engine.is_some() && page.window != Some(here) {
            // ほかのウィンドウに置いていたページを、このウィンドウへ移す（作り直す）
            if let Some(engine) = page.engine.take() {
                if page.shown {
                    // 隠せなくても、捨てれば消える
                    let _ = engine.show(false);
                }
            }
            page.shown = false;
            page.window = None;
            page.forget_shot();
        }
        match page.engine.clone() {
            Some(engine) => {
                if page.bounds != Some(bounds) {
                    page.bounds = Some(bounds);
                    page.forget_shot();
                    if let Err(e) = engine.place(bounds) {
                        page.error = Some(format!("ページを置けませんでした: {e}").into());
                    }
                }
            }
            None if !page.creating && page.error.is_none() => {
                page.creating = true;
                page.bounds = Some(bounds);
                let terms = term::shared(cx);
                window.defer(cx, move |window, cx| {
                    terms.update(cx, |terms, cx| terms.create_engine(id, window, cx));
                });
            }
            None => {}
        }
    }

    /// `id` のページから頼まれた `url` を、小さなウィンドウで開く。
    fn open_popup(&mut self, id: u64, url: String, cx: &mut Context<Self>) {
        let from = self.page(id).and_then(|p| p.window);
        // ウィンドウを開くと、その中の画面がこの一覧を読むので、更新を終えてから開く
        cx.defer(move |cx| crate::browser_popup::open(&url, from, cx));
    }

    /// ページの部品を作って、ウィンドウに置く。
    ///
    /// 作るのは、アプリの状態を借りていない所。Windows の WebView2 は、作り終わるまで自分でメッセージを
    /// 回して待ち、その間にタイマーや裏の仕事の続きが走る。ここ（`update` の中）で作ると、それらが
    /// アプリの状態を二重に借りて、アプリが落ちる。
    fn create_engine(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let events = self.page_events.clone();
        let building = self.building;
        let Some(page) = self.page_mut(id) else {
            return;
        };
        if page.engine.is_some() || building {
            // 1 つずつ作る。待ったページは、前のページを作り終えて描き直すときに作る
            page.creating = false;
            return;
        }
        let setup = Setup {
            id,
            url: page.url.clone(),
            bounds: page.bounds.unwrap_or_default(),
            events,
        };
        let ready = match cx.try_global::<Factory>() {
            Some(factory) => {
                let make = factory.0.clone();
                make(window, setup)
            }
            None => Err("このアプリではブラウザを使えません".to_owned()),
        };
        let build = match ready {
            Ok(build) => build,
            Err(e) => {
                self.engine_made(id, window.window_handle().window_id(), Some(Err(e)), cx);
                window.refresh();
                return;
            }
        };
        self.building = true;
        let here = window.window_handle();
        cx.spawn(async move |this, cx| {
            // 待っている間に閉じたウィンドウには置けない
            let open = here.update(cx, |_, _, _| ()).is_ok();
            // 閉じたときは作らない。ページがほかのウィンドウに出ていれば、そこで描くときに作る
            let made = open.then(build);
            // アプリが終わっていれば、作った部品はここで捨てる
            let _ = this.update(cx, |this, cx| {
                this.engine_made(id, here.window_id(), made, cx);
            });
            // 見せるかどうかは、次に描くときに決まる。閉じたウィンドウは描き直さない
            let _ = here.update(cx, |_, window, _| window.refresh());
        })
        .detach();
    }

    /// 作り終わった部品を、ページに持たせる。作っている間に閉じたページの部品は、ここで捨てる。
    fn engine_made(
        &mut self,
        id: u64,
        window: WindowId,
        made: Option<Result<Rc<dyn Engine>, String>>,
        cx: &mut Context<Self>,
    ) {
        self.building = false;
        // 待っていたページも、描き直すときに作る
        cx.notify();
        let Some(page) = self.page_mut(id) else {
            return;
        };
        page.creating = false;
        // 作らなかったときは、次に作るときに今の場所を開く
        let go = page.go_after.take();
        match made {
            None => {}
            Some(Ok(engine)) => {
                // ほかのウィンドウから移したページは、前の拡大率のまま出す
                if !is_actual_size(page.zoom) {
                    if let Err(e) = engine.zoom(page.zoom) {
                        page.error =
                            Some(format!("ページの拡大率を変更できませんでした: {e}").into());
                    }
                }
                page.window = Some(window);
                page.shown = false;
                page.loading = page.url != BLANK;
                page.error = None;
                // 作っている間に頼まれた移動は、作り始めたときの場所のあとに開く
                let failed = go.and_then(|url| {
                    page.url.clone_from(&url);
                    page.loading = true;
                    engine.load(&url).err().map(|e| (url, e))
                });
                page.engine = Some(engine);
                // 描いたから作った
                page.wanted = true;
                page.host_gen += 1;
                let gen = page.host_gen;
                self.pump(cx);
                // 写しのウィンドウに置いたら、持ち主はこの部品を動かすようになる
                self.ask_owner(cx, || term::mirror::Cmd::Hosted { page: id, gen });
                if let Some((url, error)) = failed {
                    self.fail(format!("{url} を開けませんでした: {error}"), cx);
                }
            }
            Some(Err(e)) => {
                page.error = Some(e.clone().into());
                // 持ち主の一覧にも出す（写しは届いた一覧で書き換わるので、作り直し続けない）
                self.ask_owner(cx, || term::mirror::Cmd::PageError { page: id, error: e });
            }
        }
    }

    /// Linux の GTK の知らせを進め続ける。ページがなくなったら止める。
    fn pump(&mut self, cx: &mut Context<Self>) {
        if self.pumping || !cfg!(target_os = "linux") {
            return;
        }
        self.pumping = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(12))
                .await;
            crate::webview::pump();
            let more = this
                .update(cx, |this, _| {
                    let more = this.pages.iter().any(|p| p.engine.is_some());
                    this.pumping = more;
                    more
                })
                .unwrap_or(false);
            if !more {
                break;
            }
        })
        .detach();
    }

    /// ウィンドウを描き終わる直前（いちばん最後に描く部品）に呼ぶ。
    /// このウィンドウで描かなかったページと、上にメニューやダイアログがあるときは隠す。
    /// `reused` は、画面の一部が前の絵を使った回（[`crate::part`]）。前の絵の中のページは
    /// 描き直していないので、全部を描いた最後の回からあとに描いたページを見せる。
    fn end_frame(&mut self, covered: bool, reused: bool, window: &mut Window, cx: &mut App) {
        let here = window.window_handle().window_id();
        let frame = self.frames.entry(here).or_default();
        let now = *frame;
        *frame += 1;
        let since = if reused {
            *self.full_frames.entry(here).or_insert(now)
        } else {
            self.full_frames.insert(here, now);
            now
        };
        let drawn = |at: Option<(WindowId, u64)>| at.is_some_and(|(w, f)| w == here && f >= since);
        let covered = covered || menus_open(cx);
        let events = self.page_events.clone();
        let mut waiting = false;
        let mut failed: Vec<String> = Vec::new();
        let focus_page = self.focus_page;
        let mut focused_page = false;
        let mut turned: Vec<(u64, bool)> = Vec::new();
        for page in &mut self.pages {
            if page.window != Some(here) {
                continue;
            }
            let Some(engine) = page.engine.clone() else {
                continue;
            };
            let wanted = drawn(page.painted);
            if page.wanted != wanted {
                page.wanted = wanted;
                turned.push((page.id, wanted));
            }
            // 印刷のダイアログは、そのページの上にだけ出る。この回に描いたものだけで隠す
            let covered = covered || drawn(page.covered);
            let mut visible = wanted && !covered;
            if wanted && covered && page.shown && page.shot.is_none() && !page.shot_failed {
                // 隠す前に画像を撮る。撮れるまで（長くても SHOT_WAIT）ページを見せておく
                if let Err(e) = page.shoot(&events) {
                    failed.push(format!(
                        "メニューの後ろに出すページの画像を作れませんでした: {e}"
                    ));
                }
                visible = page
                    .shooting
                    .is_some_and(|started| started.elapsed() < SHOT_WAIT);
            }
            waiting |= wanted && covered;
            if visible && page.shown && focus_page == Some(page.id) {
                // もう見せているページ
                focused_page = true;
                match engine.focus() {
                    Ok(()) => page.focused = true,
                    Err(e) => failed.push(format!("ページにキーの入力先を移せませんでした: {e}")),
                }
            }
            if visible == page.shown {
                continue;
            }
            if !visible && page.focused {
                // 隠したページに、キーの入力先を残さない
                page.focused = false;
                if let Err(e) = engine.focus_parent() {
                    failed.push(format!("キーの入力先を戻せませんでした: {e}"));
                }
            }
            match engine.show(visible) {
                Ok(()) => {
                    page.shown = visible;
                    if visible && std::mem::take(&mut page.shot_stale) {
                        page.shot = None;
                    }
                }
                Err(e) => failed.push(format!("ページを切り替えられませんでした: {e}")),
            }
            if page.shown && focus_page == Some(page.id) {
                // タブを切り替えたら、続けてページの中でキーを使えるようにする
                focused_page = true;
                match engine.focus() {
                    Ok(()) => page.focused = true,
                    Err(e) => failed.push(format!("ページにキーの入力先を移せませんでした: {e}")),
                }
            }
            // 隠している間に動かした場所は、OS によっては見せたときに戻る。見せたら置き直す
            if let (true, Some(bounds)) = (page.shown, page.bounds) {
                if let Err(e) = engine.place(bounds) {
                    failed.push(format!("ページを置けませんでした: {e}"));
                }
            }
        }
        if focused_page {
            self.focus_page = None;
        }
        if !turned.is_empty() {
            // ほかのウィンドウ（別のプロセスのものも）が、見せるのをやめたページを引き取れるようにする
            if self.remote {
                for (page, shown) in turned {
                    let cmd = term::mirror::Cmd::HostShown { page, shown };
                    if !crate::ipc::call(term::mirror::KEY, &cmd, cx) {
                        failed.push(
                            "ページを見せているかを、シェルを動かしているウィンドウに送れませんでした"
                                .to_owned(),
                        );
                    }
                }
            }
            let terms = term::shared(cx);
            cx.defer(move |cx| terms.update(cx, |_, cx| cx.notify()));
        }
        if let Some(error) = failed.into_iter().next() {
            self.error = Some(error.into());
        }
        // メニューを閉じたら、すぐに見せる。閉じたことはここでは分からないので、少したってから描き直す
        if waiting && !self.rechecking.contains(&here) {
            self.rechecking.push(here);
            let terms = term::shared(cx);
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(120))
                        .await;
                    // ウィンドウを閉じていれば、描く先がない
                    let _ = cx.update(|window, cx| {
                        terms.update(cx, |terms, _| terms.rechecking.retain(|w| *w != here));
                        window.refresh();
                    });
                })
                .detach();
        }
    }

    /// アプリの画面を押した。ページにあるキーの入力先を、アプリへ戻す。
    fn blur_pages(&mut self, window: WindowId) {
        for page in &mut self.pages {
            if page.window == Some(window) && std::mem::take(&mut page.focused) {
                if let Some(engine) = &page.engine {
                    if let Err(e) = engine.focus_parent() {
                        self.error = Some(format!("キーの入力先を戻せませんでした: {e}").into());
                    }
                }
            }
        }
    }

    /// ログインの情報とキャッシュを消す。開いているページがあれば OS の部品に頼み、
    /// なければ置き場所ごと消す。
    pub fn clear_browser_data(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.ask_owner(cx, || term::mirror::Cmd::ClearBrowserData) {
            return Ok(());
        }
        let engine = self.pages.iter().find_map(|p| p.engine.clone());
        let result = match engine {
            Some(engine) => engine.clear_data(),
            None => remove_profile(),
        };
        self.usage = None;
        cx.notify();
        result.map_err(|e| format!("ブラウザのデータを消せませんでした: {e}"))
    }
}

/// 戻る・進む・読み込み直す・止める。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Step {
    Back,
    Forward,
    Reload,
    Stop,
}

impl Step {
    fn label(self) -> &'static str {
        match self {
            Step::Back => "戻る操作が",
            Step::Forward => "進む操作が",
            Step::Reload => "読み込み直しが",
            Step::Stop => "読み込みの中止が",
        }
    }
}

// ---- メニュー ----

/// 開いているメニュー（右クリックのメニュー）。ページはメニューより手前に出るので、開いている間は隠す。
#[derive(Default)]
struct OpenMenus(Vec<NotedMenu>);

impl Global for OpenMenus {}

/// 開いたメニュー。右クリックのメニューの部品は、閉じたあとも押した所に残るので、
/// 部品が生きているかではなく、閉じた知らせ（DismissEvent）で閉じたことにする。
struct NotedMenu {
    menu: WeakEntity<PopupMenu>,
    closed: Rc<Cell<bool>>,
    _dismiss: Subscription,
}

impl NotedMenu {
    fn open(&self) -> bool {
        !self.closed.get() && self.menu.upgrade().is_some()
    }
}

/// メニューを開いた。メニューを作るとき（`scroll::Menus` やリンクのメニュー）に、その中で呼ぶ。
pub fn note_menu(cx: &mut Context<PopupMenu>) {
    let closed = Rc::new(Cell::new(false));
    let dismiss = {
        let closed = closed.clone();
        cx.subscribe_self(move |_, _: &DismissEvent, cx| {
            closed.set(true);
            // 閉じたらすぐにページを見せる
            cx.refresh_windows();
        })
    };
    let menu = cx.weak_entity();
    let menus = cx.default_global::<OpenMenus>();
    menus.0.retain(NotedMenu::open);
    menus.0.push(NotedMenu {
        menu,
        closed,
        _dismiss: dismiss,
    });
}

/// メニューやドロップダウンが開いているか。
pub fn menus_open(cx: &App) -> bool {
    cx.try_global::<OpenMenus>()
        .is_some_and(|menus| menus.0.iter().any(NotedMenu::open))
        || gpui_kit::component::GlobalState::is_in_deferred_context(cx)
}

/// ウィンドウの中身のいちばん最後に置く部品。ページを見せるか決め、リンクのメニューを出す。
/// `covered` は、ダイアログなどがページの上に出ているとき。
pub fn frame_end(covered: bool, window: &Window, cx: &App) -> AnyElement {
    frame_end_kept(covered, false, window, cx)
}

/// [`frame_end`] の、画面の一部が前の絵を使った回（`reused`）にも使える形。
pub fn frame_end_kept(covered: bool, reused: bool, window: &Window, cx: &App) -> AnyElement {
    let here = window.window_handle().window_id();
    let menu = cx
        .try_global::<LinkMenu>()
        .filter(|menu| menu.window == here)
        .map(|menu| (menu.menu.clone(), menu.at));
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_0()
        .child(
            canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    if cx.try_global::<term::SharedTerms>().is_none() {
                        return;
                    }
                    let terms = term::shared(cx);
                    terms.update(cx, |terms, cx| terms.end_frame(covered, reused, window, cx));
                    window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            term::shared(cx).update(cx, |terms, _| terms.blur_pages(here));
                        }
                    });
                },
            )
            .size_0(),
        )
        .children(menu.map(|(menu, at)| {
            deferred(
                anchored()
                    .position(at)
                    .snap_to_window_with_margin(gpui_kit::px(8.))
                    .child(menu),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY)
        }))
        .into_any_element()
}

// ---- リンク ----

/// 右クリックで開いた、リンクのメニュー。
struct LinkMenu {
    window: WindowId,
    menu: Entity<PopupMenu>,
    at: Point<Pixels>,
    _dismiss: Subscription,
}

impl Global for LinkMenu {}

/// 文章の中のリンクを押した。左とホイールはアプリ内ブラウザで開き、右はメニューを出す。
/// Web のページでないもの（タスクへのリンクなど）は、これまでどおり OS に渡す。
pub fn on_link(url: &SharedString, event: &ClickEvent, window: &mut Window, cx: &mut App) {
    link_pressed(url, None, event, window, cx)
}

/// タスク `task` の詳細の中のリンクを押したときの [`on_link`]。開いたページは、このタスクを覚える。
pub fn task_link(
    task: Option<&str>,
) -> impl Fn(&SharedString, &ClickEvent, &mut Window, &mut App) + Send + Sync + 'static {
    let task = task.map(str::to_owned);
    move |url, event, window, cx| link_pressed(url, task.as_deref(), event, window, cx)
}

fn link_pressed(
    url: &SharedString,
    task: Option<&str>,
    event: &ClickEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let (button, position) = match event {
        ClickEvent::Mouse(click) => (click.up.button, click.up.position),
        _ => (MouseButton::Left, window.mouse_position()),
    };
    // リンクで受け止める。ホイールクリックで、外側の自動スクロールを始めない
    cx.stop_propagation();
    // アーティファクトは、アプリ内ブラウザでだけ開く
    if malakt_core::artifact::id_of(url).is_some() {
        if matches!(button, MouseButton::Left | MouseButton::Middle) {
            open_for(url, task, window, cx);
        }
        return;
    }
    // 添付へのリンクは、その添付を開く（画像は大きく見せ、ほかは OS のアプリで開く）
    if let Some(id) = malakt_core::attachmentlink::id_of(url) {
        if matches!(button, MouseButton::Left | MouseButton::Middle) {
            let id = id.to_owned();
            crate::in_main(None, window, cx, |main, window, cx| {
                main.view_attachment(&id, window, cx)
            });
        }
        return;
    }
    // コメントへのリンクは、そのタスクの詳細でコメントを出す（別ウィンドウでは、メインのウィンドウで）
    if let Some(id) = malakt_core::commentlink::id_of(url) {
        if matches!(button, MouseButton::Left | MouseButton::Middle) {
            let id = id.to_owned();
            crate::in_main(None, window, cx, |main, window, cx| {
                main.open_comment(&id, window, cx)
            });
        }
        return;
    }
    if !is_web(url) {
        if matches!(button, MouseButton::Left | MouseButton::Middle) {
            cx.open_url(url);
        }
        return;
    }
    match button {
        MouseButton::Right => show_link_menu(
            url.to_string(),
            task.map(str::to_owned),
            position,
            window,
            cx,
        ),
        MouseButton::Left | MouseButton::Middle => open_for(url, task, window, cx),
        _ => {}
    }
}

fn show_link_menu(
    url: String,
    task: Option<String>,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let menu = PopupMenu::build(window, cx, move |menu, _, cx| {
        note_menu(cx);
        let menu = menu.scrollable(true);
        let (inside, outside, copy) = (url.clone(), url.clone(), url.clone());
        let task = task.clone();
        menu.item(
            PopupMenuItem::new("アプリ内ブラウザで開く")
                .icon(app_icon("app-window"))
                .on_click(move |_, window, cx| open_for(&inside, task.as_deref(), window, cx)),
        )
        .item(
            PopupMenuItem::new("ブラウザで開く")
                .icon(app_icon("external-link"))
                .on_click(move |_, _, cx| cx.open_url(&outside)),
        )
        .item(
            PopupMenuItem::new("リンクをコピー")
                .icon(app_icon("copy"))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                }),
        )
    });
    let dismiss = cx.subscribe(&menu, |_, _: &DismissEvent, cx| {
        cx.remove_global::<LinkMenu>();
        cx.refresh_windows();
    });
    menu.read(cx).focus_handle(cx).focus(window, cx);
    cx.set_global(LinkMenu {
        window: window.window_handle().window_id(),
        menu,
        at,
        _dismiss: dismiss,
    });
    window.refresh();
}

/// アプリ内ブラウザで開いて、シェルの場所を見える所に出す。
pub fn open(url: &str, window: &mut Window, cx: &mut App) {
    open_for(url, None, window, cx)
}

/// [`open`] の、タスク `task` から開く形。ページは開いたタスクを覚える。
pub fn open_for(url: &str, task: Option<&str>, window: &mut Window, cx: &mut App) {
    let opened = term::shared(cx).update(cx, |terms, cx| terms.open_page_for(url, task, cx));
    if opened.is_some() {
        crate::ai_tools::reveal_shell(window, cx);
    }
}

// ---- ブラウザの画面 ----

/// ブラウザのタブの中身。上に戻る・進む・場所の欄、下にページ。
pub struct BrowserPane {
    terms: Entity<Terms>,
    /// ブラウザの画面のキーの入力先。ページの中で押したキーも、ここで受ける。
    focus: FocusHandle,
    bar: Entity<InputState>,
    /// ページの中を探す欄。
    find: Entity<FindBar>,
    /// 印刷のダイアログ。
    print: Entity<PrintDialog>,
    /// ダウンロードの一覧。ツールバーの右のボタンの下に出す。
    downloads: Entity<crate::downloads_ui::DownloadsBubble>,
    /// 場所の欄に出しているページと場所。
    shown: Option<(u64, String)>,
    /// URL の欄の外から押し始めた。離したときに、書いてある URL をすべて選ぶ（Chrome と同じ）。
    select_bar_on_up: bool,
    /// ページの右に並べた、タスクの詳細。詳細だけを置いたペインと同じ部品（`MainView::set_task_pane`）。
    side: Option<Entity<crate::state::MainView>>,
    /// `side` に出しているタスク。
    side_task: Option<String>,
    /// 詳細の幅をドラッグしている。始めた場所（x）と、そのときの幅。
    side_resize: Option<(f32, f32)>,
    /// 最後に描いた、ブラウザの画面の幅。詳細を並べても、ページに幅を残すために使う。
    width: Rc<Cell<Pixels>>,
    _subscriptions: Vec<Subscription>,
}

impl BrowserPane {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let terms = term::shared(cx);
        let bar = cx.new(|cx| InputState::new(window, cx).placeholder("URL を入力、または検索"));
        let find = cx.new(|cx| {
            FindBar::new(
                |cx| term::shared(cx).read(cx).active_page().map(|p| p.id),
                window,
                cx,
            )
        });
        let print = cx.new(|cx| {
            PrintDialog::new(
                |cx| term::shared(cx).read(cx).active_page().map(|p| p.id),
                window,
                cx,
            )
        });
        let downloads = cx.new(|cx| {
            crate::downloads_ui::DownloadsBubble::new(
                |cx| term::shared(cx).read(cx).active_page().map(|p| p.id),
                cx,
            )
        });
        let focus = cx.focus_handle();
        let here = window.window_handle().window_id();
        terms.update(cx, |terms, _| terms.note_browser_focus(here, &focus));
        let subscriptions = vec![
            cx.observe(&terms, |_, _, cx| cx.notify()),
            cx.subscribe_in(&bar, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.go(window, cx);
                }
            }),
        ];
        Self {
            terms,
            focus,
            bar,
            find,
            print,
            downloads,
            shown: None,
            select_bar_on_up: false,
            side: None,
            side_task: None,
            side_resize: None,
            width: Rc::new(Cell::new(Pixels::ZERO)),
            _subscriptions: subscriptions,
        }
    }

    // ---- ページの右のタスクの詳細 ----

    /// ページの右に並べる詳細を、タスク `task` に合わせる。`None` なら片付ける。
    fn sync_side(&mut self, task: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = task else {
            self.side = None;
            self.side_task = None;
            self.side_resize = None;
            return;
        };
        // 詳細の中で閉じた・消したなど、詳細だけの形でなくなっていたら、置き直す。
        // 詳細の中から親やサブタスクを開いたときは、そのまま見せる（タブを替えると、タブのタスクに戻る）
        let showing = self.side.as_ref().is_some_and(|side| {
            let view = side.read(cx);
            view.task_pane && view.panel.is_some()
        });
        if showing && self.side_task.as_deref() == Some(id.as_str()) {
            return;
        }
        // 詳細は、タスクのある場所（ワークスペース）にそろえる。ラベルや担当の候補がそこで決まる
        let nav = match self.terms.read(cx).db.read(cx).store.task(&id) {
            Ok(task) => match task.workspace_id {
                Some(workspace) => crate::state::Nav::Workspace(workspace),
                None => crate::state::Nav::Unfiled,
            },
            // 消されたタスクは、詳細の場所に「タスクが見つかりません」と出る
            Err(_) => crate::state::Nav::All,
        };
        let side = match &self.side {
            Some(side) => side.clone(),
            None => {
                let side = cx.new(|cx| {
                    let mut view = crate::state::MainView::new(window, cx);
                    view.embedded = true;
                    view.beside_browser = true;
                    view
                });
                self.side = Some(side.clone());
                side
            }
        };
        side.update(cx, |view, cx| {
            view.set_task_pane(&id, nav, window, cx);
            // 消されたタスクでも、一覧ではなく詳細の場所として出す
            view.task_pane = true;
        });
        self.side_task = Some(id);
    }

    /// 並べた詳細の幅。ページに [`TASK_SIDE_PAGE_MIN`] を残す。
    fn side_width(&self, cx: &App) -> f32 {
        let wanted = self.terms.read(cx).task_side_width;
        let whole = f32::from(self.width.get()) / crate::UI_SCALE;
        if whole <= 0. {
            return wanted;
        }
        wanted.min(Self::side_most(whole))
    }

    /// 幅 `whole` のブラウザの画面で、詳細に使える幅。ページに [`TASK_SIDE_PAGE_MIN`] を残す。
    /// 両方の最小の幅が入らない狭い場所では、半分ずつにする。
    fn side_most(whole: f32) -> f32 {
        if whole < TASK_SIDE_MIN + TASK_SIDE_PAGE_MIN {
            (whole / 2.).round()
        } else {
            whole - TASK_SIDE_PAGE_MIN
        }
    }

    fn drag_side(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some((start_x, start_width)) = self.side_resize else {
            return;
        };
        let whole = f32::from(self.width.get()) / crate::UI_SCALE;
        // 狭い場所では半分ずつのままで、幅は変わらない（覚えている幅も変えない）
        if whole < TASK_SIDE_MIN + TASK_SIDE_PAGE_MIN {
            return;
        }
        let width = (start_width - (x - start_x) / crate::UI_SCALE).min(Self::side_most(whole));
        self.terms
            .update(cx, |terms, cx| terms.set_task_side_width(width, false, cx));
    }

    /// ドラッグを終えて、幅を保存する。
    fn finish_side_resize(&mut self, cx: &mut Context<Self>) {
        if self.side_resize.take().is_none() {
            return;
        }
        self.terms.update(cx, |terms, cx| {
            terms.set_task_side_width(terms.task_side_width, true, cx)
        });
        cx.notify();
    }

    /// ページの右に並べた詳細。左の境界をドラッグして幅を変える。ダブルクリックで最初の幅に戻す。
    fn render_side(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let side = self.side.clone()?;
        let theme = cx.theme().clone();
        let width = crate::render::px(self.side_width(cx));
        // 詳細は、置かれた幅に合わせて中身を並べる
        side.update(cx, |view, _| {
            let size = gpui_kit::size(width, self.width.get());
            let bounds = Bounds::new(Point::default(), size);
            if view.pane_bounds.map(|b| b.size.width) != Some(width) {
                view.pane_bounds = Some(bounds);
            }
        });
        Some(
            div()
                .id("browser-task-side")
                .relative()
                .flex_none()
                .w(width)
                .min_h_0()
                .border_l_1()
                .border_color(theme.border)
                .child(side)
                .child(
                    div()
                        .id("browser-task-resize")
                        .absolute()
                        .top_0()
                        .bottom_0()
                        // ページ（OS の部品）は上に重なるので、つかむ所は詳細の側にだけ置く
                        .left_0()
                        .w(crate::render::px(6.))
                        .cursor_col_resize()
                        .when(self.side_resize.is_some(), |d| d.bg(theme.ring))
                        .hover(|d| d.bg(theme.ring))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                if event.click_count >= 2 {
                                    this.side_resize = None;
                                    this.terms.update(cx, |terms, cx| {
                                        terms.set_task_side_width(TASK_SIDE_WIDTH, true, cx)
                                    });
                                } else {
                                    let width = this.side_width(cx);
                                    this.side_resize = Some((event.position.x.into(), width));
                                }
                                cx.notify();
                            }),
                        )
                        .test_support(),
                )
                .test_support()
                .into_any_element(),
        )
    }

    /// 幅をドラッグしている間だけ、全面に敷く。ページの上でもマウスを追えるように、ページは隠す。
    fn side_drag_layer(&self, page: u64, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.side_resize?;
        Some(
            div()
                .id("browser-task-drag")
                .absolute()
                .inset_0()
                .occlude()
                .cursor_col_resize()
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.drag_side(f32::from(event.position.x), cx);
                    } else {
                        this.finish_side_resize(cx);
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.finish_side_resize(cx)),
                )
                .child(cover(page))
                .into_any_element(),
        )
    }

    /// 見ているページ。
    fn page_id(&self, cx: &App) -> Option<u64> {
        self.terms.read(cx).active_page().map(|p| p.id)
    }

    /// URL の欄に移って、書いてある場所をすべて選ぶ（Ctrl+L）。
    fn focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.page_id(cx) {
            self.terms
                .update(cx, |terms, cx| terms.release_page(id, cx));
        }
        self.bar.update(cx, |bar, cx| {
            bar.focus(window, cx);
            bar.select_all(window, cx);
        });
        cx.notify();
    }

    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find.update(cx, |find, cx| find.show(window, cx));
    }

    fn close_find(&mut self, cx: &mut Context<Self>) {
        if !self.find.update(cx, |find, cx| find.hide(cx)) {
            cx.propagate();
        }
    }

    fn find_step(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.find
            .update(cx, |find, cx| find.step(backwards, window, cx));
    }

    /// ブラウザのキー（[`crate::shell_keys`]）を受ける。
    fn with_keys(&self, d: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        use crate::shell_keys::*;
        let page_step =
            |this: &mut Self, step: Step, window: &mut Window, cx: &mut Context<Self>| {
                if let Some(id) = this.page_id(cx) {
                    this.step(id, step, window, cx);
                }
            };
        let zoom = |this: &mut Self, zoom: Zoom, cx: &mut Context<Self>| {
            if let Some(id) = this.page_id(cx) {
                this.terms
                    .update(cx, |terms, cx| terms.zoom_page(id, zoom, cx));
            }
        };
        d.on_action(cx.listener(move |this, _: &BrowserReload, window, cx| {
            page_step(this, Step::Reload, window, cx)
        }))
        .on_action(cx.listener(move |this, _: &BrowserBack, window, cx| {
            page_step(this, Step::Back, window, cx)
        }))
        .on_action(cx.listener(move |this, _: &BrowserForward, window, cx| {
            page_step(this, Step::Forward, window, cx)
        }))
        .on_action(cx.listener(|this, _: &FocusAddress, window, cx| this.focus_address(window, cx)))
        .on_action(cx.listener(|this, _: &NewBrowserTab, _, cx| {
            this.terms.update(cx, |terms, cx| {
                terms.open_page(BLANK, cx);
            })
        }))
        .on_action(cx.listener(|this, _: &ReopenTab, _, cx| {
            this.terms.update(cx, |terms, cx| {
                terms.reopen_page(cx);
            })
        }))
        .on_action(cx.listener(|this, _: &FindInPage, window, cx| this.open_find(window, cx)))
        .on_action(cx.listener(|this, _: &FindNext, window, cx| this.find_step(false, window, cx)))
        .on_action(
            cx.listener(|this, _: &FindPrevious, window, cx| this.find_step(true, window, cx)),
        )
        .on_action(cx.listener(|this, _: &CloseFind, _, cx| this.close_find(cx)))
        .on_action(cx.listener(|this, _: &PrintPage, window, cx| {
            this.print.update(cx, |print, cx| print.show(window, cx))
        }))
        .on_action(
            cx.listener(|this, _: &crate::shell_keys::ShowDownloads, window, cx| {
                this.downloads
                    .update(cx, |downloads, cx| downloads.toggle(window, cx))
            }),
        )
        .on_action(cx.listener(move |this, _: &BrowserZoomIn, _, cx| zoom(this, Zoom::In, cx)))
        .on_action(cx.listener(move |this, _: &BrowserZoomOut, _, cx| zoom(this, Zoom::Out, cx)))
        .on_action(
            cx.listener(move |this, _: &BrowserZoomReset, _, cx| zoom(this, Zoom::Reset, cx)),
        )
    }

    /// URL の欄に書いている途中か。欄にキーの入力先があり、出した URL から書き換えているときだけ。
    /// 押して選んだだけのときや、ページに移ったあとは、ページの場所が変われば欄も変える。
    fn editing(&self, id: u64, window: &Window, cx: &App) -> bool {
        let bar = self.bar.read(cx);
        bar.focus_handle(cx).is_focused(window)
            && self
                .shown
                .as_ref()
                .is_some_and(|(shown, url)| *shown == id && bar.value() != bar_text(url))
    }

    /// URL の欄から離れる。書きかけの URL は捨てて、次に描くときにページの場所を出し直す。
    fn leave_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bar.read(cx).focus_handle(cx).is_focused(window) {
            window.focus(&self.focus, cx);
            self.shown = None;
        }
    }

    /// 場所の欄に書いた所を開く。
    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.terms.read(cx).active_page().map(|p| p.id) else {
            return;
        };
        let text = self.bar.read(cx).value().to_string();
        self.terms
            .update(cx, |terms, cx| terms.navigate(id, &text, cx));
        // 開いた場所を、欄に出し直す。続けてページの中でキーを使えるように、ページに移る
        self.shown = None;
        window.focus(&self.focus, cx);
        self.terms.update(cx, |terms, cx| terms.focus_page(id, cx));
        cx.notify();
    }

    /// 戻る・進む・読み込み直す・止める。URL の欄に書きかけの URL は捨てて、ページの場所に戻す。
    fn step(&mut self, id: u64, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_bar(window, cx);
        self.terms
            .update(cx, |terms, cx| terms.page_step(id, step, cx));
    }
}

/// URL の欄に出す文字。何もないタブは空にする。
fn bar_text(url: &str) -> String {
    if url == BLANK {
        String::new()
    } else {
        url.to_owned()
    }
}

/// 探すページを返す。
pub(crate) type PageOf = Box<dyn Fn(&App) -> Option<u64>>;

/// ページの中を探す欄（Ctrl+F）。ブラウザのタブと小さなウィンドウで使う。
pub(crate) struct FindBar {
    terms: Entity<Terms>,
    /// 探すページ。タブの画面では、見ているページが変わる。
    page: PageOf,
    input: Entity<InputState>,
    /// 欄を出している。
    open: bool,
    _subscriptions: Vec<Subscription>,
}

impl FindBar {
    pub(crate) fn new(
        page: impl Fn(&App) -> Option<u64> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let terms = term::shared(cx);
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("ページ内を検索"));
        let subscriptions = vec![
            // 見つからなかったことを出し直す
            cx.observe(&terms, |_, _, cx| cx.notify()),
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
                // 書き換えたら、ページの頭から探し直す
                InputEvent::Change => this.search(false, false, cx),
                InputEvent::PressEnter { shift, .. } => this.search(*shift, true, cx),
                _ => {}
            }),
        ];
        Self {
            terms,
            page: Box::new(page),
            input,
            open: false,
            _subscriptions: subscriptions,
        }
    }

    /// 欄を出して、そこに移る（Ctrl+F）。前に探した言葉は選んだまま残す。
    pub(crate) fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = (self.page)(cx) else {
            return;
        };
        self.terms
            .update(cx, |terms, cx| terms.release_page(id, cx));
        self.open = true;
        self.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    /// 欄を閉じて、ページに戻る（Esc）。出していなければ false。
    pub(crate) fn hide(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.open {
            return false;
        }
        self.open = false;
        if let Some(id) = (self.page)(cx) {
            self.terms.update(cx, |terms, cx| terms.focus_page(id, cx));
        }
        cx.notify();
        true
    }

    /// 次（前）を探す。欄を出していなければ、出す（F3 / Ctrl+G）。
    pub(crate) fn step(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open || self.input.read(cx).value().is_empty() {
            self.show(window, cx);
            return;
        }
        self.search(backwards, true, cx);
    }

    /// 欄の言葉を、ページの中で探す。
    fn search(&mut self, backwards: bool, again: bool, cx: &mut Context<Self>) {
        let Some(id) = (self.page)(cx) else {
            return;
        };
        let query = self.input.read(cx).value().to_string();
        self.terms.update(cx, |terms, cx| {
            terms.find_in_page(id, &query, backwards, again, cx)
        });
    }
}

impl Render for FindBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let theme = cx.theme().clone();
        let find_missing = (self.page)(cx)
            .and_then(|id| self.terms.read(cx).page(id).map(|p| p.find_missing))
            .unwrap_or(false);
        let query_empty = self.input.read(cx).value().is_empty();
        let tool = |id: &'static str, icon: &str, tip: &'static str| {
            button(id)
                .icon(app_icon(icon))
                .tooltip(tip)
                // ページは下に重なるので、名前はボタンの上に出す
                .tooltip_placement(Placement::Top)
                .ghost()
                .small()
        };
        div()
            .id("browser-find")
            .key_context(crate::shell_keys::FIND)
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .h_9()
            .px_2()
            .gap_0p5()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("browser-find-input")
                    .flex_1()
                    .min_w_0()
                    .mx_1()
                    .child(
                        Input::new(&self.input)
                            .small()
                            .prefix(app_icon("search").size_3p5())
                            .aria_label("ページ内を検索"),
                    )
                    .test_support(),
            )
            .when(find_missing && !query_empty, |d| {
                d.child(
                    div()
                        .id("browser-find-missing")
                        .flex_none()
                        .px_1()
                        .text_xs()
                        .text_color(theme.danger)
                        .child("見つかりません")
                        .test_support(),
                )
            })
            .child(feel::gloss(
                tool(
                    "browser-find-previous",
                    "chevron-up",
                    if cfg!(target_os = "macos") {
                        "前を検索（⇧Enter）"
                    } else {
                        "前を検索（Shift+Enter）"
                    },
                )
                .on_click(cx.listener(|this, _, window, cx| this.step(true, window, cx))),
            ))
            .child(feel::gloss(
                tool("browser-find-next", "chevron-down", "次を検索（Enter）")
                    .on_click(cx.listener(|this, _, window, cx| this.step(false, window, cx))),
            ))
            .child(feel::gloss(
                tool("browser-find-close", "x", "閉じる（Esc）").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.hide(cx);
                    },
                )),
            ))
            .test_support()
            .into_any_element()
    }
}

/// 印刷の設定のメニューの項目: 名前、選んでいるか、選んだときに設定をどう変えるか。
type SetupChoice = (
    String,
    bool,
    Box<dyn Fn(&mut crate::print_setup::PrintSetup)>,
);

/// 印刷のダイアログ（Ctrl+P）。Chrome と同じく、送信先に「PDF に保存」と「プリンター」がある。
/// PDF はダウンロードのフォルダに保存し、ダウンロードの一覧に出す。プリンターは OS の印刷のダイアログを出す。
/// ブラウザのタブと小さなウィンドウで使う。出している間は、ページを隠してページの画像を後ろに出す。
pub(crate) struct PrintDialog {
    terms: Entity<Terms>,
    /// 印刷するページ。タブの画面では、見ているページが変わる。
    page: PageOf,
    /// PDF のファイル名（`.pdf` の前まで）。
    name: Entity<InputState>,
    /// 出しているページ。
    open: Option<u64>,
    /// 選んでいる設定。PDF に保存したときに覚える。
    setup: crate::print_setup::PrintSetup,
    /// ページの範囲（カスタム）、倍率（%）、余白（mm、上右下左）の欄。
    ranges: Entity<InputState>,
    scale: Entity<InputState>,
    margins: [Entity<InputState>; 4],
    /// 設定の中のおかしい所。あれば保存できない。
    problem: Option<String>,
    /// 設定を覚えられなかった。
    error: Option<String>,
    /// 印刷するときの題名を聞いた回。開き直したあとに届いた前の答えは捨てる。
    title_turn: Turn,
    /// プレビューを作った設定。同じなら作り直さない。
    previewed: Option<crate::print_setup::PrintSetup>,
    /// 書いている間は待ってから、プレビューを作り直す。
    preview_wait: Option<Task<()>>,
    preview_scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl PrintDialog {
    pub(crate) fn new(
        page: impl Fn(&App) -> Option<u64> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let terms = term::shared(cx);
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("ファイル名"));
        let ranges = cx.new(|cx| InputState::new(window, cx).placeholder("例: 1-5, 8, 11-13"));
        let scale = cx.new(|cx| InputState::new(window, cx));
        let margins = [(); 4].map(|_| cx.new(|cx| InputState::new(window, cx)));
        let mut subscriptions = vec![
            cx.observe(&terms, |this, terms, cx| {
                // 出しているページを閉じたら、ダイアログも閉じる
                if this
                    .open
                    .is_some_and(|id| terms.read(cx).page(id).is_none())
                {
                    this.open = None;
                }
                cx.notify();
            }),
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit(window, cx);
                }
            }),
        ];
        // 設定の欄は、書くたびに読み直す。Enter で保存する
        for input in [&ranges, &scale].into_iter().chain(margins.iter()) {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.read_inputs(cx),
                    InputEvent::PressEnter { .. } => this.submit(window, cx),
                    _ => {}
                },
            ));
        }
        Self {
            terms,
            page: Box::new(page),
            name,
            open: None,
            setup: Default::default(),
            ranges,
            scale,
            margins,
            problem: None,
            error: None,
            title_turn: Turn::default(),
            previewed: None,
            preview_wait: None,
            preview_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// 設定を欄に書き出す。
    fn write_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let setup = self.setup.clone();
        self.ranges.update(cx, |input, cx| {
            input.set_value(setup.ranges.clone(), window, cx)
        });
        self.scale.update(cx, |input, cx| {
            input.set_value(setup.scale.unwrap_or(100).to_string(), window, cx)
        });
        for (input, side) in self.margins.iter().zip(crate::print_setup::Side::ALL) {
            let mm = setup.custom_margins.get(side);
            input.update(cx, |input, cx| input.set_value(mm_text(mm), window, cx));
        }
        self.read_inputs(cx);
    }

    /// 欄に書いたものを設定に読み込み、おかしい所を探す。
    fn read_inputs(&mut self, cx: &mut Context<Self>) {
        use crate::print_setup::{Margins, Side};
        self.setup.ranges = self.ranges.read(cx).value().trim().to_string();
        let mut problem = None;
        if self.setup.scale.is_some() {
            let text = to_ascii_digits(self.scale.read(cx).value().trim());
            match text.trim_end_matches('%').trim().parse::<u16>() {
                Ok(n) => self.setup.scale = Some(n),
                Err(_) => problem = Some(format!("倍率「{text}」を読めません")),
            }
        }
        if self.setup.margins == Margins::Custom {
            for (input, side) in self.margins.iter().zip(Side::ALL) {
                let text = to_ascii_digits(input.read(cx).value().trim());
                match text.parse::<f32>() {
                    Ok(mm) => self.setup.custom_margins.set(side, mm),
                    Err(_) => {
                        problem.get_or_insert_with(|| {
                            format!("{}の余白「{text}」を読めません", side.label())
                        });
                    }
                }
            }
        }
        self.problem = problem.or_else(|| self.setup.check().err());
        self.refresh_preview(cx);
        cx.notify();
    }

    /// 設定が変わったら、少し待ってからプレビューを作り直す。おかしい所があれば前のままにする。
    fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.open else {
            return;
        };
        if !self.terms.read(cx).print_pdf || self.problem.is_some() {
            self.preview_wait = None;
            return;
        }
        // 詳細設定を開いたか閉じたかでは、できる PDF は変わらない
        let mut setup = self.setup.clone();
        setup.more = false;
        if self.previewed.as_ref() == Some(&setup) {
            // 変えてすぐ元に戻したときは、待っている作り直しをやめる
            self.preview_wait = None;
            return;
        }
        self.preview_wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREVIEW_WAIT).await;
            // ダイアログを閉じたあとなら、作る先がない
            let _ = this.update(cx, |this, cx| {
                if this.open != Some(id) {
                    return;
                }
                this.previewed = Some(setup.clone());
                this.terms
                    .update(cx, |terms, cx| terms.preview_pdf(id, &setup, cx));
            });
        }));
    }

    /// 設定を 1 つ変える（メニューやチェックから）。カスタムを選んだら、その欄に書けるようにする。
    fn change(
        &mut self,
        apply: impl FnOnce(&mut crate::print_setup::PrintSetup),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::print_setup::{Margins, Pages};
        let before = self.setup.clone();
        apply(&mut self.setup);
        let after = &self.setup;
        let input = if after.pages == Pages::Custom && before.pages != Pages::Custom {
            Some(self.ranges.clone())
        } else if after.margins == Margins::Custom && before.margins != Margins::Custom {
            Some(self.margins[0].clone())
        } else if after.scale.is_some() && before.scale.is_none() {
            Some(self.scale.clone())
        } else {
            None
        };
        if let Some(input) = input {
            input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        self.read_inputs(cx);
    }

    /// ダイアログを出す（Ctrl+P）。ファイル名はページの題名にする。
    pub(crate) fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = (self.page)(cx) else {
            return;
        };
        let Some(page) = self.terms.read(cx).page(id) else {
            return;
        };
        if page.engine.is_none() || page.error.is_some() {
            return;
        }
        let file = crate::downloads::pdf_name(&page.label());
        let stem = file
            .get(..file.len() - ".pdf".len())
            .unwrap_or(&file)
            .to_owned();
        self.terms
            .update(cx, |terms, cx| terms.release_page(id, cx));
        self.open = Some(id);
        self.error = None;
        // ページが変わっているかもしれないので、プレビューは作り直す
        self.previewed = None;
        self.name
            .update(cx, |name, cx| name.set_value(stem.clone(), window, cx));
        self.read_print_title(id, stem, window, cx);
        // 前に PDF に保存したときの設定で始める
        self.setup = self.terms.read(cx).print_setup.clone();
        self.write_inputs(window, cx);
        self.focus_now(window, cx);
        cx.notify();
    }

    /// 送信先に合わせて、キーの入力先を移す。PDF ならファイル名の欄。
    fn focus_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.terms.read(cx).print_pdf {
            self.name.update(cx, |name, cx| {
                name.focus(window, cx);
                name.select_all(window, cx);
            });
        } else {
            window.focus(&self.focus, cx);
        }
    }

    /// ファイル名を、印刷するときのページの題名にする。ページが題名を変えるのは印刷のときだけなので、
    /// タブの題名（`first`）で出したあとにページに聞く。聞いている間に名前を書き換えていたら、そのままにする。
    fn read_print_title(
        &mut self,
        id: u64,
        first: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(engine) = self.terms.read(cx).page(id).and_then(|p| p.engine.clone()) else {
            return;
        };
        let (tx, rx) = async_channel::bounded(1);
        if let Err(e) = engine.print_title(Box::new(move |title: String| {
            // ダイアログをもう閉じていれば、渡す先がない
            let _ = tx.try_send(title);
        })) {
            self.error = Some(format!("ページの題名を読めませんでした: {e}"));
            return;
        }
        let turn = self.title_turn.next();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(title) = rx.recv().await else {
                return;
            };
            let Some(title) = print_title(&title) else {
                return;
            };
            // ダイアログを閉じたあとなら、書く先がない
            let _ = this.update_in(cx, |this, window, cx| {
                if this.open != Some(id) || this.title_turn.stale(turn) {
                    return;
                }
                let file = crate::downloads::pdf_name(&title);
                let stem = file.get(..file.len() - ".pdf".len()).unwrap_or(&file);
                if stem == first || this.name.read(cx).value() != first.as_str() {
                    return;
                }
                let stem = stem.to_owned();
                this.name.update(cx, |name, cx| {
                    name.set_value(stem, window, cx);
                    name.select_all(window, cx);
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// 閉じてページに戻る（Esc）。出していなければ false。
    pub(crate) fn hide(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.open.take() else {
            return false;
        };
        self.preview_wait = None;
        self.previewed = None;
        self.terms.update(cx, |terms, cx| {
            terms.end_preview(id);
            terms.focus_page(id, cx);
        });
        cx.notify();
        true
    }

    fn choose(&mut self, pdf: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.terms.update(cx, |terms, cx| {
            terms.print_pdf = pdf;
            cx.notify();
        });
        self.refresh_preview(cx);
        self.focus_now(window, cx);
    }

    /// 保存する・印刷する。
    pub(crate) fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open else {
            return;
        };
        let pdf = self.terms.read(cx).print_pdf;
        if pdf {
            self.read_inputs(cx);
            if self.problem.is_some() {
                return;
            }
            // 覚えられなければ、保存しないでダイアログに失敗を出す
            let setup = self.setup.clone();
            if let Err(e) = self
                .terms
                .update(cx, |terms, cx| terms.set_print_setup(setup, cx))
            {
                self.error = Some(e);
                cx.notify();
                return;
            }
        }
        let name = self.name.read(cx).value().trim().to_string();
        let setup = self.setup.clone();
        if pdf && crate::downloads::shared(cx).read(cx).rules.ask {
            // 設定の「保存先を毎回確認する」: 保存する場所を聞いてから作る
            let dir = match crate::downloads::download_dir(cx) {
                Ok(dir) if dir.is_dir() => dir,
                Ok(_) => crate::downloads::root_dir(cx),
                Err(e) => {
                    self.error = Some(e);
                    cx.notify();
                    return;
                }
            };
            let chosen = cx.prompt_for_new_path(&dir, Some(&crate::downloads::pdf_name(&name)));
            self.hide(cx);
            let terms = self.terms.clone();
            cx.spawn(async move |_, cx| match chosen.await {
                Ok(Ok(Some(path))) => {
                    terms.update(cx, |terms, cx| terms.save_page_pdf_at(id, path, &setup, cx))
                }
                // キャンセルした
                Ok(Ok(None)) => {}
                Ok(Err(e)) => terms.update(cx, |terms, cx| {
                    terms.fail(format!("PDF の保存先を選べませんでした: {e}"), cx)
                }),
                Err(_) => terms.update(cx, |terms, cx| {
                    terms.fail("PDF の保存先を選ぶ画面が閉じられました".to_owned(), cx)
                }),
            })
            .detach();
            return;
        }
        self.hide(cx);
        self.terms.update(cx, |terms, cx| {
            if pdf {
                terms.save_page_pdf(id, &name, &setup, cx);
            } else {
                terms.print_page(id, cx);
            }
        });
    }

    /// 印刷のプレビュー（左）。ページを上から並べ、作り直している間は前のページを薄く出す。
    fn preview_view(&self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let preview = self.terms.read(cx).preview(id);
        let making = preview.is_none_or(|p| p.making);
        let error = preview.and_then(|p| p.error.clone());
        let pages = preview.map(|p| p.pages.clone()).unwrap_or_default();
        let empty = pages.is_empty();
        div()
            .id("browser-print-preview")
            .relative()
            .size_full()
            .bg(theme.muted)
            .child(
                div()
                    .id("browser-print-preview-pages")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.preview_scroll)
                    .child(
                        col()
                            .items_center()
                            .gap_4()
                            .p_6()
                            .when(making, |d| d.opacity(0.5))
                            .children(pages.into_iter().enumerate().map(|(ix, page)| {
                                let size = page.size(0);
                                // 紙の縦横の比のまま、ペインの幅に合わせる
                                let ratio = size.width.0 as f32 / size.height.0.max(1) as f32;
                                div()
                                    .id(SharedString::from(format!("browser-print-page-{ix}")))
                                    .relative()
                                    .w_full()
                                    .max_w(gpui_kit::px(if ratio > 1. { 620. } else { 440. }))
                                    .aspect_ratio(ratio)
                                    .flex_none()
                                    .bg(gpui_kit::white())
                                    .shadow_md()
                                    .child(
                                        img(page)
                                            .absolute()
                                            .inset_0()
                                            .size_full()
                                            .object_fit(ObjectFit::Fill),
                                    )
                                    .test_support()
                            })),
                    ),
            )
            .child(crate::scroll::bar("print-preview", &self.preview_scroll))
            .when(making && empty && error.is_none(), |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Spinner::new()),
                )
            })
            .when(making && !empty, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_3()
                        .right_4()
                        .child(Spinner::new().small()),
                )
            })
            .children(error.filter(|_| !making).map(|e| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(
                        div()
                            .id("browser-print-preview-error")
                            .text_sm()
                            .text_color(theme.danger)
                            .child(e)
                            .test_support(),
                    )
            }))
            .test_support()
            .into_any_element()
    }

    /// PDF の設定。Chrome の印刷と同じ並び（ページ・レイアウト、詳細設定の中に用紙サイズ・
    /// 1 枚あたりのページ数・余白・倍率・オプション）。
    fn settings(&self, cx: &mut Context<Self>) -> Div {
        use crate::print_setup::{Margins, Pages, Paper, Side, HEADER_FOOTER, N_UP, PER_SHEET};
        let theme = cx.theme().clone();
        let setup = &self.setup;
        let this = cx.entity().downgrade();
        let pick =
            move |id: &'static str, shown: String, options: Vec<SetupChoice>, muted: Hsla| {
                let this = this.clone();
                let options = Rc::new(options);
                button(id)
                    .outline()
                    .small()
                    .w_full()
                    .child(
                        row()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .child(div().flex_1().min_w_0().truncate().child(shown))
                            .child(app_icon("chevron-down").small().text_color(muted)),
                    )
                    .pop_menu(move |mut menu, _, _| {
                        for ix in 0..options.len() {
                            let (this, options) = (this.clone(), options.clone());
                            let (label, checked) = (options[ix].0.clone(), options[ix].1);
                            menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                                move |_, window, cx| {
                                    // ダイアログを閉じたあとなら、変える先がない
                                    let _ = this.update(cx, |d, cx| {
                                        d.change(|s| (options[ix].2)(s), window, cx)
                                    });
                                },
                            ));
                        }
                        menu
                    })
            };
        let line = |label: &'static str, control: AnyElement| {
            row()
                .gap_3()
                .child(
                    div()
                        .flex_none()
                        .w(gpui_kit::px(150.))
                        .whitespace_nowrap()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(control))
        };
        let muted = theme.muted_foreground;
        let pages = pick(
            "browser-print-pages",
            setup.pages.label().to_owned(),
            Pages::ALL
                .into_iter()
                .map(|p| {
                    let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                        Box::new(move |s| s.pages = p);
                    (p.label().to_owned(), setup.pages == p, f)
                })
                .collect(),
            muted,
        );
        let layout = pick(
            "browser-print-layout",
            if setup.landscape { "横" } else { "縦" }.to_owned(),
            [(false, "縦"), (true, "横")]
                .into_iter()
                .map(|(landscape, label)| {
                    let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                        Box::new(move |s| s.landscape = landscape);
                    (label.to_owned(), setup.landscape == landscape, f)
                })
                .collect(),
            muted,
        );
        let mut body = col()
            .gap_2()
            .child(line("ページ", pages.into_any_element()))
            .when(setup.pages == Pages::Custom, |d| {
                d.child(line(
                    "",
                    div()
                        .id("browser-print-ranges")
                        .child(Input::new(&self.ranges).small().aria_label("ページの範囲"))
                        .test_support()
                        .into_any_element(),
                ))
            })
            .child(line("レイアウト", layout.into_any_element()))
            .child(
                row()
                    .id("browser-print-more")
                    .gap_1()
                    .py_1()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .hover(|s| s.text_color(theme.foreground))
                    .child(if setup.more {
                        "詳細設定を閉じる"
                    } else {
                        "詳細設定"
                    })
                    .child(
                        app_icon(if setup.more {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        })
                        .small(),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.change(|s| s.more = !s.more, window, cx)
                    }))
                    .test_support(),
            );
        if setup.more {
            let paper = pick(
                "browser-print-paper",
                setup.paper.label().to_owned(),
                Paper::ALL
                    .into_iter()
                    .map(|p| {
                        let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                            Box::new(move |s| s.paper = p);
                        (p.label().to_owned(), setup.paper == p, f)
                    })
                    .collect(),
                muted,
            );
            let per_sheet = pick(
                "browser-print-per-sheet",
                setup.per_sheet().to_string(),
                PER_SHEET
                    .into_iter()
                    .map(|n| {
                        let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                            Box::new(move |s| s.per_sheet = n);
                        (n.to_string(), setup.per_sheet() == n, f)
                    })
                    .collect(),
                muted,
            );
            let margins = pick(
                "browser-print-margins",
                setup.margins.label().to_owned(),
                Margins::ALL
                    .into_iter()
                    .map(|m| {
                        let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                            Box::new(move |s| s.margins = m);
                        (m.label().to_owned(), setup.margins == m, f)
                    })
                    .collect(),
                muted,
            );
            let scale = pick(
                "browser-print-scale",
                if setup.scale.is_some() {
                    "カスタム"
                } else {
                    "標準"
                }
                .to_owned(),
                [(false, "標準"), (true, "カスタム")]
                    .into_iter()
                    .map(|(custom, label)| {
                        let f: Box<dyn Fn(&mut crate::print_setup::PrintSetup)> =
                            Box::new(move |s| {
                                s.scale = custom.then(|| s.scale.unwrap_or(100));
                            });
                        (label.to_owned(), setup.scale.is_some() == custom, f)
                    })
                    .collect(),
                muted,
            );
            let edges = row()
                .gap_1()
                .children(self.margins.iter().zip(Side::ALL).map(|(input, side)| {
                    col()
                        .id(SharedString::from(format!(
                            "browser-print-margin-{}",
                            side.key()
                        )))
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(side.label()),
                        )
                        .child(
                            Input::new(input)
                                .small()
                                .suffix(div().text_xs().text_color(muted).child("mm"))
                                .aria_label(side.label()),
                        )
                        .test_support()
                }));
            let backgrounds = Checkbox::new("browser-print-backgrounds")
                .label("背景のグラフィック")
                .checked(setup.backgrounds)
                .on_click(cx.listener(|this, on: &bool, window, cx| {
                    let on = *on;
                    this.change(|s| s.backgrounds = on, window, cx)
                }));
            let header = Checkbox::new("browser-print-header-footer")
                .label("ヘッダーとフッター")
                .checked(setup.header_footer)
                .on_click(cx.listener(|this, on: &bool, window, cx| {
                    let on = *on;
                    this.change(|s| s.header_footer = on, window, cx)
                }));
            body = body
                .child(line("用紙サイズ", paper.into_any_element()))
                .when(N_UP, |d| {
                    d.child(line("1 枚あたりのページ数", per_sheet.into_any_element()))
                })
                .child(line("余白", margins.into_any_element()))
                .when(setup.margins == Margins::Custom, |d| {
                    d.child(line("", edges.into_any_element()))
                })
                .child(line("倍率", scale.into_any_element()))
                .when(setup.scale.is_some(), |d| {
                    d.child(line(
                        "",
                        div()
                            .id("browser-print-scale-value")
                            .child(
                                Input::new(&self.scale)
                                    .small()
                                    .suffix(div().text_xs().text_color(muted).child("%"))
                                    .aria_label("倍率"),
                            )
                            .test_support()
                            .into_any_element(),
                    ))
                })
                .child(line(
                    "オプション",
                    col()
                        .gap_1p5()
                        .when(HEADER_FOOTER, |d| d.child(header))
                        .child(backgrounds)
                        .into_any_element(),
                ));
        }
        body
    }
}

impl Render for PrintDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(id) = self.open else {
            return div().into_any_element();
        };
        if (self.page)(cx) != Some(id) {
            // ほかのタブに切り替えた。ダイアログはそのページのものなので閉じる
            self.open = None;
            return div().into_any_element();
        }
        let theme = cx.theme().clone();
        let pdf = self.terms.read(cx).print_pdf;
        let target = |id: &'static str, icon: &str, label: &'static str, on: bool| {
            let b = button(id).icon(app_icon(icon)).label(label).small();
            if on {
                b.primary()
            } else {
                b.ghost()
            }
        };
        let preview = pdf
            .then(|| self.open.map(|id| self.preview_view(id, cx)))
            .flatten();
        let sheets = self
            .open
            .and_then(|id| self.terms.read(cx).preview(id))
            .filter(|p| pdf && !p.making && p.error.is_none())
            .map(|p| p.pages.len());
        // ページの幅が狭ければ、プレビューを上、設定を下に並べる
        let narrow = self
            .open
            .and_then(|id| self.terms.read(cx).page(id)?.bounds)
            .is_some_and(|b| b.size.width < gpui_kit::px(PREVIEW_SIDE_BY_SIDE));
        let stacked = pdf && narrow;
        let panel = col()
            .when(!stacked, |d| {
                d.w(gpui_kit::px(if pdf { 400. } else { 440. }))
            })
            .when(stacked, |d| d.w_full().flex_1())
            .max_w_full()
            .when(!stacked, |d| d.flex_none())
            .min_h_0()
            .when(pdf && !stacked, |d| d.h_full())
            .p_4()
            .gap_3()
            .child(
                row()
                    .gap_2()
                    .child(div().text_lg().child("印刷"))
                    .child(
                        div()
                            .id("browser-print-sheets")
                            .flex_1()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .children(sheets.map(|n| format!("{n} 枚")))
                            .test_support(),
                    )
                    .child(feel::gloss(
                        button("browser-print-close")
                            .icon(app_icon("x"))
                            .tooltip("閉じる（Esc）")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hide(cx);
                            })),
                    )),
            )
            .child(
                row()
                    .gap_1()
                    .child(feel::gloss(
                        target("browser-print-pdf", "file-down", "PDF に保存", pdf).on_click(
                            cx.listener(|this, _, window, cx| this.choose(true, window, cx)),
                        ),
                    ))
                    .child(feel::gloss(
                        target("browser-print-printer", "printer", "プリンター", !pdf).on_click(
                            cx.listener(|this, _, window, cx| this.choose(false, window, cx)),
                        ),
                    )),
            )
            .when(pdf, |d| {
                d.child(
                    div().id("browser-print-name").child(
                        Input::new(&self.name)
                            .suffix(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(".pdf"),
                            )
                            .aria_label("ファイル名"),
                    ),
                )
            })
            .when(pdf, |d| {
                d.child(
                    div()
                        .id("browser-print-settings")
                        .flex_1()
                        .flex_shrink(1.)
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .child(self.settings(cx)),
                )
            })
            .children(
                pdf.then(|| self.problem.clone().or_else(|| self.error.clone()))
                    .flatten()
                    .map(|text| {
                        div()
                            .id("browser-print-problem")
                            .text_sm()
                            .text_color(theme.danger)
                            .child(text)
                            .test_support()
                    }),
            )
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("browser-print-cancel")
                            .label("キャンセル")
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hide(cx);
                            })),
                    ))
                    .child(feel::gloss(
                        button("browser-print-submit")
                            .label(if pdf { "保存" } else { "印刷" })
                            .primary()
                            .disabled(pdf && self.problem.is_some())
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    )),
            );
        let card = div()
            .id("browser-print")
            .key_context(crate::shell_keys::PRINT)
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &crate::shell_keys::ClosePrint, _, cx| {
                    this.hide(cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::shell_keys::SubmitPrint, window, cx| {
                    this.submit(window, cx)
                }),
            )
            .occlude()
            .flex()
            .when(stacked, |d| d.flex_col())
            .max_w(relative(0.96))
            .max_h(relative(0.92))
            .when(pdf, |d| d.w(gpui_kit::px(1080.)).h(relative(0.92)))
            .overflow_hidden()
            .rounded(feel::lg())
            .border_1()
            .border_color(feel::rim(cx))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .elevate(Elevation::High, cx)
            .children(preview.map(|p| {
                div()
                    .when(stacked, |d| d.w_full().h(relative(0.42)).flex_none())
                    .when(!stacked, |d| d.flex_1().min_w_0().h_full())
                    .child(p)
            }))
            .child(panel)
            .test_support()
            // ふわっと出す
            .with_animation(
                "browser-print-in",
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                // 薄い所から出す（出た瞬間から押せる）
                |d, t| d.opacity(0.3 + 0.7 * t).mt(gpui_kit::px(12. * (1. - t))),
            );
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .occlude()
            // 外を押したら閉じる
            .child(
                div()
                    .id("browser-print-backdrop")
                    .absolute()
                    .inset_0()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hide(cx);
                    })),
            )
            .child(card)
            // 出している間は、ページを隠して画像を出す
            .child(cover(id))
            .into_any_element()
    }
}

/// 余白の mm を欄に書く形にする（`10`、`4.5`）。
fn mm_text(mm: f32) -> String {
    let text = format!("{mm:.1}");
    text.strip_suffix(".0").unwrap_or(&text).to_owned()
}

/// 全角の数字と小数点を半角にする（欄に全角で書いても読む）。
fn to_ascii_digits(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            '．' => '.',
            '％' => '%',
            c => c,
        })
        .collect()
}

/// 場所の欄の右に出す、ページの拡大率。押すと 100% に戻す。
pub(crate) struct ZoomBadge {
    zoom: f64,
    turn: u64,
    /// 出てきたばかり。
    entering: bool,
    /// 変えたばかり。
    recent: bool,
    /// 100% に戻して、消えていく途中。
    leaving: bool,
}

impl ZoomBadge {
    /// ページの拡大率の表示。出さないときは `None`。
    pub(crate) fn of(page: &Page) -> Option<Self> {
        page.zoom_badge().then_some(ZoomBadge {
            zoom: page.zoom,
            turn: page.zoom_turn,
            entering: page.zoom_turn == page.zoom_entered,
            recent: page.zoom_recent,
            leaving: page.zoom_leaving,
        })
    }

    pub(crate) fn render(
        self,
        still: bool,
        accent: Hsla,
        reset: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let icon = if self.zoom < 1.0 {
            "zoom-out"
        } else {
            "zoom-in"
        };
        let button = button("browser-zoom")
            .icon(app_icon(icon))
            .label(zoom_label(self.zoom))
            .tooltip("100% に戻す")
            .tooltip_placement(Placement::Top)
            .ghost()
            .small()
            .on_click(reset);
        let badge = div()
            .flex_none()
            .rounded(feel::md())
            .child(feel::gloss(button));
        if still {
            return badge
                .when(self.recent, |d| d.bg(accent.opacity(0.18)))
                .into_any_element();
        }
        let ZoomBadge {
            turn,
            entering,
            leaving,
            ..
        } = self;
        if leaving {
            return badge
                .with_animation(
                    ("browser-zoom-leave", turn as usize),
                    Animation::new(ZOOM_FADE).with_easing(ease_in_out),
                    |d, t| d.opacity(1. - t),
                )
                .into_any_element();
        }
        // 変えるたびに金色がさっと乗って、ゆっくり引く。初めて出るときは、ふわっと出す
        badge
            .with_animation(
                ("browser-zoom", turn as usize),
                Animation::new(ZOOM_SHOWN).with_easing(ease_out_quint()),
                move |d, t| {
                    let d = d.bg(accent.opacity(0.32 * (1. - t)));
                    if entering {
                        d.opacity((t * 8.).min(1.))
                    } else {
                        d
                    }
                },
            )
            .into_any_element()
    }
}

/// ページを置く場所。描くたびに、OS の部品をここに合わせる。
/// 撮った画像はページの下に置く。メニューやダイアログでページを隠している間だけ見える。
pub(crate) fn page_view(id: u64, shot: Option<Arc<RenderImage>>, background: Hsla) -> AnyElement {
    div()
        .id("browser-page")
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(background)
        .children(shot.map(|shot| {
            img(shot)
                .id("browser-shot")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Fill)
                .test_support()
        }))
        .child(
            canvas(
                move |bounds, window, cx| {
                    let terms = term::shared(cx);
                    terms.update(cx, |terms, cx| terms.place_page(id, bounds, window, cx));
                },
                |_, _, _, _| {},
            )
            .size_full(),
        )
        .test_support()
        .into_any_element()
}

/// ページの上に出すもの（印刷のダイアログ、ダウンロードの一覧）に添える部品。描いている間だけページを隠す。
/// 閉じ忘れても、描かなくなればページはまた見える。
pub(crate) fn cover(id: u64) -> AnyElement {
    canvas(
        move |_, window, cx| {
            term::shared(cx).update(cx, |terms, _| terms.cover_page(id, window));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
    .into_any_element()
}

/// ウィンドウを閉じる前に呼ぶ。そこに置いたページの部品を、ウィンドウより先に捨てる。
pub fn window_closing(window: &Window, cx: &mut App) {
    if cx.try_global::<term::SharedTerms>().is_none() {
        return;
    }
    let here = window.window_handle().window_id();
    term::shared(cx).update(cx, |terms, cx| terms.drop_engines_in(here, cx));
    crate::webview::settle();
}

/// ページを読み込んでいる間、上の端を流れる線。
pub(crate) fn loading_line(color: Hsla) -> AnyElement {
    div()
        .relative()
        .h(gpui_kit::px(2.))
        .w_full()
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .top_0()
                .h_full()
                .w(relative(0.3))
                .bg(color)
                .with_animation(
                    "browser-loading",
                    Animation::new(Duration::from_millis(1100))
                        .repeat()
                        .with_easing(ease_in_out),
                    |d, t| d.left(relative(-0.3 + 1.3 * t)),
                ),
        )
        .into_any_element()
}

impl Render for BrowserPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let here = window.window_handle().window_id();
        let me = crate::ipc::here(cx);
        let (page, focus_bar) = {
            let terms = self.terms.read(cx);
            let page = terms.active_page().map(|p| {
                // ほかのウィンドウで見せているページは、ここには置かない
                let elsewhere = p.elsewhere(here, me);
                (
                    p.id,
                    p.url.clone(),
                    p.title.clone(),
                    p.loading,
                    (p.can_back, p.can_forward),
                    p.error.clone(),
                    elsewhere,
                    p.shot.clone(),
                    ZoomBadge::of(p),
                    p.focused,
                    p.task.clone(),
                )
            });
            (page, terms.focus_bar)
        };
        let Some((
            id,
            url,
            title,
            loading,
            (can_back, can_forward),
            error,
            elsewhere,
            shot,
            zoom,
            page_focused,
            task,
        )) = page
        else {
            self.sync_side(None, window, cx);
            return div().into_any_element();
        };
        // ページを開いたタスクの詳細を、右に並べる
        let side_on = self.terms.read(cx).task_side;
        let has_task = task.is_some();
        self.sync_side(task.filter(|_| side_on), window, cx);
        // ページの中にキーの入力先があるときも、アプリではブラウザの画面にいることにする。
        // ページの中で押したキー（Ctrl+R など）は、ここで受ける。URL の欄や検索の欄にいたら、
        // そこから離れる（離れないと、欄に書いている途中とみなして URL を出し直さない）
        if page_focused && !elsewhere && !self.focus.is_focused(window) {
            self.leave_bar(window, cx);
            window.focus(&self.focus, cx);
        }
        // 場所の欄は、ページの場所に合わせる。書いている間だけは書き換えない
        if self.shown.as_ref() != Some(&(id, url.clone())) && !self.editing(id, window, cx) {
            let text = bar_text(&url);
            self.bar.update(cx, |bar, cx| {
                // 欄を押して選んだまま場所が変わったら、新しい URL を選び直す（打つとそのまま置き換わる）
                let selected = bar.focus_handle(cx).is_focused(window);
                bar.set_value(text, window, cx);
                if selected {
                    bar.select_all(window, cx);
                }
            });
            self.shown = Some((id, url.clone()));
        }
        if focus_bar {
            self.terms.update(cx, |terms, _| terms.focus_bar = false);
            self.bar.update(cx, |bar, cx| bar.focus(window, cx));
        }
        if self.terms.read(cx).show_downloads && !elsewhere {
            self.terms
                .update(cx, |terms, _| terms.show_downloads = false);
            window.activate_window();
            self.downloads
                .update(cx, |downloads, cx| downloads.show(window, cx));
        }
        let tool = |id: &'static str, icon: &str, tip: &'static str| {
            button(id)
                .icon(app_icon(icon))
                .tooltip(tip)
                // ページは上に重なるので、名前はボタンの上に出す
                .tooltip_placement(Placement::Top)
                .ghost()
                .small()
        };
        let toolbar = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .h_9()
            .px_2()
            .gap_0p5()
            .child(feel::gloss_when(
                can_back,
                tool("browser-back", "arrow-left", "戻る")
                    .disabled(!can_back)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.step(id, Step::Back, window, cx)
                    })),
            ))
            .child(feel::gloss_when(
                can_forward,
                tool("browser-forward", "arrow-right", "進む")
                    .disabled(!can_forward)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.step(id, Step::Forward, window, cx)
                    })),
            ))
            .child(feel::gloss(if loading {
                tool("browser-stop", "x", "読み込みを止める").on_click(
                    cx.listener(move |this, _, window, cx| this.step(id, Step::Stop, window, cx)),
                )
            } else {
                tool("browser-reload", "rotate-cw", "読み込み直す").on_click(
                    cx.listener(move |this, _, window, cx| this.step(id, Step::Reload, window, cx)),
                )
            }))
            .child(
                div()
                    .id("browser-url")
                    .flex_1()
                    .min_w_0()
                    .mx_1()
                    // ほかの場所から URL の欄を押したら、書いてある URL をすべて選ぶ。
                    // 欄の中にいるときに押したとき、ドラッグで範囲を選んだときは、そのまま
                    .capture_any_mouse_down(cx.listener(
                        |this, event: &MouseDownEvent, window, cx| {
                            this.select_bar_on_up = event.button == MouseButton::Left
                                && event.click_count == 1
                                && !this.bar.read(cx).focus_handle(cx).is_focused(window);
                        },
                    ))
                    .capture_any_mouse_up(cx.listener(|this, _: &MouseUpEvent, window, cx| {
                        if std::mem::take(&mut this.select_bar_on_up)
                            && this.bar.read(cx).selected_range().is_empty()
                        {
                            this.bar.update(cx, |bar, cx| bar.select_all(window, cx));
                        }
                    }))
                    .child(Input::new(&self.bar).small().aria_label("URL"))
                    .test_support(),
            )
            .children(zoom.map(|zoom| {
                let terms = self.terms.clone();
                zoom.render(cx.reduce_motion(), theme.primary, move |_, _, cx| {
                    terms.update(cx, |terms, cx| terms.zoom_page(id, Zoom::Reset, cx))
                })
            }))
            .child(feel::gloss_when(
                is_web(&url),
                tool("browser-external", "external-link", "ブラウザで開く")
                    .disabled(!is_web(&url))
                    .on_click({
                        let url = url.clone();
                        move |_, _, cx| cx.open_url(&url)
                    }),
            ))
            // Chrome と同じく、ツールバーのいちばん右にダウンロード
            .children(crate::downloads_ui::toolbar_button(&self.downloads, cx))
            // タスクから開いたページは、右にそのタスクの詳細を並べられる。詳細のすぐ隣に置く
            .children(has_task.then(|| {
                feel::gloss(
                    tool("browser-task", "panel-right", "タスクの詳細")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.terms
                                .update(cx, |terms, cx| terms.set_task_side(!terms.task_side, cx))
                        }))
                        .selected(side_on),
                )
            }));
        let body = if let Some(error) = error {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .gap_2()
                .p_4()
                .text_sm()
                .text_color(theme.danger)
                .child(div().id("browser-error").child(error).test_support())
                .child(feel::gloss(
                    button("browser-retry")
                        .icon(app_icon("rotate-cw"))
                        .label("もう一度開く")
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.step(id, Step::Reload, window, cx)
                        })),
                ))
                .into_any_element()
        } else if elsewhere {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .gap_2()
                .p_4()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(app_icon("globe").size_8())
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .child(title.unwrap_or_else(|| url.clone().into())),
                )
                .child(feel::gloss(
                    button("browser-here")
                        .icon(app_icon("monitor"))
                        .label("このウィンドウに表示")
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let here = window.window_handle().window_id();
                            this.terms.update(cx, |terms, cx| {
                                if let Some(page) = terms.page_mut(id) {
                                    // 前のウィンドウのページを捨てて、ここで作り直す。
                                    // 子のプロセスのウィンドウに置いた部品は、捨ててもらう
                                    page.host = None;
                                    page.host_shown = false;
                                    page.seen = None;
                                    page.engine = None;
                                    page.shown = false;
                                    page.window = Some(here);
                                }
                                cx.notify();
                            });
                        })),
                ))
                .into_any_element()
        } else {
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(page_view(id, shot, theme.background))
                .child(self.print.clone())
                .into_any_element()
        };
        let root = div()
            .id("browser")
            .key_context(crate::shell_keys::BROWSER)
            .track_focus(&self.focus);
        let browser = self
            .with_keys(root, cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(toolbar)
            .child(self.find.clone())
            .child(
                div()
                    .flex_none()
                    .h(gpui_kit::px(2.))
                    .w_full()
                    .when(loading, |d| d.child(loading_line(theme.primary))),
            )
            .child(body)
            .child(self.downloads.clone())
            .test_support();
        // 詳細は、ブラウザのキーの場所の外に並べる（詳細の中のキーは、詳細が受ける）
        let (whole, me) = (self.width.clone(), cx.entity_id());
        div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(browser)
            .children(self.render_side(cx))
            .children(self.side_drag_layer(id, cx))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        // 幅が変わったら、詳細とページの幅を決め直す
                        if whole.replace(bounds.size.width) != bounds.size.width {
                            cx.notify(me);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
}

// ---- AI ----

/// AI のツール `browser` の中身。メインのウィンドウで動かす。
/// `reveal` が `true` になったら、呼んだ側でシェルの場所を見える所に出す。
pub fn run_tool(args: &Value, reveal: &mut bool, cx: &mut App) -> Result<Value, String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or("action が必要です")?;
    let tab = match args.get("tab") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .ok_or_else(|| format!("tab が正しくありません: {v}"))?,
        ),
    };
    let url_arg = || {
        args.get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .ok_or("url が必要です".to_owned())
    };
    let terms = term::shared(cx);
    let target = |cx: &App| -> Result<u64, String> {
        let terms = terms.read(cx);
        terms.target_page(tab).ok_or_else(|| match tab {
            Some(tab) => format!("タブ {tab} はありません"),
            None => "ブラウザのタブを見ていません。tab を渡してください".to_owned(),
        })
    };
    let list = |cx: &App| -> Value {
        let terms = terms.read(cx);
        json!(terms
            .pages
            .iter()
            .filter(|p| p.reader.is_none())
            .map(|p| p.json(terms.active == Some(p.id)))
            .collect::<Vec<_>>())
    };
    match action {
        "list" => Ok(json!({"tabs": list(cx)})),
        "open" => {
            let url = url_arg()?;
            let id = terms
                .update(cx, |terms, cx| terms.open_page(url, cx))
                .ok_or_else(|| {
                    terms
                        .read(cx)
                        .error
                        .as_ref()
                        .map_or("開けませんでした".to_owned(), |e| e.to_string())
                })?;
            *reveal = true;
            Ok(json!({"tab": id, "url": normalize(url)}))
        }
        "show" => {
            let id = target(cx)?;
            // 小さなウィンドウのページは、そのウィンドウを手前に出す
            if let Some(popup) = terms.read(cx).page(id).filter(|p| p.popup) {
                let shown = popup
                    .popup_window
                    .and_then(|w| w.update(cx, |_, window, _| window.activate_window()).ok());
                return match shown {
                    Some(()) => Ok(json!({"tab": id, "window": true})),
                    None => Err(format!("タブ {id} の小さなウィンドウを開いていません")),
                };
            }
            terms.update(cx, |terms, cx| terms.activate(Some(id), cx));
            *reveal = true;
            Ok(json!({"tab": id}))
        }
        "navigate" => {
            let id = target(cx)?;
            let url = url_arg()?;
            terms.update(cx, |terms, cx| terms.navigate(id, url, cx));
            Ok(json!({"tab": id, "url": normalize(url)}))
        }
        "back" | "forward" | "reload" => {
            let id = target(cx)?;
            let step = match action {
                "back" => Step::Back,
                "forward" => Step::Forward,
                _ => Step::Reload,
            };
            if terms.read(cx).page(id).is_some_and(|p| p.engine.is_none()) {
                return Err(format!(
                    "タブ {id} はまだ表示していません。show で表示してから操作してください"
                ));
            }
            terms.update(cx, |terms, cx| {
                terms.error = None;
                terms.page_step(id, step, cx);
            });
            match terms.read(cx).error.clone() {
                Some(error) => Err(error.to_string()),
                None => Ok(json!({"tab": id})),
            }
        }
        "zoom_in" | "zoom_out" | "zoom_reset" => {
            let id = target(cx)?;
            let step = match action {
                "zoom_in" => Zoom::In,
                "zoom_out" => Zoom::Out,
                _ => Zoom::Reset,
            };
            terms.update(cx, |terms, cx| {
                terms.error = None;
                terms.zoom_page(id, step, cx);
            });
            let terms = terms.read(cx);
            match &terms.error {
                Some(error) => Err(error.to_string()),
                None => Ok(json!({
                    "tab": id,
                    "zoom": terms.page(id).map(|p| zoom_label(p.zoom)),
                })),
            }
        }
        "close" => {
            let id = target(cx)?;
            terms.update(cx, |terms, cx| terms.close(id, cx));
            Ok(json!({"closed": id}))
        }
        "open_external" => {
            let url = match url_arg() {
                Ok(url) => url.to_owned(),
                Err(_) => {
                    let id = target(cx)?;
                    terms
                        .read(cx)
                        .page(id)
                        .map(|p| p.url.clone())
                        .unwrap_or_default()
                }
            };
            if !is_web(&url) {
                return Err(format!("Web のページではありません: {url}"));
            }
            cx.open_url(&url);
            Ok(json!({"opened": url}))
        }
        other => Err(format!("action が正しくありません: {other}")),
    }
}

/// AI がページの文字を読む。読み終わると、AI に渡す文字列が届く。
pub fn read_page(args: &Value, cx: &mut App) -> Result<async_channel::Receiver<String>, String> {
    let tab = match args.get("tab") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .ok_or_else(|| format!("tab が正しくありません: {v}"))?,
        ),
    };
    let max = args
        .get("max_chars")
        .and_then(Value::as_u64)
        .map_or(MAX_READ_CHARS, |n| (n as usize).clamp(500, MAX_READ_CHARS));
    let terms = term::shared(cx).read(cx);
    let id = terms.target_page(tab).ok_or_else(|| match tab {
        Some(tab) => format!("タブ {tab} はありません"),
        None => {
            "ブラウザのタブを見ていません。browser の list でタブを調べて、tab を渡してください"
                .to_owned()
        }
    })?;
    let page = terms.page(id).ok_or("タブがありません")?;
    let engine = page.engine.clone().ok_or_else(|| {
        format!("タブ {id} はまだ表示していません。browser の show で表示してから読んでください")
    })?;
    let (tx, rx) = async_channel::bounded(1);
    let loading = page.loading;
    engine.read(Box::new(move |raw: String| {
        // 待っている AI がもういなければ、渡す先がない
        let _ = tx.try_send(page_text(id, &raw, loading, max));
    }))?;
    Ok(rx)
}

/// 見せずに読むページを、読み終わる前に捨てられたとみなすまでの長さ。
const READER_LIFE: Duration = Duration::from_secs(90);

/// 見せずに読むページの、読み終わるのを待つ長さ。
const READER_WAIT: Duration = Duration::from_secs(40);

/// 見せずに読むページの様子を見に行く間隔。
const READER_STEP: Duration = Duration::from_millis(50);

/// 読み込みが終わってから、ページが中身を並べ終わるのを待つ長さ。
const READER_SETTLE: Duration = Duration::from_millis(800);

/// ページを見せずに開き、ユーザーのログインのまま読む。`gh` や Slack CLI で読めなかったリンクに使う。
/// 読み込みが終わったらスクリプトを 1 回動かし、結果（[`malakt_ai::page::POLL`]）が置かれるまで待つ。
/// ページはメインのウィンドウ（なければ開いているウィンドウ）に隠して置き、読み終わったら捨てる。
pub async fn read_hidden(
    read: malakt_ai::page::Read,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<Value, String> {
    let terms = cx.update(|cx| term::shared(cx));
    let window = cx
        .update(|cx| {
            crate::session::main_window(cx)
                .or_else(|| cx.active_window())
                .or_else(|| cx.windows().into_iter().next())
        })
        .ok_or("ウィンドウを開いていません")?;
    let id = terms.update(cx, |terms, _| terms.open_reader(&read.url))?;
    // 待っている間にチャットを止めると、この先へは進まない。そのときもページを捨てる
    cx.spawn({
        let terms = terms.downgrade();
        async move |cx| {
            cx.background_executor()
                .timer(READER_WAIT + READER_STEP)
                .await;
            // アプリを閉じていれば、ページはもうない
            let _ = terms.update(cx, |terms, cx| {
                terms.close_reader(id);
                cx.notify();
            });
        }
    })
    .detach();
    let result = watch_reader(&terms, window, id, &read, cx).await;
    terms.update(cx, |terms, cx| {
        terms.close_reader(id);
        cx.notify();
    });
    result
}

/// 見せずに読むページの部品を作り、読み込みを待ち、スクリプトを動かして、結果を待つ。
async fn watch_reader(
    terms: &Entity<Terms>,
    window: AnyWindowHandle,
    id: u64,
    read: &malakt_ai::page::Read,
    cx: &mut gpui_kit::AsyncApp,
) -> Result<Value, String> {
    let (tx, rx) = async_channel::unbounded::<String>();
    // 読み込みが終わってから待った長さと、スクリプトを動かしたか
    let mut loaded: Option<Duration> = None;
    let mut running = false;
    let mut waited = Duration::ZERO;
    while waited < READER_WAIT {
        cx.background_executor().timer(READER_STEP).await;
        waited += READER_STEP;
        let (engine, loading, error, creating) = terms
            .read_with(cx, |terms, _| {
                terms.page(id).map(|p| {
                    (
                        p.engine.clone(),
                        p.loading,
                        p.error.clone(),
                        p.creating || terms.building,
                    )
                })
            })
            .ok_or("読んでいる途中で、ページが閉じられました")?;
        if let Some(error) = error {
            return Err(error.to_string());
        }
        let Some(engine) = engine else {
            // 部品は 1 つずつ作る。ほかのページを作っている間は、次の回に作る
            if !creating {
                window
                    .update(cx, |_, window, cx| {
                        terms.update(cx, |terms, cx| {
                            if let Some(page) = terms.page_mut(id) {
                                page.creating = true;
                            }
                            terms.create_engine(id, window, cx);
                        })
                    })
                    .map_err(|_| "読んでいる途中で、ウィンドウが閉じられました".to_owned())?;
            }
            continue;
        };
        if loading {
            // 読み込み直した（ログインのページへ移ったなど）。移った先で動かし直す
            (loaded, running) = (None, false);
            continue;
        }
        let settled = loaded.get_or_insert(Duration::ZERO);
        if read.settle && *settled < READER_SETTLE {
            *settled += READER_STEP;
            continue;
        }
        if !running {
            running = true;
            // 結果は、あとで POLL で読む
            engine.eval(&read.script, Box::new(|_| {}))?;
            continue;
        }
        while let Ok(raw) = rx.try_recv() {
            if let Some(page) = malakt_ai::page::parse_poll(&raw) {
                return Ok(page);
            }
        }
        let tx = tx.clone();
        engine.eval(
            malakt_ai::page::POLL,
            Box::new(move |raw| {
                // 待つのをやめたあとに届いた答えは、渡す先がない
                let _ = tx.try_send(raw);
            }),
        )?;
    }
    Err(if loaded.is_some() {
        "ページを読み終わりませんでした".into()
    } else {
        "ページの読み込みが終わりませんでした".into()
    })
}

/// [`Engine::print_title`] の結果（JSON の文字列）から題名を取り出す。題名がなければ `None`。
pub fn print_title(raw: &str) -> Option<String> {
    let title = match serde_json::from_str::<Value>(raw) {
        Ok(Value::String(title)) => title,
        _ => return None,
    };
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

/// 聞き直すたびに進む番号。前の回の答えが古いかを見る。
#[derive(Default)]
struct Turn(u64);

impl Turn {
    fn next(&mut self) -> u64 {
        self.0 += 1;
        self.0
    }

    fn stale(&self, turn: u64) -> bool {
        self.0 != turn
    }
}

/// ページを読んだ結果（JSON の文字列）を、AI に渡す形にする。
pub fn page_text(id: u64, raw: &str, loading: bool, max: usize) -> String {
    // スクリプトの結果は、文字列を JSON にしたもの（さらに JSON の文字列に包まれる）
    let inner: Value = match serde_json::from_str::<Value>(raw) {
        Ok(Value::String(text)) => serde_json::from_str(&text).unwrap_or(Value::Null),
        Ok(value) => value,
        Err(_) => Value::Null,
    };
    let Value::Object(mut page) = inner else {
        return json!({"tab": id, "error": "ページの文字を読めませんでした"}).to_string();
    };
    let text = page
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let total = text.chars().count();
    let clipped: String = text.chars().take(max).collect();
    page.insert("text".into(), json!(clipped));
    page.insert("tab".into(), json!(id));
    page.insert("loading".into(), json!(loading));
    if total > max {
        page.insert("truncated".into(), json!(total));
    }
    Value::Object(page).to_string()
}

/// AI に伝える、ユーザーが見ているページ。見ていなければ `None`。
pub fn ai_place(cx: &App) -> Option<String> {
    let terms = cx.try_global::<term::SharedTerms>()?.0.read(cx);
    let page = terms.active_page()?;
    Some(format!(
        "ユーザーはアプリ内ブラウザでタブ {}「{}」（{}）を見ています。ページの中身が要るときは {READ_TOOL} で読めます。",
        page.id,
        page.title.as_deref().unwrap_or(""),
        page.url
    ))
}

// ---- 置き場所とディスク ----

/// ログインの情報とキャッシュを置く場所（Windows と Linux）。データベースの隣。
pub fn profile_dir() -> PathBuf {
    crate::database_path()
        .parent()
        .map(|dir| dir.join("browser"))
        .unwrap_or_else(|| PathBuf::from("browser"))
}

/// macOS の WKWebView がデータを置く場所。
#[cfg(target_os = "macos")]
fn mac_dirs() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let lib = home.join("Library");
    // バンドルの ID（プロファイルが違っても同じ）
    let mut names = vec![crate::APP_ID.to_owned()];
    // 開発中（.app にしていない）は、実行ファイルの名前になる
    if let Some(name) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.file_name().map(|n| n.to_string_lossy().into_owned()))
    {
        names.push(name);
    }
    let profile = crate::profiles::current_id();
    if !profile.is_empty() {
        // デフォルトでないプロファイルは、自分の置き場（WebsiteDataStore/<ID>）だけ
        let store = uuid_text(crate::profiles::data_store_of(&profile));
        return names
            .iter()
            .map(|name| {
                lib.join("WebKit")
                    .join(name)
                    .join("WebsiteDataStore")
                    .join(&store)
            })
            .collect();
    }
    names
        .iter()
        .flat_map(|name| {
            [
                lib.join("WebKit").join(name),
                lib.join("HTTPStorages").join(name),
                lib.join("Caches").join(name).join("WebKit"),
            ]
        })
        .collect()
}

/// 16 バイトの ID を、WebKit がフォルダーの名前にする形（大文字の UUID）にする。
#[cfg(target_os = "macos")]
fn uuid_text(bytes: [u8; 16]) -> String {
    let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// キャッシュの置き場所。消してもログインは残る。
fn cache_dirs() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        mac_dirs()
            .into_iter()
            .filter(|dir| {
                dir.ends_with("WebKit")
                    && dir
                        .parent()
                        .is_some_and(|p| p.parent().is_some_and(|p| p.ends_with("Caches")))
            })
            .collect()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let profile = profile_dir();
        let chromium = profile.join("EBWebView");
        let default = chromium.join("Default");
        vec![
            // Windows（WebView2）
            default.join("Cache"),
            default.join("Code Cache"),
            default.join("GPUCache"),
            default.join("Service Worker").join("CacheStorage"),
            default.join("Service Worker").join("ScriptCache"),
            chromium.join("GrShaderCache"),
            chromium.join("ShaderCache"),
            chromium.join("GraphiteDawnCache"),
            // Linux（WebKitGTK）
            profile.join("WebKitCache"),
            profile.join("CacheStorage"),
        ]
    }
}

/// フォルダーの中のファイルの大きさの合計。
pub fn dir_size(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => dir_size(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// ブラウザのデータの大きさ（ログインの情報とキャッシュの合計）。
pub fn usage() -> u64 {
    #[cfg(target_os = "macos")]
    {
        mac_dirs().iter().map(|d| dir_size(d)).sum()
    }
    #[cfg(not(target_os = "macos"))]
    {
        dir_size(&profile_dir())
    }
}

/// キャッシュが上限を超えていれば消す。ページを開く前に 1 回だけ呼ぶ。
pub fn trim_caches(limit: u64) -> Result<(), String> {
    let dirs = cache_dirs();
    let total: u64 = dirs.iter().map(|d| dir_size(d)).sum();
    if total <= limit {
        return Ok(());
    }
    let mut failed = Vec::new();
    for dir in dirs.iter().filter(|d| d.exists()) {
        if let Err(e) = std::fs::remove_dir_all(dir) {
            failed.push(format!("{}: {e}", dir.display()));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "ブラウザのキャッシュを消せませんでした: {}",
            failed.join("、")
        ))
    }
}

/// ブラウザのデータをすべて消す（ページを開いていないとき）。
fn remove_profile() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let dirs = mac_dirs();
    #[cfg(not(target_os = "macos"))]
    let dirs = [profile_dir()];
    let mut failed = Vec::new();
    for dir in dirs.iter().filter(|d| d.exists()) {
        if let Err(e) = remove_own(dir) {
            failed.push(format!("{}: {e}", dir.display()));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("、"))
    }
}

/// フォルダーを消す。macOS のデフォルトのプロファイルでは、ほかのプロファイルの置き場
/// （`WebsiteDataStore`）を残す。
fn remove_own(dir: &std::path::Path) -> std::io::Result<()> {
    let keep_stores = cfg!(target_os = "macos")
        && crate::profiles::current_id().is_empty()
        && dir.join("WebsiteDataStore").exists();
    if !keep_stores {
        return std::fs::remove_dir_all(dir);
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_name() == "WebsiteDataStore" {
            continue;
        }
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

thread_local! {
    /// キャッシュの整理を済ませたか。
    static TRIMMED: RefCell<bool> = const { RefCell::new(false) };
}

/// 最初のページを開く前に、キャッシュを整理する。
pub(crate) fn trim_once() -> Result<(), String> {
    if TRIMMED.with(|t| std::mem::replace(&mut *t.borrow_mut(), true)) {
        return Ok(());
    }
    trim_caches(CACHE_LIMIT)
}

/// ブラウザのデータの大きさを裏で数える。数え終わったら `Terms::usage` に入る。
pub fn count_usage(cx: &mut App) {
    let terms = term::shared(cx);
    cx.spawn(async move |cx| {
        let size = cx.background_executor().spawn(async { usage() }).await;
        terms.update(cx, |terms, cx| {
            terms.usage = Some(size);
            cx.notify();
        });
    })
    .detach();
}

/// 開いているウィンドウの、描いた回。
pub type Frames = HashMap<WindowId, u64>;

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        file_url, host, is_web, normalize, opens_inside, page_text, NewWindows, Opens, WindowHint,
        SEARCH,
    };

    const LINK: &str = "https://ij8nrifm.example/a";
    const PAGE: u64 = 1;

    /// ふつうに頼まれた新しいウィンドウ（`target="_blank"`、Ctrl+クリック）は、タブで開く。
    #[test]
    fn a_new_window_asked_by_the_page_opens_in_a_tab() {
        let mut asks = NewWindows::default();
        assert_eq!(asks.asked(PAGE, LINK, Instant::now()), Opens::Tab);
    }

    /// ホイールクリックで小さなウィンドウを開いたあとに、部品から届く同じリンクの頼みは捨てる。
    #[test]
    fn the_echo_of_a_middle_click_is_dropped() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        asks.opened_popup(LINK, now);
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Nothing);
        // 1 回だけ。そのあとの頼みはタブ
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Tab);
        // 時間がたったものは捨てない
        asks.opened_popup(LINK, now);
        assert_eq!(
            asks.asked(PAGE, LINK, now + Duration::from_secs(2)),
            Opens::Tab
        );
    }

    /// Shift+クリックの直後に部品から届く頼みは、小さなウィンドウで開く。
    #[test]
    fn a_shift_click_opens_a_window() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        asks.hint(PAGE, WindowHint::Pressed, now);
        // ページが押したときに場所を書き換えても（検索の結果のリンクなど）、ウィンドウで開く
        assert_eq!(
            asks.asked(
                PAGE,
                "https://ij8nrifm.example/redirect?to=a",
                now + Duration::from_millis(300)
            ),
            Opens::Window
        );
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Tab, "1 回だけ");
        // 押してから時間がたった頼みは、ページが自分で開いたものなのでタブ
        asks.hint(PAGE, WindowHint::Pressed, now);
        assert_eq!(
            asks.asked(PAGE, LINK, now + Duration::from_secs(2)),
            Opens::Tab
        );
        // Web でない場所は、小さなウィンドウにしない
        asks.hint(PAGE, WindowHint::Pressed, now);
        assert_eq!(asks.asked(PAGE, "file:///C:/a.html", now), Opens::Tab);
    }

    /// Shift+クリックをページが止めて頼みが届かなくても、次にページを押したら知らせは捨てる。
    #[test]
    fn a_new_press_on_the_page_forgets_the_shift_click() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        asks.hint(PAGE, WindowHint::Pressed, now);
        asks.page_pressed(PAGE + 1);
        asks.page_pressed(PAGE);
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Tab);
    }

    /// 知らせは、それを送ったページの頼みにだけ使う。ほかのタブで開いた同じリンクはタブ。
    #[test]
    fn a_hint_from_one_page_does_not_open_a_window_for_another() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        asks.hint(PAGE, WindowHint::Menu(Some(LINK.into())), now);
        asks.hint(PAGE, WindowHint::Pressed, now);
        assert_eq!(asks.asked(PAGE + 1, LINK, now), Opens::Tab);
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Window);
    }

    /// 部品の頼みから小さなウィンドウを開いたあとに、同じリンクを続けて押しても、また開く
    /// （重複を捨てるのは、ページの知らせで開いたときだけ）。
    #[test]
    fn the_same_link_pressed_again_opens_again() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        for _ in 0..2 {
            asks.hint(PAGE, WindowHint::Pressed, now);
            assert_eq!(asks.asked(PAGE, LINK, now), Opens::Window);
        }
    }

    /// 右クリックのメニューの「新しいウィンドウで開く」は、小さなウィンドウで開く。
    /// メニューを閉じた（ページを押した）あとや、ほかのリンクの頼みはタブ。
    #[test]
    fn open_in_new_window_from_the_menu_opens_a_window() {
        let now = Instant::now();
        let mut asks = NewWindows::default();
        asks.hint(PAGE, WindowHint::Menu(Some(LINK.into())), now);
        assert_eq!(
            asks.asked(PAGE, "https://ij8nrifm.example/other", now),
            Opens::Tab
        );
        assert_eq!(
            asks.asked(PAGE, LINK, now + Duration::from_secs(10)),
            Opens::Window
        );
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Tab, "1 回だけ");
        asks.hint(PAGE, WindowHint::Menu(Some(LINK.into())), now);
        asks.hint(PAGE, WindowHint::Menu(None), now);
        assert_eq!(asks.asked(PAGE, LINK, now), Opens::Tab);
    }

    #[test]
    fn what_is_typed_becomes_a_place() {
        assert_eq!(normalize("github.com"), "https://github.com");
        assert_eq!(normalize(" https://a.example/x "), "https://a.example/x");
        assert_eq!(normalize("localhost:3000"), "http://localhost:3000");
        assert_eq!(normalize(""), "about:blank");
        assert_eq!(normalize("rust gpui"), format!("{SEARCH}rust+gpui"));
        assert_eq!(normalize("日本"), format!("{SEARCH}%E6%97%A5%E6%9C%AC"));
    }

    #[test]
    fn a_local_file_becomes_a_file_url() {
        let home = std::path::Path::new("/home/me");
        let url = |text: &str| file_url(text, Some(home));
        let same = "file:///C:/Users/me/Downloads/shift.html";
        assert_eq!(normalize(same), same);
        assert_eq!(
            url("FILE:///C:/a.html").as_deref(),
            Some("file:///C:/a.html")
        );
        assert_eq!(
            url("file://C:/a.html").as_deref(),
            Some("file:///C:/a.html")
        );
        assert_eq!(url("file:/C:/a.html").as_deref(), Some("file:///C:/a.html"));
        assert_eq!(url("file:C:\\a.html").as_deref(), Some("file:///C:/a.html"));
        assert_eq!(
            url("file://localhost/etc/hosts").as_deref(),
            Some("file:///etc/hosts")
        );
        assert_eq!(
            url("file://nas/share/a.html").as_deref(),
            Some("file://nas/share/a.html")
        );
        assert_eq!(
            url("file:///a%20b.html").as_deref(),
            Some("file:///a%20b.html")
        );
        assert_eq!(
            url("file:///localhost/a.html").as_deref(),
            Some("file:///localhost/a.html")
        );
        assert_eq!(url("file://"), None);
        assert_eq!(
            url("C:\\Users\\me\\Downloads\\shift.html").as_deref(),
            Some(same)
        );
        assert_eq!(url("c:/a.html").as_deref(), Some("file:///c:/a.html"));
        assert_eq!(
            url("\"C:\\My Docs\\予定 #1.html\"").as_deref(),
            Some("file:///C:/My%20Docs/%E4%BA%88%E5%AE%9A%20%231.html")
        );
        assert_eq!(
            url("\\\\nas\\share\\a b.html").as_deref(),
            Some("file://nas/share/a%20b.html")
        );
        assert_eq!(url("/etc/hosts").as_deref(), Some("file:///etc/hosts"));
        assert_eq!(url("~/a.html").as_deref(), Some("file:///home/me/a.html"));
        assert_eq!(
            file_url("~\\a.html", Some(std::path::Path::new("C:\\Users\\me"))).as_deref(),
            Some("file:///C:/Users/me/a.html")
        );
        assert_eq!(file_url("~/a.html", None), None);
        for other in [
            "github.com",
            "localhost:3000",
            "//a.example/x",
            "a/b",
            "C:",
            "rust gpui",
        ] {
            assert_eq!(url(other), None, "{other}");
        }
        assert!(opens_inside(same));
        assert!(opens_inside("https://a.example"));
        assert!(!opens_inside("mailto:a@ij8nrifm.example"));
        assert!(!is_web(same));
    }

    #[test]
    fn the_host_is_shown_without_the_rest() {
        assert_eq!(host("https://github.com/a/b?c"), Some("github.com"));
        assert_eq!(
            host("https://user@ij8nrifm.example:8080/"),
            Some("ij8nrifm.example:8080")
        );
        assert_eq!(host("about:blank"), None);
        assert!(is_web("HTTPS://x.example"));
        assert!(!is_web("malakt-mahoz://task/1"));
    }

    #[test]
    fn the_zoom_moves_one_level_at_a_time() {
        use super::{zoom_label, zoom_step, Zoom};
        assert_eq!(zoom_step(1.0, Zoom::In), 1.1);
        assert_eq!(zoom_step(1.0, Zoom::Out), 0.9);
        assert_eq!(zoom_step(1.25, Zoom::Reset), 1.0);
        assert_eq!(zoom_step(5.0, Zoom::In), 5.0);
        assert_eq!(zoom_step(0.25, Zoom::Out), 0.25);
        // 段の間の値からは、近い次の段へ
        assert_eq!(zoom_step(1.2, Zoom::In), 1.25);
        assert_eq!(zoom_step(1.2, Zoom::Out), 1.1);
        assert_eq!(zoom_label(0.67), "67%");
        assert_eq!(zoom_label(1.1), "110%");
        assert_eq!(Zoom::parse("zoom:in"), Some(Zoom::In));
        assert_eq!(Zoom::parse("zoom:reset"), Some(Zoom::Reset));
        assert_eq!(Zoom::parse("focus"), None);
    }

    #[test]
    fn the_page_text_is_clipped_for_the_ai() {
        let raw = serde_json::to_string(
            &serde_json::json!({"url": "https://a", "title": "A", "selection": "", "text": "本国民は恒"})
                .to_string(),
        )
        .unwrap();
        let out: serde_json::Value = serde_json::from_str(&page_text(3, &raw, false, 3)).unwrap();
        assert_eq!(out["text"], "本国民");
        assert_eq!(out["truncated"], 5);
        assert_eq!(out["tab"], 3);
        let out: serde_json::Value = serde_json::from_str(&page_text(3, "null", false, 3)).unwrap();
        assert!(out["error"].is_string());
    }
}
