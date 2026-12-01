//! ペイン。タスクの画面を縦横に何度でも分け、Ctrl+B のキーとマウスで動かす。
//!
//! ウィンドウの `MainView` が 1 つ目のペインの中身を兼ね、分けて増えたペインは、
//! それぞれ別の `MainView`（`embedded`）が中身を持つ。どのペインも別々の場所・絞り込み・詳細を持つ。

use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::panes::{resize_step, Action, Dir, Keys, Layout, PaneId, Rect, PRESETS};

use crate::ai_view::{AiPane, PaneMode};
use crate::db;
use crate::feel::{self, Lit};
use crate::pane_pick::{Candidate, PanePick, PickEvent, Target};
use crate::render::app_icon;
use crate::scroll::Menus;
use crate::session::WindowState;
use crate::shadow::{Elevate, Elevation};
use crate::state::{MainView, Nav};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::PopupMenuItem;

const KEYS_SETTING: &str = "panes.keys";
const PRESETS_SETTING: &str = "panes.presets";

/// ペインの上に重ねて出すもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneOverlay {
    /// キーの一覧。
    Help,
    /// 配置のプリセット。
    Presets,
}

/// ウィンドウから外したペイン。
struct Detached {
    state: WindowState,
    /// 移した先が会話を出すまで持っておく、元のペインの会話。
    keep: Option<Entity<AiPane>>,
    /// AI bot のウィンドウのチャットがほかの会話に移るのを、待ってから渡す。
    settle: bool,
}

impl Detached {
    /// 外したペインの中身を、今の更新が終わってから `to` に渡す。
    fn deliver(self, cx: &mut App, to: impl FnOnce(WindowState, &mut App) + 'static) {
        let Detached {
            state,
            keep,
            settle,
        } = self;
        let pass = move |cx: &mut App| {
            to(state, cx);
            drop(keep);
        };
        if settle {
            cx.defer(move |cx| cx.defer(pass));
        } else {
            cx.defer(pass);
        }
    }
}

/// ペインの境界のドラッグ。境界の道順、左右に分ける境界か、分けている範囲。
#[derive(Debug, Clone, PartialEq)]
pub struct BorderDrag {
    pub path: Vec<bool>,
    pub horizontal: bool,
    pub within: Rect,
}

/// ドラッグしているタブ。
#[derive(Clone)]
pub struct TabDrag {
    pub pane: PaneId,
    /// タブのあるウィンドウの画面。
    pub view: EntityId,
    pub name: SharedString,
}

/// ドラッグしている間、マウスの所に出すタブの名前。
struct TabChip(SharedString);

impl Render for TabChip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_2()
            .py_1()
            .rounded(px(7.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .text_xs()
            .text_color(theme.foreground)
            .child(self.0.clone())
    }
}

/// ペインの右クリックのメニューですること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaneMenu {
    Do(Action),
    /// 中身を選ぶところを出す。
    Replace,
    Close,
    /// 最前面に表示を切り替える。
    OnTop,
}

/// 名前が読めるタブの幅、アイコンだけのタブの幅、タブの行の両端と ＋ の幅、
/// バーのボタン 3 つの幅（拡大率を掛ける前の値）。
const TAB_READABLE: f32 = 112.;
const TAB_BRIEF: f32 = 32.;
const TAB_ROW_EDGE: f32 = 46.;
const TOOL_GROUP: f32 = 78.;

/// ペインの上のバーの高さと、境界をつかめる幅。
const BAR: f32 = 30.;
const GRIP: f32 = 8.;

impl MainView {
    /// 今のペインが、分けて増えたペインなら、その中身。
    pub fn focused_child(&self) -> Option<Entity<MainView>> {
        self.children.get(&self.layout.focus()).cloned()
    }

    /// 今のペインが見ている場所。左のメニューと上のバーは、これを出す。
    /// ペイン・ペインに置いた bot・右のチャットの、落とせる場所を忘れる。描いたものは、描くときに覚え直す。
    /// 隠れたタブのペインや閉じたチャットの場所に、ドラッグしたものが落ちないようにする。
    pub(crate) fn forget_pane_drops(&self, cx: &App) {
        for child in self.children.values() {
            let child = child.read(cx);
            child.drops.clear();
            if let Some(pane) = &child.bot_pane {
                pane.read(cx).drops.clear();
            }
        }
        for pane in [&self.ai_pane, &self.bot_pane].into_iter().flatten() {
            pane.read(cx).drops.clear();
        }
    }

    pub fn shown_nav(&self, cx: &App) -> Nav {
        match self.focused_child() {
            Some(child) => child.read(cx).nav.clone(),
            None => self.nav.clone(),
        }
    }

    pub fn load_pane_keys(&mut self, cx: &App) {
        if let Ok(Some(code)) = db::shared(cx).read(cx).store.setting(KEYS_SETTING) {
            self.pane_keys = Keys::from_code(&code);
        }
    }

    pub fn load_pane_presets(&mut self, cx: &App) {
        if let Ok(Some(json)) = db::shared(cx).read(cx).store.setting(PRESETS_SETTING) {
            self.pane_presets = serde_json::from_str(&json).unwrap_or_default();
        }
    }

    /// 保存してある配置を読み直す。別のウィンドウや AI が変えた分を、古い一覧で上書きしないため。
    fn fresh_pane_presets(&mut self, cx: &App) -> Vec<(String, String)> {
        self.load_pane_presets(cx);
        self.pane_presets.clone()
    }

    fn store_pane_presets(
        &mut self,
        presets: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Ok(json) = serde_json::to_string(&presets) else {
            return false;
        };
        let saved = self
            .write(cx, |s| s.set_setting(PRESETS_SETTING, Some(&json)))
            .is_some();
        if saved {
            self.pane_presets = presets;
        }
        cx.notify();
        saved
    }

    /// 今の配置を保存する。`name` がなければ「配置 N」。同じ配置がもうあれば増やさず、
    /// `name` があればその配置の名前を変える。保存した配置の名前を返す。
    pub fn save_pane_preset(
        &mut self,
        name: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let text = self.layout.encode();
        let presets = self.fresh_pane_presets(cx);
        if let Some((old, _)) = presets.iter().find(|(_, saved)| *saved == text) {
            let old = old.clone();
            return match name {
                Some(name) => self.rename_pane_preset(&old, name, cx),
                None => Ok(old),
            };
        }
        let name = match name.map(str::trim) {
            Some(name) => {
                pane_preset_name_free(&presets, name, None)?;
                name.to_owned()
            }
            None => (1..)
                .map(|n| format!("配置 {n}"))
                .find(|name| pane_preset_name_free(&presets, name, None).is_ok())
                .expect("使っていない番号がある"),
        };
        let mut presets = presets;
        presets.push((name.clone(), text));
        if self.store_pane_presets(presets, cx) {
            Ok(name)
        } else {
            Err(format!("配置「{name}」を保存できませんでした"))
        }
    }

    /// プリセットの一覧の「今の配置を保存」。保存して、そのまま名前を書けるようにする。
    pub fn save_pane_preset_and_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.save_pane_preset(None, cx) {
            Ok(name) => self.start_pane_preset_naming(&name, window, cx),
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
            }
        }
    }

    /// 保存した配置の名前を変える。最初からある配置や、ほかの保存した配置と同じ名前にはしない。
    pub fn rename_pane_preset(
        &mut self,
        name: &str,
        new_name: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let new_name = new_name.trim();
        let mut presets = self.fresh_pane_presets(cx);
        let at = presets
            .iter()
            .position(|(n, _)| n == name)
            .ok_or_else(|| format!("「{name}」という保存した配置はありません"))?;
        if new_name.is_empty() {
            return Err("配置の名前が空です".into());
        }
        if new_name == name {
            return Ok(name.to_owned());
        }
        pane_preset_name_free(&presets, new_name, Some(at))?;
        presets[at].0 = new_name.to_owned();
        if self.store_pane_presets(presets, cx) {
            Ok(new_name.to_owned())
        } else {
            Err(format!("配置「{name}」の名前を変えられませんでした"))
        }
    }

    /// 保存した配置の名前を、その場で書き直す。
    pub fn start_pane_preset_naming(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = name.to_owned();
        self.inputs.pane_preset_name.update(cx, |s, cx| {
            s.set_value(name.clone(), window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.pane_preset_naming = Some(name);
        cx.notify();
    }

    /// 書いた配置の名前を保存する。Enter か、ほかの場所を押したとき。空にしたときは今の名前のまま。
    pub fn save_pane_preset_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.pane_preset_naming.clone() else {
            return;
        };
        let new_name = self
            .inputs
            .pane_preset_name
            .read(cx)
            .value()
            .trim()
            .to_owned();
        if !new_name.is_empty() {
            if let Err(error) = self.rename_pane_preset(&name, &new_name, cx) {
                // 書いた名前を残したまま、何が失敗したかを出す
                self.error = Some(error.into());
                cx.notify();
                return;
            }
        }
        self.pane_preset_naming = None;
        self.leave_input(&self.inputs.pane_preset_name.clone(), window, cx);
        cx.notify();
    }

    /// 保存した配置を名前で消す。
    pub fn delete_pane_preset(&mut self, name: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let mut presets = self.fresh_pane_presets(cx);
        let at = presets
            .iter()
            .position(|(n, _)| n == name)
            .ok_or_else(|| format!("「{name}」という保存した配置はありません"))?;
        presets.remove(at);
        if self.pane_preset_naming.as_deref() == Some(name) {
            self.pane_preset_naming = None;
        }
        if self.store_pane_presets(presets, cx) {
            Ok(())
        } else {
            Err(format!("配置「{name}」を削除できませんでした"))
        }
    }

    pub fn set_pane_keys(&mut self, keys: Keys, cx: &mut Context<Self>) {
        if self
            .write(cx, |s| s.set_setting(KEYS_SETTING, Some(keys.code())))
            .is_some()
        {
            self.pane_keys = keys;
        }
        cx.notify();
    }

    fn new_child(
        &mut self,
        id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MainView> {
        let motion = self.motion;
        let parent = cx.weak_entity();
        let child = cx.new(|cx| {
            let mut view = MainView::new(window, cx);
            view.embedded = true;
            view.parent = Some(parent);
            view.bots_window = self.bots_window;
            view.motion = motion;
            view
        });
        // 上のバーの名前と保存する状態が変わったら、描き直して覚える
        crate::part::observe_shown(&child, |child, cx| child.shown_outside(cx), cx).detach();
        self.children.insert(id, child.clone());
        child
    }

    pub(crate) fn new_child_for_session(
        &mut self,
        id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MainView> {
        self.new_child(id, window, cx)
    }

    /// ペインの状態。保存や複製に使う。
    fn pane_state(&self, id: PaneId, cx: &App) -> WindowState {
        match self.children.get(&id) {
            Some(child) => child.read(cx).own_state(cx),
            None => self.own_state(cx),
        }
    }

    /// 今のペインを分け、新しいペインをその向きに置く。新しいペインはホームから始まる。
    pub fn split_pane(&mut self, dir: Dir, window: &mut Window, cx: &mut Context<Self>) -> PaneId {
        // AI bot のウィンドウでは、新しいペインも今のペインの bot との会話から始まる
        let bot = self
            .bots_window
            .then(|| self.pane_bot(self.layout.focus(), cx))
            .flatten();
        let id = self.layout.split(dir);
        let child = self.new_child(id, window, cx);
        match bot {
            Some(bot) => self.put_bot_in_pane(id, &bot.id, window, cx),
            None => child.update(cx, |c, cx| c.reload(cx)),
        }
        cx.notify();
        id
    }

    /// 今のペインと同じ場所に、新しいペインをタブとして重ねる。
    pub fn add_pane_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> PaneId {
        // AI bot のウィンドウでは、新しいタブも今のペインの bot との会話から始まる
        let bot = self
            .bots_window
            .then(|| self.pane_bot(self.layout.focus(), cx))
            .flatten();
        let id = self.layout.add_tab();
        let child = self.new_child(id, window, cx);
        match bot {
            Some(bot) => self.put_bot_in_pane(id, &bot.id, window, cx),
            None => child.update(cx, |c, cx| c.reload(cx)),
        }
        cx.notify();
        id
    }

    /// 今のペインと同じ中身のペインを、右に足す。
    pub fn duplicate_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> PaneId {
        if self.own_is_chat(self.layout.focus()) {
            return self.split_pane(Dir::Right, window, cx);
        }
        let state = self.pane_state(self.layout.focus(), cx);
        let id = self.layout.split(Dir::Right);
        let child = self.new_child(id, window, cx);
        child.update(cx, |c, cx| c.restore_own(&state, window, cx));
        cx.notify();
        id
    }

    /// このペインに bot を置く。`chat` があればその会話を、なければその bot のいちばん新しい会話を出す。
    /// ペインごとに別の会話を持つので、いくつ並べても同時に話せる。
    pub fn set_bot_pane(
        &mut self,
        bot: &str,
        chat: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chats_pane = None;
        self.task_pane = false;
        // タスクを開く・今見ている場所を伝えるのは、ウィンドウの画面。AI bot のウィンドウには、それがない
        let main =
            (!self.bots_window).then(|| self.parent.clone().unwrap_or_else(|| cx.weak_entity()));
        // ターミナルを置いていたペインは、会話のペインに作り直す
        let pane = match self
            .bot_pane
            .clone()
            .filter(|pane| !pane.read(cx).is_term())
        {
            Some(pane) => pane,
            None => {
                let pane = cx.new(|cx| AiPane::new(PaneMode::Pane, main, window, cx));
                // 会話や bot を替えたら、上のバーの名前と保存する状態も変わる
                crate::part::observe_shown(&pane, AiPane::shown_outside, cx).detach();
                self.bot_pane = Some(pane.clone());
                pane
            }
        };
        pane.update(cx, |pane, cx| {
            if !chat.is_some_and(|chat| pane.show_chat(chat, cx)) {
                pane.show_bot(bot, cx);
            }
            pane.focus_input(window, cx);
        });
        cx.notify();
    }

    /// このペインにターミナルを置く。ターミナルは 1 つなので、ほかの場所に出ていれば、ここへ移る。
    pub fn set_term_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chats_pane = None;
        self.task_pane = false;
        let pane = match self.bot_pane.clone().filter(|pane| pane.read(cx).is_term()) {
            Some(pane) => pane,
            None => {
                let pane = cx.new(|cx| AiPane::new(PaneMode::ShellPane, None, window, cx));
                crate::part::observe_shown(&pane, AiPane::shown_outside, cx).detach();
                self.bot_pane = Some(pane.clone());
                pane
            }
        };
        pane.update(cx, |pane, cx| pane.claim_shell(cx));
        cx.notify();
    }

    /// ペイン `id` にターミナルを置く。AI bot のウィンドウのチャットのペインには置かない。
    pub fn put_term_in_pane(&mut self, id: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        match self.children.get(&id).cloned() {
            Some(child) => child.update(cx, |c, cx| c.set_term_pane(window, cx)),
            None if self.bots_window => {}
            None => self.set_term_pane(window, cx),
        }
        cx.notify();
    }

    /// このペインに会話の一覧を置く。置いていた bot の会話やターミナルは手放す
    /// （答えている途中の会話は、終わるまで裏で続く）。
    pub fn set_chats_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bot_pane = None;
        self.task_pane = false;
        if self.chats_pane.is_none() {
            // 会話を開く場所を決めるのは、ペインを並べているウィンドウの画面
            let root = self.parent.clone().unwrap_or_else(|| cx.weak_entity());
            let pane = cx.new(|cx| crate::chats_pane::ChatsPane::new(root, window, cx));
            self.chats_pane = Some(pane);
        }
        cx.notify();
    }

    /// ペイン `id` に会話の一覧を置く。AI bot のウィンドウのチャットのペインには置かない。
    pub fn put_chats_in_pane(&mut self, id: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        match self.children.get(&id).cloned() {
            Some(child) => child.update(cx, |c, cx| c.set_chats_pane(window, cx)),
            None if self.bots_window => {}
            None => self.set_chats_pane(window, cx),
        }
        cx.notify();
    }

    // ---- タスクの詳細のペイン ----

    /// このペインに、タスク `id` の詳細だけを置く。置いている間は、一覧の代わりに詳細を出す。
    /// 場所は、詳細を開いていた場所（`nav`）にそろえる。左のメニューもそこを選んだ形になり、
    /// 「一覧に戻す」とその場所の一覧が出る。
    pub fn set_task_pane(
        &mut self,
        id: &str,
        nav: Nav,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bot_pane = None;
        self.chats_pane = None;
        self.go_here(nav, cx);
        self.open_panel(id, window, cx);
        self.task_pane = self.panel.as_deref() == Some(id);
        cx.notify();
    }

    /// ペイン `pane` に、タスク `id` の詳細だけを置く。AI bot のウィンドウのチャットのペインには置かない。
    pub fn put_task_in_pane(
        &mut self,
        pane: PaneId,
        id: &str,
        nav: Nav,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.children.get(&pane).cloned() {
            Some(child) => child.update(cx, |c, cx| c.set_task_pane(id, nav, window, cx)),
            None if self.bots_window => {}
            None => self.set_task_pane(id, nav, window, cx),
        }
        cx.notify();
    }

    /// 開いているタスクの詳細を、ペインに出す。`dir` があればこのペインをその向きに分け、なければ
    /// このペインにタブで重ねる。ここで開いていた詳細は閉じ、一覧に戻る。
    pub fn task_to_pane(&mut self, dir: Option<Dir>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.panel.clone() else {
            return;
        };
        self.close_panel(cx);
        let nav = self.nav.clone();
        let me = cx.entity();
        let place = move |root: &mut MainView, window: &mut Window, cx: &mut Context<MainView>| {
            // 分けるのは、詳細を開いていたペイン
            let here = root
                .children
                .iter()
                .find(|(_, child)| **child == me)
                .map_or(root.primary, |(id, _)| *id);
            root.focus_pane(here, cx);
            let pane = match dir {
                Some(dir) => root.split_pane(dir, window, cx),
                None => root.add_pane_tab(window, cx),
            };
            root.put_task_in_pane(pane, &id, nav, window, cx);
            root.focus_pane(pane, cx);
        };
        // ペインからは、ウィンドウの中身を動かす間このペインを読むので、今の処理が終わってから動かす
        match self.parent.as_ref().and_then(|p| p.upgrade()) {
            Some(root) => window.defer(cx, move |window, cx| {
                root.update(cx, |root, cx| place(root, window, cx))
            }),
            None => place(self, window, cx),
        }
    }

    /// 開いているタスクの詳細を、別のウィンドウに出す。詳細だけを置いたペインなら、ペインごと出す。
    /// ここで開いていた詳細は閉じ、一覧に戻る。
    pub fn task_to_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.panel.clone() else {
            return;
        };
        // ブラウザのページの右に並べた詳細は、新しいウィンドウに出して、並べるのをやめる
        if self.beside_browser {
            let state = WindowState {
                nav: self.own_state(cx).nav,
                panel: Some(id),
                task: true,
                ..WindowState::default()
            };
            match crate::open_main_window_anywhere(Some(state), cx) {
                Ok(()) => {
                    crate::term::shared(cx).update(cx, |terms, cx| terms.set_task_side(false, cx))
                }
                Err(error) => {
                    self.error =
                        Some(format!("タスクの詳細のウィンドウを開けませんでした: {error}").into());
                    cx.notify();
                }
            }
            return;
        }
        if self.task_pane {
            let me = cx.entity();
            let pop =
                move |root: &mut MainView, window: &mut Window, cx: &mut Context<MainView>| {
                    let here = root
                        .children
                        .iter()
                        .find(|(_, child)| **child == me)
                        .map_or(root.primary, |(id, _)| *id);
                    // ペインが 1 つだけのウィンドウは、もう詳細だけの別のウィンドウ
                    if root.layout.panes().len() > 1 {
                        root.focus_pane(here, cx);
                        root.pop_out_pane(window, cx);
                    }
                };
            // ペインからは、ペインの中身を読んで出すので、今の処理が終わってから出す
            match self.parent.as_ref().and_then(|p| p.upgrade()) {
                Some(root) => window.defer(cx, move |window, cx| {
                    root.update(cx, |root, cx| pop(root, window, cx))
                }),
                None => pop(self, window, cx),
            }
            return;
        }
        // 新しいウィンドウも、詳細を開いていた場所にそろえる
        let nav = self.own_state(cx).nav;
        self.close_panel(cx);
        let state = WindowState {
            nav,
            panel: Some(id),
            task: true,
            ..WindowState::default()
        };
        if let Err(error) = crate::open_main_window_anywhere(Some(state), cx) {
            self.error =
                Some(format!("タスクの詳細のウィンドウを開けませんでした: {error}").into());
            cx.notify();
        }
    }

    /// 詳細だけを置いたペインを閉じる。ペインが 1 つだけのウィンドウなら、ウィンドウを閉じる。
    pub fn close_task_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // ブラウザのページの右に並べた詳細は、並べるのをやめる（ブラウザはそのまま）
        if self.beside_browser {
            crate::term::shared(cx).update(cx, |terms, cx| terms.set_task_side(false, cx));
            return;
        }
        let me = cx.entity();
        // ペインからは、閉じるときにほかのペインの中身を読むので、今の処理が終わってから閉じる
        match self.parent.as_ref().and_then(|p| p.upgrade()) {
            Some(root) => window.defer(cx, move |window, cx| {
                root.update(cx, |root, cx| {
                    let here = root
                        .children
                        .iter()
                        .find(|(_, child)| **child == me)
                        .map(|(id, _)| *id);
                    if let Some(here) = here {
                        root.close_pane(here, window, cx);
                    }
                })
            }),
            None if self.layout.panes().len() > 1 => {
                let here = self.primary;
                self.close_pane(here, window, cx);
            }
            // 詳細だけを出したウィンドウは閉じる。最後のウィンドウは閉じず、一覧に戻す
            None if cx.windows().len() > 1 => window.remove_window(),
            None => {
                self.task_pane = false;
                self.close_panel(cx);
            }
        }
    }

    /// ペイン `id` に詳細だけを置いたタスクの題。
    fn pane_task(&self, id: PaneId, cx: &App) -> Option<SharedString> {
        let view = match self.children.get(&id) {
            Some(child) => child.read(cx),
            None if self.own_is_chat(id) => return None,
            None => self,
        };
        if !view.task_pane {
            return None;
        }
        Some(match &view.detail {
            Some(detail) => detail.task.title.clone().into(),
            None => "タスクの詳細".into(),
        })
    }

    /// ペイン `id` に置いたのが、会話の一覧か。
    pub fn pane_is_chats(&self, id: PaneId, cx: &App) -> bool {
        match self.children.get(&id) {
            Some(child) => child.read(cx).chats_pane.is_some(),
            None => !self.own_is_chat(id) && self.chats_pane.is_some(),
        }
    }

    /// ペイン `id` に置いた bot の会話（ターミナルのペインは除く）。
    fn pane_talk(&self, id: PaneId, cx: &App) -> Option<Entity<AiPane>> {
        let pane = match self.children.get(&id) {
            Some(child) => child.read(cx).bot_pane.clone(),
            None if self.own_is_chat(id) => None,
            None => self.bot_pane.clone(),
        }?;
        (!pane.read(cx).is_term()).then_some(pane)
    }

    /// 会話の一覧のペインで押した会話を開く。このウィンドウのペインに出ていればそこへ移り、
    /// その会話の bot がペインに出ていればそのペインで開く。どちらでもなければ、チャットで開く。
    pub fn open_listed_chat(&mut self, chat: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(root) = self.parent.as_ref().and_then(|p| p.upgrade()) {
            root.update(cx, |v, cx| v.open_listed_chat(chat, window, cx));
            return;
        }
        let shared = crate::ai::shared(cx);
        let bot = {
            // bot が決まっていない会話と、消した bot の会話は、メインの bot のもの（一覧に出す顔と同じ）
            let owner = shared
                .read(cx)
                .chats
                .iter()
                .find(|c| c.id == chat)
                .map(|c| c.bot.clone());
            owner.and_then(|bot| {
                let store = &self.db.read(cx).store;
                store.ai_bot_or_main(bot.as_deref()).map(|b| b.id).ok()
            })
        };
        // 今のペインを先に見て、なければ並びの順に探す
        let focus = self.layout.focus();
        let mut order = self.layout.panes();
        order.sort_by_key(|id| *id != focus);
        // 1. その会話を出しているペイン
        let showing = order.iter().copied().find(|&id| {
            if self.own_is_chat(id) {
                return shared.read(cx).chat_id() == chat;
            }
            self.pane_talk(id, cx)
                .is_some_and(|pane| pane.read(cx).pane_chat(cx) == chat)
        });
        if let Some(id) = showing {
            self.focus_talk(id, window, cx);
            return;
        }
        // 右のチャットで開いている会話は、右のチャットを出す（ペインでは開けない）
        if !self.bots_window && shared.read(cx).chat_id() == chat {
            self.show_chat_input(window, cx);
            return;
        }
        // 2. その会話の bot を置いているペイン（AI bot のウィンドウのチャットは、話している bot）
        let holder = bot.as_ref().and_then(|bot| {
            order.iter().copied().find(|&id| {
                if self.own_is_chat(id) {
                    return shared.read(cx).current_bot(cx).ok().map(|b| b.id).as_ref()
                        == Some(bot);
                }
                self.pane_talk(id, cx)
                    .is_some_and(|pane| pane.read(cx).pane_bot(cx).as_ref() == Some(bot))
            })
        });
        if let Some(id) = holder {
            let opened = if self.own_is_chat(id) {
                shared.update(cx, |s, cx| s.open_chat(chat, cx));
                true
            } else {
                self.pane_talk(id, cx)
                    .is_some_and(|pane| pane.update(cx, |pane, cx| pane.show_chat(chat, cx)))
            };
            // 開けなかったら（並列で動いているなど）、チャットで開く。理由はチャットに出る
            if opened {
                self.focus_talk(id, window, cx);
                return;
            }
        }
        // 3. このウィンドウのチャット
        shared.update(cx, |s, cx| s.open_chat(chat, cx));
        if self.bots_window {
            let own = self.primary;
            self.focus_talk(own, window, cx);
        } else {
            self.show_chat_input(window, cx);
        }
        cx.notify();
    }

    /// 会話の一覧のペインで押した bot と話す。左のメニューで bot を押したときと同じく、
    /// その bot がどこかのペインに出ていればそこへ移り、なければ選択中のペインかチャットで話す。
    pub fn open_listed_bot(&mut self, bot: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(root) = self.parent.as_ref().and_then(|p| p.upgrade()) {
            root.update(cx, |v, cx| v.open_listed_bot(bot, window, cx));
            return;
        }
        if !self.bots_window {
            self.open_bot_chat(bot, window, cx);
            return;
        }
        // AI bot のウィンドウは、このウィンドウの中で探し、なければウィンドウのチャットでその bot と話す
        // （会話の一覧のペインは bot を出していないので、左のメニューの行き先では行き先が決まらない）
        let shared = crate::ai::shared(cx);
        let focus = self.layout.focus();
        let mut order = self.layout.panes();
        order.sort_by_key(|id| *id != focus);
        let holder = order.into_iter().find(|&id| {
            if self.own_is_chat(id) {
                return shared
                    .read(cx)
                    .current_bot(cx)
                    .ok()
                    .map(|b| b.id)
                    .as_deref()
                    == Some(bot);
            }
            self.pane_talk(id, cx)
                .is_some_and(|pane| pane.read(cx).pane_bot(cx).as_deref() == Some(bot))
        });
        let id = match holder {
            Some(id) => id,
            None => {
                shared.update(cx, |s, cx| s.set_bot(bot, cx));
                self.primary
            }
        };
        self.focus_talk(id, window, cx);
    }

    /// 会話の一覧のペインの「bot を追加」。足した bot と、そのまま話せるようにする。
    pub fn add_listed_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(root) = self.parent.as_ref().and_then(|p| p.upgrade()) {
            root.update(cx, |v, cx| v.add_listed_bot(window, cx));
            return;
        }
        if !self.bots_window {
            // 左のメニューで、そのまま名前を書ける
            self.add_bot(window, cx);
            return;
        }
        // AI bot のウィンドウには左のメニューがないので、チャットの空の会話で名前を書く
        let Some(bot) = self.write(cx, |s| s.create_ai_bot("", "")) else {
            return;
        };
        self.reload(cx);
        crate::ai::shared(cx).update(cx, |s, cx| s.set_bot(&bot.id, cx));
        let own = self.primary;
        self.focus_talk(own, window, cx);
    }

    /// ペイン `id` に移り、その会話の入力欄にフォーカスを移す。
    fn focus_talk(&mut self, id: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_pane(id, cx);
        if let Some(pane) = self.pane_talk(id, cx) {
            pane.update(cx, |pane, cx| pane.reveal_chat(window, cx));
        }
        cx.notify();
    }

    /// ペイン `id` に置いたのが、ターミナルか。
    pub fn pane_is_term(&self, id: PaneId, cx: &App) -> bool {
        let pane = match self.children.get(&id) {
            Some(child) => child.read(cx).bot_pane.clone(),
            None => self.bot_pane.clone(),
        };
        pane.is_some_and(|pane| pane.read(cx).is_term())
    }

    /// ペイン `id` に bot を置く。
    pub fn put_bot_in_pane(
        &mut self,
        id: PaneId,
        bot: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.children.get(&id).cloned() {
            Some(child) => child.update(cx, |c, cx| c.set_bot_pane(bot, None, window, cx)),
            // AI bot のウィンドウのチャットは、話す bot を替える
            None if self.bots_window => {
                crate::ai::shared(cx).update(cx, |s, cx| s.set_bot(bot, cx))
            }
            None => self.set_bot_pane(bot, None, window, cx),
        }
        cx.notify();
    }

    /// ペイン `id` の中身を選ぶところを出す。名前を打って Tab・矢印で選び、Enter で置く。
    pub fn pick_pane_content(&mut self, id: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.layout.panes().contains(&id) {
            return;
        }
        // AI bot のウィンドウのチャットは、bot だけを選べる
        let mut all = Vec::new();
        if !self.own_is_chat(id) {
            all = vec![
                Candidate::place(Nav::Home, "ホーム", "house"),
                Candidate::place(Nav::All, "すべてのタスク", "list-todo"),
                Candidate::place(Nav::Unfiled, "未所属", "inbox"),
            ];
            all.extend(
                self.workspace_places()
                    .into_iter()
                    .map(|(nav, label, _)| Candidate::place(nav, label, "layers")),
            );
        }
        all.extend(self.bots.iter().cloned().map(Candidate::bot));
        if !self.own_is_chat(id) {
            all.push(Candidate::chats());
            all.push(Candidate::term());
        }
        let current = match self.pane_bot(id, cx) {
            Some(bot) => Target::Bot(bot.id),
            None if self.pane_is_term(id, cx) => Target::Term,
            None if self.pane_is_chats(id, cx) => Target::Chats,
            None => Target::Place(match self.children.get(&id) {
                Some(child) => child.read(cx).nav.clone(),
                None => self.nav.clone(),
            }),
        };
        let pick = cx.new(|cx| PanePick::new(all, Some(current), window, cx));
        cx.subscribe_in(
            &pick,
            window,
            move |this, _, event: &PickEvent, window, cx| {
                this.pane_pick = None;
                match event {
                    PickEvent::Picked(Target::Place(nav)) => {
                        this.focus_pane(id, cx);
                        this.go(nav.clone(), cx);
                    }
                    PickEvent::Picked(Target::Bot(bot)) => {
                        this.focus_pane(id, cx);
                        this.put_bot_in_pane(id, bot, window, cx);
                    }
                    PickEvent::Picked(Target::Term) => {
                        this.focus_pane(id, cx);
                        this.put_term_in_pane(id, window, cx);
                    }
                    PickEvent::Picked(Target::Chats) => {
                        this.focus_pane(id, cx);
                        this.put_chats_in_pane(id, window, cx);
                    }
                    PickEvent::Cancelled => {}
                }
                cx.notify();
            },
        )
        .detach();
        self.focus_pane(id, cx);
        self.pane_pick = Some((id, pick));
        cx.notify();
    }

    /// Ctrl+B のあとに押すキー。メニューの右に出す。
    fn pane_key_hint(&self, action: Action) -> Option<SharedString> {
        self.pane_keys
            .bindings()
            .into_iter()
            .find(|(_, bound, _)| *bound == action)
            .map(|(key, _, _)| format!("Ctrl+B {key}").into())
    }

    /// AI bot のウィンドウのチャットのペインを閉じる。ウィンドウのチャットは、ほかのペインの
    /// 会話を引き取って、そのペインの場所に出る。閉じたら `true`。
    fn close_window_chat(&mut self, cx: &mut Context<Self>) -> bool {
        let own = self.primary;
        if self.layout.panes().len() <= 1 {
            return false;
        }
        let shared = crate::ai::shared(cx);
        // ペインに出している会話（ターミナルのペインは会話を持たない）
        let chats: Vec<(PaneId, Option<String>, String)> = self
            .layout
            .panes()
            .into_iter()
            .filter_map(|id| {
                let pane = self.children.get(&id)?.read(cx).bot_pane.clone()?;
                let pane = pane.read(cx);
                (!pane.is_term()).then(|| (id, pane.pane_bot(cx), pane.pane_chat(cx)))
            })
            .collect();
        // 答えている途中の会話と、ほかのペインにも出している会話は、ウィンドウのチャットに移せない
        let heir = chats
            .iter()
            .find(|&(_, _, chat)| {
                !shared.read(cx).pane_chat_busy(chat, cx)
                    && chats.iter().filter(|(_, _, other)| other == chat).count() == 1
            })
            .cloned();
        let Some((heir, bot, chat)) = heir else {
            shared.update(cx, |s, cx| {
                s.set_error(
                    Some(
                        "このペインは閉じられませんでした。ほかのペインが、答えている途中か、同じ会話を 2 つ出しているか、ターミナルだけです。"
                            .into(),
                    ),
                    cx,
                );
            });
            return false;
        };
        if self
            .pane_pick
            .as_ref()
            .is_some_and(|(at, _)| *at == own || *at == heir)
        {
            self.pane_pick = None;
        }
        self.layout.close(own);
        self.children.remove(&heir);
        self.primary = heir;
        // ペインが会話を手放してから、ウィンドウのチャットで開く
        cx.defer(move |cx| {
            shared.update(cx, |s, cx| {
                if s.chats.iter().any(|c| c.id == chat) {
                    s.open_chat(&chat, cx);
                } else {
                    // まだ何も話していない会話は、その bot の新しい会話として始める
                    s.clear(cx);
                    if let Some(bot) = &bot {
                        s.set_bot(bot, cx);
                    }
                }
            });
        });
        cx.notify();
        true
    }

    /// このペインの中身が、AI bot のウィンドウのチャット。
    fn own_is_chat(&self, id: PaneId) -> bool {
        self.bots_window && !self.children.contains_key(&id)
    }

    /// 今のペインの右に新しいペインを足して、bot を置く。
    pub fn open_bot_pane(
        &mut self,
        bot: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneId {
        let id = self.layout.split(Dir::Right);
        self.new_child(id, window, cx);
        self.put_bot_in_pane(id, bot, window, cx);
        id
    }

    /// ペインに置いた bot。
    pub(crate) fn pane_bot(&self, id: PaneId, cx: &App) -> Option<malakt_core::bots::AiBot> {
        if self.own_is_chat(id) {
            return crate::ai::shared(cx).read(cx).current_bot(cx).ok();
        }
        let pane = match self.children.get(&id) {
            Some(child) => child.read(cx).bot_pane.clone(),
            None => self.bot_pane.clone(),
        }?;
        let bot = pane.read(cx).pane_bot(cx)?;
        self.bots.iter().find(|b| b.id == bot).cloned()
    }

    /// ペインを閉じる。最後の 1 つは閉じない。
    pub fn close_pane(&mut self, id: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.panes().len() <= 1 || !self.layout.panes().contains(&id) {
            return;
        }
        if self.own_is_chat(id) {
            self.close_window_chat(cx);
            return;
        }
        if self.pane_pick.as_ref().is_some_and(|(at, _)| *at == id) {
            self.pane_pick = None;
        }
        if id == self.primary {
            // ウィンドウが中身を兼ねているペインを閉じるときは、ほかのペインの中身を引き取る
            let Some(heir) = self.layout.panes().into_iter().find(|p| *p != id) else {
                return;
            };
            let state = self.pane_state(heir, cx);
            self.children.remove(&heir);
            self.layout.close(id);
            self.primary = heir;
            self.restore_own(&state, window, cx);
        } else {
            self.layout.close(id);
            self.children.remove(&id);
        }
        cx.notify();
    }

    /// ペインをこのウィンドウから外して、その中身を返す。ペインが 1 つだけなら、閉じずに中身だけ返す。
    fn detach_pane(
        &mut self,
        id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Detached> {
        // AI bot のウィンドウのチャットは、ほかのペインがあれば、会話ごと移す
        if self.own_is_chat(id) {
            let shared = crate::ai::shared(cx);
            let (bot, chat, busy) = {
                let s = shared.read(cx);
                (s.current_bot(cx).ok(), s.chat_id().to_owned(), s.busy)
            };
            let bot = bot.filter(|_| self.layout.panes().len() > 1)?;
            if busy {
                shared.update(cx, |s, cx| {
                    s.set_error(
                        Some(
                            "答えている途中の会話は、終わってから別のウィンドウに出せます。".into(),
                        ),
                        cx,
                    );
                });
                return None;
            }
            if !self.close_window_chat(cx) {
                return None;
            }
            let mut state = self.own_state(cx);
            state.bounds = None;
            state.layout = None;
            state.panes.clear();
            state.bot = Some(bot.id);
            state.bot_chat = Some(chat);
            return Some(Detached {
                state,
                keep: None,
                settle: true,
            });
        }
        let mut state = self.pane_state(id, cx);
        state.bounds = None;
        state.layout = None;
        state.panes.clear();
        // 移した先が会話を出すまで、元のペインの会話を持っておく
        // （確認を待っている会話が、どこにも出ていない会話として断られないようにする）
        let keep = match self.children.get(&id) {
            Some(child) => child.read(cx).bot_pane.clone(),
            None => self.bot_pane.clone(),
        };
        if self.layout.panes().len() > 1 {
            self.close_pane(id, window, cx);
        }
        Some(Detached {
            state,
            keep,
            settle: false,
        })
    }

    /// 今のペインを別のウィンドウに出す。ペインが 2 つ以上あれば、元のペインは閉じる。
    pub fn pop_out_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.layout.focus();
        if let Some(detached) = self.detach_pane(id, window, cx) {
            detached.deliver(cx, |state, cx| {
                if let Err(error) = crate::open_main_window_anywhere(Some(state), cx) {
                    crate::ai::shared(cx).update(cx, |s, cx| {
                        s.set_error(
                            Some(format!("ウィンドウを開けませんでした: {error}").into()),
                            cx,
                        );
                    });
                }
            });
        }
    }

    /// ウィンドウの外（画面の上の `screen`）で放したタブを動かす。ほかのウィンドウのペインの上なら
    /// そのペインのタブにし、どのウィンドウの上でもなければ、新しいウィンドウに出す。
    fn drop_tab_outside(
        &mut self,
        pane: PaneId,
        screen: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.layout.panes().len() <= 1 {
            crate::far_drag::end(cx);
            return;
        }
        // ほかのプロセスのウィンドウの上なら、外したペインをそのプロセスに渡す
        if let Some(far) = crate::far_drag::remote_at(screen, window.window_handle(), cx) {
            let carried = crate::far_drag::Carried::Tab {
                name: self.pane_title(pane, cx).to_string(),
            };
            self.focus_pane(pane, cx);
            let Some(detached) = self.detach_pane(pane, window, cx) else {
                crate::far_drag::end(cx);
                return;
            };
            crate::session::save_soon(cx);
            detached.deliver(cx, move |state, cx| {
                if !crate::far_drag::drop(far, screen, &carried, Some(state.clone()), cx) {
                    // 渡せなければ、新しいウィンドウに出す
                    if let Err(error) = crate::open_main_window_anywhere(Some(state), cx) {
                        crate::ai::shared(cx).update(cx, |s, cx| {
                            s.set_error(
                                Some(format!("ウィンドウを開けませんでした: {error}").into()),
                                cx,
                            );
                        });
                    }
                }
            });
            return;
        }
        crate::far_drag::end(cx);
        let target = crate::pane_host_at(screen, window.window_handle(), cx);
        self.focus_pane(pane, cx);
        let Some((handle, host, at)) = target else {
            self.pop_out_pane(window, cx);
            return;
        };
        let Some(detached) = self.detach_pane(pane, window, cx) else {
            return;
        };
        crate::session::save_soon(cx);
        detached.deliver(cx, move |state, cx| {
            let moved = handle.update(cx, |_, window, cx| {
                host.update(cx, |host, cx| host.adopt_tab(&state, at, window, cx));
                window.activate_window();
            });
            // 落とした先のウィンドウが閉じていたら、新しいウィンドウに出す
            if moved.is_err() {
                if let Err(error) = crate::open_main_window_anywhere(Some(state), cx) {
                    crate::ai::shared(cx).update(cx, |s, cx| {
                        s.set_error(
                            Some(format!("ウィンドウを開けませんでした: {error}").into()),
                            cx,
                        );
                    });
                }
            }
        });
    }

    /// ほかのウィンドウからドラッグされて来ているタブを、この画面の位置 `at` に見せる。
    pub(crate) fn show_tab_guest(
        &mut self,
        name: SharedString,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.tab_guest = Some((name, at, self.pane_at(at)));
        cx.notify();
    }

    /// ほかのウィンドウからドラッグされて来ていたタブを、見せるのをやめる。
    pub(crate) fn clear_tab_guest(&mut self, cx: &mut Context<Self>) {
        if self.tab_guest.take().is_some() {
            cx.notify();
        }
    }

    /// ドラッグ中のタブを、マウスの下のほかのウィンドウに見せる。`to` が `None` なら、見せるのをやめる。
    fn show_tab_drag(
        &mut self,
        to: Option<(Entity<MainView>, SharedString, Point<Pixels>)>,
        cx: &mut Context<Self>,
    ) {
        let next = to.as_ref().map(|(host, _, _)| host.downgrade());
        let old = std::mem::replace(&mut self.tab_shown, next.clone());
        if let Some(old) = old.filter(|old| Some(old) != next.as_ref()) {
            // 閉じたウィンドウには、消すものがない
            let _ = old.update(cx, |host, cx| host.clear_tab_guest(cx));
        }
        if let Some((host, name, at)) = to {
            host.update(cx, |host, cx| host.show_tab_guest(name, at, cx));
        }
    }

    /// タブをドラッグしている間、マウスを追う。ウィンドウの外へ出たら、マウスの下のウィンドウが
    /// タブの名前と落ちる先を見せる（押している間、マウスの動きは押し始めたウィンドウにだけ届く）。
    fn tab_drag_tracker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    // 閉じた画面のドラッグは、もう続かない
                    let _ = view.update(cx, |this, cx| {
                        let Some(pane) = this.tab_drag else {
                            return;
                        };
                        let inside = Bounds::new(Point::default(), window.viewport_size())
                            .contains(&event.position);
                        let screen = window.bounds().origin + event.position;
                        // ほかのプロセスのウィンドウの上なら、そのプロセスに見せてもらう
                        let far = (!inside)
                            .then(|| crate::far_drag::remote_at(screen, window.window_handle(), cx))
                            .flatten();
                        let carried = crate::far_drag::Carried::Tab {
                            name: this.pane_title(pane, cx).to_string(),
                        };
                        crate::far_drag::over(far, screen, &carried, cx);
                        let to = (!inside && far.is_none())
                            .then(|| crate::pane_host_at(screen, window.window_handle(), cx))
                            .flatten()
                            .map(|(_, host, at)| (host, this.pane_title(pane, cx), at));
                        this.show_tab_drag(to, cx);
                    });
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// ほかのウィンドウからドラッグされて来ているタブの名前と、落ちる先のペインの印。
    fn tab_guest_overlay(&self, area: Bounds<Pixels>, cx: &App) -> Option<AnyElement> {
        let (name, at, over) = self.tab_guest.clone()?;
        let theme = cx.theme();
        let rect = over.and_then(|id| {
            self.layout
                .visible()
                .into_iter()
                .find(|(pane, _)| *pane == id)
                .map(|(_, rect)| rect)
        });
        Some(
            div()
                .absolute()
                .inset_0()
                .children(rect.map(|r| {
                    div()
                        .absolute()
                        .left(area.size.width * r.x)
                        .top(area.size.height * r.y)
                        .w(area.size.width * r.w)
                        .h(area.size.height * r.h)
                        .border_2()
                        .border_color(theme.primary)
                        .bg(theme.primary.opacity(0.12))
                }))
                .child(
                    div()
                        .absolute()
                        .left(at.x - area.origin.x + px(12.))
                        .top(at.y - area.origin.y + px(12.))
                        .px_2()
                        .py_1()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.background)
                        .text_xs()
                        .text_color(theme.foreground)
                        .child(name),
                )
                .into_any_element(),
        )
    }

    /// ウィンドウの中の位置にあるペイン。
    fn pane_at(&self, at: Point<Pixels>) -> Option<PaneId> {
        let area = self.pane_area;
        if area.size.width <= px(0.) || area.size.height <= px(0.) {
            return None;
        }
        let x = f32::from(at.x - area.origin.x) / f32::from(area.size.width);
        let y = f32::from(at.y - area.origin.y) / f32::from(area.size.height);
        self.layout
            .visible()
            .into_iter()
            .find(|(_, r)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
            .map(|(id, _)| id)
    }

    /// ほかのウィンドウから来たペインを、`at` にあるペインのタブとして受け取る。
    pub fn adopt_tab(
        &mut self,
        state: &WindowState,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneId {
        if let Some(target) = self.pane_at(at) {
            self.layout.set_focus(target);
        }
        self.pane_pick = None;
        let id = self.layout.add_tab();
        let child = self.new_child(id, window, cx);
        child.update(cx, |c, cx| {
            c.reload(cx);
            c.restore_own(state, window, cx)
        });
        crate::session::save_soon(cx);
        cx.notify();
        id
    }

    /// プリセットの配置にする。足りないペインはホームで足し、余ったペインは閉じる。
    pub fn apply_pane_layout(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = Layout::decode(text) else {
            self.error = Some("この配置は読めませんでした。".into());
            cx.notify();
            return;
        };
        // 今あるペインを、左上から順に新しい配置の場所へ入れる
        let old = self.layout.panes();
        let slots = target.panes();
        let states: Vec<WindowState> = old.iter().map(|id| self.pane_state(*id, cx)).collect();
        let focus_at = old
            .iter()
            .position(|id| *id == self.layout.focus())
            .unwrap_or(0);
        self.children.clear();
        self.layout = target;
        self.primary = slots[0];
        for (at, slot) in slots.iter().enumerate() {
            match (at, states.get(at)) {
                // AI bot のウィンドウの 1 つ目は、いつもそのウィンドウのチャット
                (0, Some(_)) if self.bots_window => {}
                (0, Some(state)) => self.restore_own(state, window, cx),
                (_, Some(state)) => {
                    let child = self.new_child(*slot, window, cx);
                    child.update(cx, |c, cx| c.restore_own(state, window, cx));
                }
                (_, None) => {
                    let child = self.new_child(*slot, window, cx);
                    match self
                        .bots_window
                        .then(|| self.pane_bot(slots[0], cx))
                        .flatten()
                    {
                        Some(bot) => self.put_bot_in_pane(*slot, &bot.id, window, cx),
                        None => child.update(cx, |c, cx| c.reload(cx)),
                    }
                }
            }
        }
        self.layout.set_focus(slots[focus_at.min(slots.len() - 1)]);
        self.pane_overlay = None;
        cx.notify();
    }

    /// ペイン `id` の bot の入力欄にフォーカスを移す。AI bot のウィンドウのチャットのペインは、
    /// そのウィンドウのチャット `chat` の入力欄。
    pub(crate) fn focus_pane_input(
        &mut self,
        id: PaneId,
        chat: Option<&Entity<AiPane>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.own_is_chat(id) {
            if let Some(chat) = chat {
                chat.update(cx, |c, cx| c.focus_input(window, cx));
            }
            return;
        }
        let pane = match self.children.get(&id) {
            Some(child) => child.read(cx).bot_pane.clone(),
            None => self.bot_pane.clone(),
        };
        if let Some(pane) = pane.filter(|p| !p.read(cx).is_term()) {
            pane.update(cx, |p, cx| p.focus_input(window, cx));
        }
    }

    pub fn focus_pane(&mut self, id: PaneId, cx: &mut Context<Self>) {
        if self.layout.focus() != id {
            self.layout.set_focus(id);
            cx.notify();
        }
    }

    /// ペインの操作を 1 つ行う。
    pub fn pane_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Split(dir) => {
                // 分けたペインは、中身を選ぶところから始まる。Esc でやめると、そのまま使える
                let id = self.split_pane(dir, window, cx);
                self.pick_pane_content(id, window, cx);
            }
            Action::Focus(dir) => self.layout.focus_dir(dir),
            Action::FocusNext => self.layout.focus_step(1),
            Action::FocusPrev => self.layout.focus_step(-1),
            Action::Swap(dir) => self.layout.swap_dir(dir),
            Action::Zoom => self.layout.toggle_zoom(),
            Action::Close => self.close_pane(self.layout.focus(), window, cx),
            Action::Duplicate => {
                self.duplicate_pane(window, cx);
            }
            Action::Tab => {
                // 足したタブも、中身を選ぶところから始まる
                let id = self.add_pane_tab(window, cx);
                self.pick_pane_content(id, window, cx);
            }
            Action::TabNext => self.layout.tab_step(1),
            Action::TabPrev => self.layout.tab_step(-1),
            Action::ResizeMode => self.pane_resize = self.layout.panes().len() > 1,
            Action::Even => self.layout.even_all(),
            Action::Presets => {
                self.pane_preset_naming = None;
                self.pane_overlay = (self.pane_overlay != Some(PaneOverlay::Presets))
                    .then_some(PaneOverlay::Presets)
            }
            Action::PopOut => self.pop_out_pane(window, cx),
            // AI bot のウィンドウでは、そのウィンドウの一覧を開く
            Action::Help if self.bots_window => {
                if crate::keys_help::is_open(window, cx) {
                    crate::keys_help::toggle(window, cx)
                } else {
                    crate::keys_help::open_with(Some(self.pane_keys), window, cx)
                }
            }
            Action::Help => self.toggle_keys(window, cx),
        }
        cx.notify();
    }

    /// Ctrl+B のあと、またはリサイズモードの間のキー。受けたら `true`。
    pub fn pane_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let shift = keystroke.modifiers.shift;
        let key = match keystroke.key.as_str() {
            "left" => "←".to_owned(),
            "right" => "→".to_owned(),
            "up" => "↑".to_owned(),
            "down" => "↓".to_owned(),
            "tab" => "Tab".to_owned(),
            // 打った文字（Shift を押した記号や大文字）があれば、それで見る
            other => match keystroke.key_char.as_deref() {
                Some(typed) if !typed.trim().is_empty() => typed.to_owned(),
                // 打った文字が来ないときは、US 配列の Shift の記号で読む
                _ if shift => match other {
                    "/" => "?".to_owned(),
                    "5" => "%".to_owned(),
                    "'" => "\"".to_owned(),
                    "1" => "!".to_owned(),
                    "[" => "{".to_owned(),
                    "]" => "}".to_owned(),
                    _ => other.to_uppercase(),
                },
                _ => other.to_owned(),
            },
        };
        if self.pane_prefix {
            self.pane_prefix = false;
            if let Some(action) = self.pane_keys.action(&key, shift) {
                self.pane_action(action, window, cx);
            }
            cx.notify();
            return true;
        }
        if self.pane_resize {
            if let Some((horizontal, px)) = resize_step(&key, shift) {
                let size = self.pane_area.size;
                let whole = f32::from(if horizontal { size.width } else { size.height });
                if whole > 0. {
                    self.layout.grow(horizontal, px * crate::UI_SCALE / whole);
                }
            } else if matches!(keystroke.key.as_str(), "escape" | "enter") {
                self.pane_resize = false;
            }
            cx.notify();
            return true;
        }
        false
    }

    /// ペインの境界のドラッグ。
    pub fn drag_pane_border(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = &self.border_drag else {
            return;
        };
        let area = self.pane_area;
        if area.size.width <= px(0.) || area.size.height <= px(0.) {
            return;
        }
        let ratio = if drag.horizontal {
            (f32::from(at.x - area.origin.x) / f32::from(area.size.width) - drag.within.x)
                / drag.within.w
        } else {
            (f32::from(at.y - area.origin.y) / f32::from(area.size.height) - drag.within.y)
                / drag.within.h
        };
        let path = drag.path.clone();
        self.layout.set_ratio(&path, ratio);
        cx.notify();
    }

    /// ワークスペースを、左のメニューと同じ順に、上の段の名前を付けて並べる（ペインの名前のメニュー用）。
    fn workspace_places(&self) -> Vec<(Nav, SharedString, Option<&'static str>)> {
        fn walk(
            all: &[malakt_core::model::Workspace],
            parent: Option<&str>,
            path: &str,
            out: &mut Vec<(Nav, SharedString, Option<&'static str>)>,
        ) {
            for ws in all.iter().filter(|w| w.parent_id.as_deref() == parent) {
                let label = if path.is_empty() {
                    ws.name.clone()
                } else {
                    format!("{path} / {}", ws.name)
                };
                out.push((Nav::Workspace(ws.id.clone()), label.clone().into(), None));
                walk(all, Some(&ws.id), &label, out);
            }
        }
        let mut out = Vec::new();
        walk(&self.workspaces, None, "", &mut out);
        out
    }

    /// ドラッグしたタブを、`target` のタブの前（`after` ならうしろ）に入れる。
    pub fn drop_tab(
        &mut self,
        drag: &TabDrag,
        target: PaneId,
        after: bool,
        cx: &mut Context<Self>,
    ) {
        self.tab_drag = None;
        self.show_tab_drag(None, cx);
        // ほかのウィンドウのタブは、ここには入れない
        if drag.view == cx.entity_id() && self.layout.move_tab(drag.pane, target, after) {
            if self
                .pane_pick
                .as_ref()
                .is_some_and(|(at, _)| !self.layout.panes().contains(at))
            {
                self.pane_pick = None;
            }
            crate::session::save_soon(cx);
        }
        cx.notify();
    }

    /// タブの名前の左に出すアイコン。bot は顔、ターミナルと場所はそれぞれのアイコン。
    fn pane_icon(&self, id: PaneId, cx: &App) -> AnyElement {
        if let Some(bot) = self.pane_bot(id, cx) {
            return crate::bot_look::face(("pane-bot-face", id as usize), &bot, px(16.), false, cx);
        }
        let icon = if self.pane_is_term(id, cx) {
            "terminal"
        } else if self.pane_is_chats(id, cx) {
            "message-square"
        } else if self.pane_task(id, cx).is_some() {
            "circle-check"
        } else {
            let nav = match self.children.get(&id) {
                Some(child) => child.read(cx).nav.clone(),
                None => self.nav.clone(),
            };
            match nav {
                Nav::Home => "house",
                Nav::All => "list-todo",
                Nav::Unfiled => "inbox",
                Nav::Workspace(_) => "layers",
            }
        };
        app_icon(icon).size_3p5().flex_none().into_any_element()
    }

    fn pane_title(&self, id: PaneId, cx: &App) -> SharedString {
        if let Some(bot) = self.pane_bot(id, cx) {
            return bot.name.into();
        }
        if self.pane_is_term(id, cx) {
            return "ターミナル".into();
        }
        if self.pane_is_chats(id, cx) {
            return "会話の一覧".into();
        }
        if let Some(title) = self.pane_task(id, cx) {
            return title;
        }
        let title = |view: &MainView| -> SharedString {
            match &view.nav {
                Nav::Home => "ホーム".into(),
                Nav::All => "すべてのタスク".into(),
                Nav::Unfiled => "未所属のタスク".into(),
                Nav::Workspace(_) => view.list_title(),
            }
        };
        match self.children.get(&id) {
            Some(child) => title(child.read(cx)),
            None => title(self),
        }
    }

    /// タスクの画面を、ペインの配置どおりに並べる。`own` はこのウィンドウが兼ねているペインの中身。
    pub(crate) fn render_panes(
        &mut self,
        own: AnyElement,
        area: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.pane_area = area;
        let theme = cx.theme().clone();
        let visible = self.layout.visible();
        // 中身を選んでいるペインには、選ぶところを出す
        let picking = self.pane_pick.clone();
        if self.layout.panes().len() == 1 {
            let own = match &picking {
                Some((_, pick)) => pick.clone().into_any_element(),
                None => own,
            };
            return div()
                .absolute()
                .inset_0()
                .child(own)
                .children(self.tab_guest_overlay(area, cx))
                .into_any_element();
        }
        let focus = self.layout.focus();
        let zoomed = self.layout.zoomed();
        // パネルを浮かせているときは、ペインごとに角丸のカードを置き、すき間を空ける。
        // そうでないときは、ペインの間に細い線だけを引く
        let floating = crate::theme::floating(cx);
        let gap = crate::render::FLOAT_GAP;
        let half = gap / 2.;
        let bar_height = px(BAR) * crate::UI_SCALE;
        let mut own = Some(own);
        let mut root = div()
            .id("panes")
            .absolute()
            .inset_0()
            // タブをウィンドウの外で放すと、そのタブを別のウィンドウに出す
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    let Some(pane) = this.tab_drag.take() else {
                        return;
                    };
                    this.show_tab_drag(None, cx);
                    let inside = Bounds::new(Point::default(), window.viewport_size())
                        .contains(&event.position);
                    if inside {
                        crate::far_drag::end(cx);
                    }
                    if !inside {
                        let screen = window.bounds().origin + event.position;
                        this.drop_tab_outside(pane, screen, window, cx);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.tab_drag.take().is_some() {
                        this.show_tab_drag(None, cx);
                        crate::far_drag::end(cx);
                        cx.notify();
                    }
                }),
            )
            .children(self.tab_drag.is_some().then(|| self.tab_drag_tracker(cx)))
            .when(!floating, |d| d.bg(theme.border));
        for (id, rect) in visible {
            // 右端と下端のペインは、ウィンドウの縁との間を、ほかのパネルと同じすき間にする
            let right = if rect.x + rect.w >= 0.999 { gap } else { half };
            let bottom = if rect.y + rect.h >= 0.999 { gap } else { half };
            // 中身を置く場所。浮かせているときは、1 つだけのときと同じ並びになるように、
            // カードのまわりのすき間の分だけ外に広げる（詳細はカードの縁に合わせて止まる）
            let (inset_right, inset_bottom, top) = if floating {
                (right - gap, bottom - gap, bar_height + px(1.))
            } else {
                (px(0.), px(0.), bar_height)
            };
            let bounds = Bounds::new(
                point(
                    area.origin.x + area.size.width * rect.x,
                    area.origin.y + area.size.height * rect.y + top,
                ),
                size(
                    area.size.width * rect.w - inset_right,
                    (area.size.height * rect.h - top - inset_bottom).max(px(0.)),
                ),
            );
            // タブの名前が読める幅を先に取り、残りにボタンを出す。足りなければ、分割と bot、
            // 次に拡大・別ウィンドウ・閉じるを出さず（右クリックのメニューにある）、
            // それでも足りなければ、今のタブのほかはアイコンだけにする
            let room = f32::from(area.size.width) * rect.w / crate::UI_SCALE - TAB_ROW_EDGE;
            let count = self.layout.tabs(id).len().max(1) as f32;
            let narrow = room < count * TAB_READABLE;
            let wanted = if narrow {
                TAB_READABLE + (count - 1.) * TAB_BRIEF
            } else {
                count * TAB_READABLE
            };
            let tools = if room - 2. * TOOL_GROUP >= wanted {
                2
            } else if room - TOOL_GROUP >= wanted {
                1
            } else {
                0
            };
            let bot = self.pane_bot(id, cx);
            // bot を置くメニュー。選んだ bot との会話を、このペインに出す
            let bots = self.bots.clone();
            let main = self.main_bot.clone();
            let view = cx.entity().downgrade();
            let content = match self.children.get(&id) {
                Some(child) => {
                    child.update(cx, |c, _| c.pane_bounds = Some(bounds));
                    child.clone().into_any_element()
                }
                None => own.take().unwrap_or_else(|| div().into_any_element()),
            };
            let content = match &picking {
                Some((at, pick)) if *at == id => pick.clone().into_any_element(),
                _ => content,
            };
            let on = id == focus;
            // 名前を押すと、このペインに出す画面を選ぶメニューが開く
            let title = {
                let view = cx.entity().downgrade();
                let shown = match self.children.get(&id) {
                    Some(child) => child.read(cx).nav.clone(),
                    None => self.nav.clone(),
                };
                // bot を置いているペインでは、どれにも印を付けない。選ぶと、タスクの画面に戻る
                let on_term = self.pane_is_term(id, cx);
                let on_tasks = bot.is_none() && !on_term;
                let term_here = !self.own_is_chat(id);
                // AI bot のウィンドウのチャットは、bot だけを選べる
                let mut places = Vec::new();
                if !self.own_is_chat(id) {
                    places = vec![
                        (Nav::Home, SharedString::from("ホーム"), Some("house")),
                        (Nav::All, "すべてのタスク".into(), Some("list-todo")),
                        (Nav::Unfiled, "未所属".into(), Some("inbox")),
                    ];
                    places.extend(self.workspace_places());
                }
                // 場所のあとに bot を並べる。選ぶと、このペインにその bot との会話が出る
                let bots = self.bots.clone();
                let main = self.main_bot.clone();
                let on_bot = bot.as_ref().map(|b| b.id.clone());
                button(("pane-title", id as usize))
                    .ghost()
                    .xsmall()
                    .icon(app_icon("chevron-down"))
                    .tooltip("中身")
                    .pop_menu(move |mut menu, _, _| {
                        for (n, (nav, label, icon)) in places.iter().cloned().enumerate() {
                            // 3 つの決まった場所のあとに、ワークスペースを並べる
                            if n == 3 {
                                menu = menu.separator();
                            }
                            let view = view.clone();
                            let item = PopupMenuItem::new(label)
                                .checked(on_tasks && nav == shown)
                                .on_click(move |_, _, cx| {
                                    // ウィンドウを閉じたあとなら、反映する先がない
                                    let _ = view.update(cx, |this, cx| {
                                        this.focus_pane(id, cx);
                                        this.go(nav.clone(), cx);
                                    });
                                });
                            menu = menu.item(match icon {
                                Some(icon) => item.icon(app_icon(icon)),
                                None => item,
                            });
                        }
                        if !places.is_empty() && !bots.is_empty() {
                            menu = menu.separator();
                        }
                        for (ix, bot) in bots.iter().enumerate() {
                            let (view, look, pick) = (view.clone(), bot.clone(), bot.id.clone());
                            let is_main = main.as_ref() == Some(&bot.id);
                            menu = menu.item(
                                PopupMenuItem::element(move |_, cx| {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(crate::bot_look::face(
                                            ("pane-title-bot-face", ix),
                                            &look,
                                            px(20.),
                                            false,
                                            cx,
                                        ))
                                        .child(look.name.clone())
                                        // メインの bot には星を付ける
                                        .when(is_main, |d| d.child(crate::bot_look::main_star()))
                                })
                                .checked(on_bot.as_deref() == Some(bot.id.as_str()))
                                .on_click(move |_, window, cx| {
                                    // ウィンドウを閉じたあとなら、置く先がない
                                    let _ = view.update(cx, |this, cx| {
                                        this.focus_pane(id, cx);
                                        this.put_bot_in_pane(id, &pick, window, cx);
                                    });
                                }),
                            );
                        }
                        if term_here {
                            let view = view.clone();
                            menu = menu.separator().item(
                                PopupMenuItem::new("ターミナル")
                                    .icon(app_icon("terminal"))
                                    .checked(on_term)
                                    .on_click(move |_, window, cx| {
                                        // ウィンドウを閉じたあとなら、置く先がない
                                        let _ = view.update(cx, |this, cx| {
                                            this.focus_pane(id, cx);
                                            this.put_term_in_pane(id, window, cx);
                                        });
                                    }),
                            );
                        }
                        menu
                    })
            };
            let button = |name: &'static str, icon: &'static str, label: &'static str| {
                button((name, id as usize))
                    .icon(app_icon(icon))
                    .ghost()
                    .xsmall()
                    .tooltip(label)
            };
            // 今のペインは、バーの地をうっすら色づけ、名前を濃くする
            let bar = div()
                .id(("pane-bar", id as usize))
                .flex()
                .flex_row()
                .items_center()
                .flex_none()
                .h(bar_height)
                .px_2()
                .gap_1()
                .text_xs()
                .border_b_1()
                .border_color(theme.border.opacity(if floating { 0.6 } else { 1. }))
                .when(on, |d| d.bg(theme.primary.opacity(0.15)))
                .when(!on, |d| {
                    d.when(!floating, |d| d.bg(theme.muted.opacity(0.5)))
                        .text_color(theme.muted_foreground)
                })
                .when(floating, |d| {
                    // カードの角丸と枠の内側に収める
                    d.absolute()
                        .top(half + px(1.))
                        .left(half + px(1.))
                        .right(right + px(1.))
                        .rounded_t(px(15.))
                })
                .child({
                    // ブラウザのタブのように、同じ場所のペインをタブで並べる。
                    // 今のタブは地を明るくし、名前を押すと中身を選ぶメニューが開く
                    let mut row = div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .items_end()
                        .gap_1();
                    let tabs = self.layout.tabs(id);
                    let tabs = if tabs.is_empty() { vec![id] } else { tabs };
                    let closable = self.layout.panes().len() > 1;
                    // タブが 1 つだけのときは、タブの形にせず、名前だけをバーに出す
                    let single = tabs.len() == 1;
                    let mut title = Some(title);
                    let mut last_shown = None;
                    for tab in tabs {
                        let shown = tab == id;
                        // 並んだ今でないタブの間には、ブラウザのタブのように細い区切りを入れる
                        if last_shown == Some(false) && !shown {
                            row = row.child(
                                div()
                                    .flex_none()
                                    .self_center()
                                    .w(px(1.))
                                    .h(px(14.))
                                    .bg(theme.border),
                            );
                        }
                        last_shown = Some(shown);
                        // 名前の右の、中身を選ぶメニューのボタンは、今のタブにだけ付ける。
                        // 名前はボタンにしない（つかんでドラッグできるようにする）
                        // 狭いペインでは、メニューのボタンも出さない（右クリックの「中身を変える…」にある）
                        let menu = (shown && !narrow).then(|| title.take()).flatten();
                        let brief = narrow && !shown;
                        let name = div()
                            .min_w_0()
                            .truncate()
                            .px_1()
                            .child(self.pane_title(tab, cx));
                        row = row.child(
                            div()
                                .id(("pane-tab", tab as usize))
                                .flex()
                                .flex_row()
                                .items_center()
                                .max_w(px(220.))
                                // 狭いペインでは、今のタブだけ名前を出し、ほかのタブはアイコンだけにする
                                .when(brief, |d| {
                                    let tip = self.pane_title(tab, cx);
                                    d.flex_none().tooltip(move |window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                            .build(window, cx)
                                    })
                                })
                                // 入り切らないときは、今でないタブから縮める（今のタブの名前と × を重ねない）
                                .when(!brief, |d| {
                                    d.flex_shrink(if shown { 0. } else { 1. }).min_w(px(64.))
                                })
                                .when(single, |d| d.h_full().pl_1().pr_1().gap_1())
                                .when(!single, |d| {
                                    d.h(bar_height - px(4.))
                                        .pl_2()
                                        .pr_1()
                                        .gap_1()
                                        .rounded_t(px(7.))
                                        .border_t_1()
                                        .border_l_1()
                                        .border_r_1()
                                })
                                .when(shown && single, |d| d.text_color(theme.foreground))
                                .when(shown && !single, |d| {
                                    d.bg(theme.background)
                                        .border_color(theme.border)
                                        .text_color(theme.foreground)
                                })
                                .when(!shown, |d| {
                                    d.border_color(gpui_kit::transparent_black())
                                        .text_color(theme.muted_foreground)
                                        .cursor_pointer()
                                        .lit(theme.foreground.opacity(0.06), cx)
                                })
                                .child(self.pane_icon(tab, cx))
                                .when(!brief, |d| {
                                    d.child(div().flex_1().min_w_0().flex().flex_row().child(name))
                                })
                                .children(menu)
                                .when(closable && !brief, |d| {
                                    d.child(
                                        crate::press::button(("pane-tab-close", tab as usize))
                                            .icon(app_icon("x"))
                                            .ghost()
                                            .xsmall()
                                            .tooltip("タブを閉じる")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.close_pane(tab, window, cx)
                                            })),
                                    )
                                })
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.focus_pane(tab, cx)),
                                )
                                // ホイールクリックで閉じる（シェルのタブと同じ。狭くて × がないタブも閉じられる）
                                .when(closable, |d| {
                                    d.on_mouse_up(
                                        MouseButton::Middle,
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.close_pane(tab, window, cx)
                                        }),
                                    )
                                })
                                // タブはドラッグで動かせる。ほかのタブに落とすとその場所へ、
                                // ほかのペインに落とすとそのペインのタブになり、ウィンドウの外で放すと別のウィンドウに出る
                                .on_drag(
                                    TabDrag {
                                        pane: tab,
                                        view: cx.entity_id(),
                                        name: self.pane_title(tab, cx),
                                    },
                                    {
                                        let view = cx.entity().downgrade();
                                        move |drag: &TabDrag, _, _, cx| {
                                            // ウィンドウを閉じたあとなら、覚える先がない
                                            let _ = view.update(cx, |this, cx| {
                                                this.tab_drag = Some(drag.pane);
                                                cx.notify();
                                            });
                                            // ほかのプロセスのウィンドウにも落とせるよう、位置を聞いておく
                                            crate::far_drag::begin(cx);
                                            let name = drag.name.clone();
                                            cx.new(|_| TabChip(name))
                                        }
                                    },
                                )
                                .drag_over::<TabDrag>(move |style, _, _, cx| {
                                    style.bg(cx.theme().primary.opacity(0.25))
                                })
                                .on_drop(cx.listener(move |this, drag: &TabDrag, _, cx| {
                                    // 左から右へ動かすときは、落としたタブのうしろに入れる
                                    let tabs = this.layout.tabs(tab);
                                    let at = |id| tabs.iter().position(|p| *p == id);
                                    let after = matches!(
                                        (at(drag.pane), at(tab)),
                                        (Some(from), Some(to)) if from < to
                                    );
                                    this.drop_tab(drag, tab, after, cx)
                                }))
                                .test_support(),
                        );
                    }
                    row.child(
                        div()
                            .flex_none()
                            .h(bar_height - px(4.))
                            .flex()
                            .items_center()
                            .child(
                                crate::press::button(("pane-tab-add", id as usize))
                                    .icon(app_icon("plus"))
                                    .ghost()
                                    .xsmall()
                                    .tooltip("タブを追加")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.focus_pane(id, cx);
                                        this.pane_action(Action::Tab, window, cx)
                                    })),
                            ),
                    )
                })
                // タブの並びと、ペインを操作するボタンの間を分ける
                .when(tools >= 1, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .w(px(1.))
                            .h(px(16.))
                            .mx_1()
                            .bg(theme.border),
                    )
                })
                .when(tools >= 2, |d| {
                    d.child(
                        button("pane-bot", "bot", "AI bot").pop_menu(move |mut menu, _, _| {
                            for (ix, bot) in bots.iter().enumerate() {
                                let (view, look, pick) =
                                    (view.clone(), bot.clone(), bot.id.clone());
                                let is_main = main.as_ref() == Some(&bot.id);
                                menu = menu.item(
                                    PopupMenuItem::element(move |_, cx| {
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(crate::bot_look::face(
                                                ("pane-bot-menu-face", ix),
                                                &look,
                                                px(20.),
                                                false,
                                                cx,
                                            ))
                                            .child(look.name.clone())
                                            // メインの bot には星を付ける
                                            .when(is_main, |d| {
                                                d.child(crate::bot_look::main_star())
                                            })
                                    })
                                    .on_click(
                                        move |_, window, cx| {
                                            // ウィンドウを閉じたあとなら、置く先がない
                                            let _ = view.update(cx, |this, cx| {
                                                this.focus_pane(id, cx);
                                                this.put_bot_in_pane(id, &pick, window, cx);
                                            });
                                        },
                                    ),
                                );
                            }
                            menu
                        }),
                    )
                    .child(feel::gloss(
                        button("pane-split-right", "columns-2", "右に分割").on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.focus_pane(id, cx);
                                this.pane_action(Action::Split(Dir::Right), window, cx)
                            },
                        )),
                    ))
                    .child(feel::gloss(
                        button("pane-split-down", "rows-2", "下に分割").on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.focus_pane(id, cx);
                                this.pane_action(Action::Split(Dir::Down), window, cx)
                            },
                        )),
                    ))
                })
                .when(tools >= 1, |d| {
                    d.child(feel::gloss(
                        button(
                            "pane-zoom",
                            if zoomed { "minimize-2" } else { "maximize-2" },
                            if zoomed {
                                "元の大きさに戻す"
                            } else {
                                "拡大表示"
                            },
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.focus_pane(id, cx);
                                this.pane_action(Action::Zoom, window, cx)
                            },
                        )),
                    ))
                    .child(feel::gloss(
                        button("pane-pop-out", "picture-in-picture-2", "別ウィンドウ").on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.focus_pane(id, cx);
                                this.pane_action(Action::PopOut, window, cx)
                            }),
                        ),
                    ))
                    .child(feel::gloss(
                        button("pane-close", "x", "ペインを閉じる").on_click(
                            cx.listener(move |this, _, window, cx| this.close_pane(id, window, cx)),
                        ),
                    ))
                })
                .test_support();
            // 右クリックで、ペインのメニューが開く。Ctrl+B のキーを右に添える
            let bar = {
                let view = cx.entity().downgrade();
                let hint = |action| self.pane_key_hint(action);
                let close_key = if cfg!(target_os = "macos") {
                    "⌘X"
                } else {
                    "Ctrl+X"
                };
                // (名前, 右に添えるキー, 赤く出す, すること)
                let mut rows: Vec<(&'static str, Option<SharedString>, bool, PaneMenu)> = vec![
                    (
                        "右に分割",
                        hint(Action::Split(Dir::Right)),
                        false,
                        PaneMenu::Do(Action::Split(Dir::Right)),
                    ),
                    (
                        "下に分割",
                        hint(Action::Split(Dir::Down)),
                        false,
                        PaneMenu::Do(Action::Split(Dir::Down)),
                    ),
                    (
                        "複製（右に）",
                        hint(Action::Duplicate),
                        false,
                        PaneMenu::Do(Action::Duplicate),
                    ),
                    (
                        "タブを追加",
                        hint(Action::Tab),
                        false,
                        PaneMenu::Do(Action::Tab),
                    ),
                    ("中身を変える…", None, false, PaneMenu::Replace),
                    (
                        if zoomed {
                            "拡大表示をやめる"
                        } else {
                            "拡大表示"
                        },
                        hint(Action::Zoom),
                        false,
                        PaneMenu::Do(Action::Zoom),
                    ),
                    (
                        "幅を均等にする",
                        hint(Action::Even),
                        false,
                        PaneMenu::Do(Action::Even),
                    ),
                ];
                rows.push((
                    "別のウィンドウに出す",
                    hint(Action::PopOut),
                    false,
                    PaneMenu::Do(Action::PopOut),
                ));
                rows.push(("閉じる", Some(close_key.into()), true, PaneMenu::Close));
                let help = hint(Action::Help);
                bar.right_menu(move |mut menu, window, cx| {
                    let row = |name: &'static str,
                               key: Option<SharedString>,
                               danger: bool,
                               what: PaneMenu| {
                        let view = view.clone();
                        PopupMenuItem::element(move |_, cx| {
                            let theme = cx.theme();
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .w_full()
                                .gap_6()
                                .child(
                                    div()
                                        .flex_1()
                                        .when(danger, |d| d.text_color(theme.danger))
                                        .child(name),
                                )
                                .children(key.clone().map(|key| {
                                    div()
                                        .flex_none()
                                        .text_xs()
                                        .font_family(theme.mono_font_family.clone())
                                        .text_color(theme.muted_foreground)
                                        .child(key)
                                }))
                        })
                        .on_click(move |_, window, cx| {
                            // ウィンドウを閉じたあとなら、反映する先がない
                            let _ = view.update(cx, |this, cx| {
                                this.focus_pane(id, cx);
                                match what {
                                    PaneMenu::Do(action) => this.pane_action(action, window, cx),
                                    PaneMenu::Replace => this.pick_pane_content(id, window, cx),
                                    PaneMenu::Close => this.close_pane(id, window, cx),
                                    PaneMenu::OnTop => crate::on_top::toggle(window, cx),
                                }
                            });
                        })
                    };
                    for (name, key, danger, what) in rows.iter().cloned() {
                        menu = menu.item(row(name, key, danger, what));
                    }
                    let on_top = if crate::on_top::is_on(window, cx) {
                        "最前面に表示をやめる"
                    } else {
                        "常に最前面に表示"
                    };
                    menu.item(row(on_top, None, false, PaneMenu::OnTop))
                        .item(row(
                            "キー操作の一覧",
                            help.clone(),
                            false,
                            PaneMenu::Do(Action::Help),
                        ))
                })
            };
            let body = if floating {
                div()
                    .size_full()
                    .relative()
                    .child(crate::render::floating_card(
                        crate::render::page_fill(&theme, cx),
                        [half, right, bottom, half],
                        cx,
                    ))
                    .child(bar)
                    .child(
                        div()
                            .absolute()
                            .top(top)
                            .left_0()
                            .right(inset_right)
                            .bottom(inset_bottom)
                            .child(content),
                    )
            } else {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    // AI bot のウィンドウでは、ウィンドウがもう地を塗っている
                    .when(!self.bots_window, |d| d.bg(theme.background))
                    .overflow_hidden()
                    .child(bar)
                    .child(div().flex_1().min_h_0().relative().child(content))
            };
            root = root.child(
                div()
                    .id(("pane", id as usize))
                    // ほかのペインのタブを落とすと、このペインのタブになる
                    .drag_over::<TabDrag>(move |style, _, _, cx| {
                        style.bg(cx.theme().primary.opacity(0.12))
                    })
                    .on_drop(cx.listener(move |this, drag: &TabDrag, _, cx| {
                        let last = this.layout.tabs(id).last().copied().unwrap_or(id);
                        this.drop_tab(drag, last, true, cx)
                    }))
                    .absolute()
                    .left(relative(rect.x))
                    .top(relative(rect.y))
                    .w(relative(rect.w))
                    .h(relative(rect.h))
                    // ペインの間にだけ線を引く
                    .when(!floating && rect.x > 0.001, |d| d.pl(px(1.)))
                    .when(!floating && rect.y > 0.001, |d| d.pt(px(1.)))
                    // どこを押しても、そのペインが今のペインになる
                    .capture_any_mouse_down(cx.listener(
                        move |this, event: &MouseDownEvent, _, cx| {
                            // 境界をつかんだときは、今のペインを変えない
                            let grip = px(GRIP) / 2.;
                            let inner = Bounds::new(
                                point(
                                    area.origin.x + area.size.width * rect.x + grip,
                                    area.origin.y + area.size.height * rect.y + grip,
                                ),
                                size(
                                    area.size.width * rect.w - grip * 2.,
                                    area.size.height * rect.h - grip * 2.,
                                ),
                            );
                            if inner.contains(&event.position) {
                                this.focus_pane(id, cx);
                            }
                        },
                    ))
                    .child(body)
                    .test_support(),
            );
        }
        // 境界はドラッグで動かせる
        for (n, (path, horizontal, within, ratio)) in self.layout.borders().into_iter().enumerate()
        {
            let grip = px(GRIP);
            let handle = div()
                .id(("pane-border", n))
                .absolute()
                .when(horizontal, |d| {
                    d.left(relative(within.x + within.w * ratio))
                        .ml(-grip / 2.)
                        .w(grip)
                        .top(relative(within.y))
                        .h(relative(within.h))
                        .cursor_col_resize()
                })
                .when(!horizontal, |d| {
                    d.top(relative(within.y + within.h * ratio))
                        .mt(-grip / 2.)
                        .h(grip)
                        .left(relative(within.x))
                        .w(relative(within.w))
                        .cursor_row_resize()
                })
                .lit(theme.primary.opacity(0.5), cx)
                .on_mouse_down(MouseButton::Left, {
                    let path = path.clone();
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        // ダブルクリックで、この境界と同じ向きに並ぶペインを同じ幅に戻す
                        if event.click_count >= 2 {
                            this.border_drag = None;
                            this.layout.even_out(&path);
                        } else {
                            this.border_drag = Some(BorderDrag {
                                path: path.clone(),
                                horizontal,
                                within,
                            });
                        }
                        cx.notify();
                    })
                })
                // Shift+右クリックでも、同じ幅に戻す
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        if event.modifiers.shift {
                            cx.stop_propagation();
                            this.layout.even_out(&path);
                            cx.notify();
                        }
                    }),
                )
                .test_support();
            root = root.child(handle);
        }
        root.children(self.tab_guest_overlay(area, cx))
            .into_any_element()
    }

    /// キーの一覧か、配置のプリセットのダイアログ。
    pub(crate) fn pane_overlay_dialog(
        &self,
        overlay: PaneOverlay,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div().flex().flex_col().gap_1();
        if overlay == PaneOverlay::Help {
            // 検索の欄と、まとまりごとのキー。入りきらない分はスクロールする
            let (width, height) = crate::keys_help::size();
            let help = self.keys_help.clone().map(|help| help.into_any_element());
            let body = body.flex_1().min_h_0().children(help);
            // 設定などのダイアログの上に開いたときは、その上に重ねる
            let id = if self.modal == crate::state::Modal::None {
                "dialog"
            } else {
                "dialog-keys"
            };
            return self
                .dialog_sized(id, width, Some(height), "キー操作", body, cx)
                .into_any_element();
        }
        match overlay {
            PaneOverlay::Help => {}
            PaneOverlay::Presets => {
                for (n, (name, text)) in PRESETS.into_iter().enumerate() {
                    body = body.child(feel::gloss(
                        button(("pane-preset", n))
                            .label(name)
                            .ghost()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_pane_layout(text, window, cx)
                            })),
                    ));
                }
                for (n, (name, text)) in self.pane_presets.iter().cloned().enumerate() {
                    let naming = self.pane_preset_naming.as_deref() == Some(name.as_str());
                    let main = if naming {
                        // その場で名前を書く。Enter かほかの場所を押すと保存、Esc で取り消し
                        div()
                            .flex_1()
                            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                                this.save_pane_preset_name(window, cx)
                            }))
                            .child(
                                Input::new(&self.inputs.pane_preset_name)
                                    .id("pane-preset-input")
                                    .aria_label("配置の名前")
                                    .small(),
                            )
                            .into_any_element()
                    } else {
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(feel::gloss(
                                button(("pane-preset-own", n))
                                    .label(name.clone())
                                    .ghost()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.apply_pane_layout(&text, window, cx)
                                    })),
                            ))
                            .into_any_element()
                    };
                    let rename = name.clone();
                    let delete = name.clone();
                    body = body.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(main)
                            .child(feel::gloss(
                                button(("pane-preset-rename", n))
                                    .icon(app_icon("pencil"))
                                    .ghost()
                                    .xsmall()
                                    .tooltip("名前を変える")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.start_pane_preset_naming(&rename, window, cx)
                                    })),
                            ))
                            .child(feel::gloss(
                                button(("pane-preset-delete", n))
                                    .icon(app_icon("trash"))
                                    .ghost()
                                    .xsmall()
                                    .tooltip("この配置を削除")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Err(error) = this.delete_pane_preset(&delete, cx) {
                                            this.error = Some(error.into());
                                        }
                                    })),
                            )),
                    );
                }
                body = body.child(feel::gloss(
                    button("pane-preset-save")
                        .icon(app_icon("plus"))
                        .label("今の配置を保存")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_pane_preset_and_name(window, cx)
                        })),
                ));
            }
        }
        self.dialog_as(
            "dialog",
            px(460.) * crate::UI_SCALE,
            "配置のプリセット",
            body,
            cx,
        )
        .into_any_element()
    }

    /// Ctrl+B を押したあとの印、リサイズモードの印、キーの一覧、プリセット。
    pub(crate) fn render_pane_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        if let Some(overlay) = self.pane_overlay {
            return Some(self.pane_overlay_dialog(overlay, cx));
        }
        let label = if self.pane_prefix {
            "Ctrl+B"
        } else if self.pane_resize {
            "リサイズ中"
        } else {
            return None;
        };
        Some(
            div()
                .id("pane-mode")
                .absolute()
                .top_2()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .px_3()
                        .py_1()
                        .rounded(feel::md())
                        .bg(theme.primary)
                        .text_color(theme.primary_foreground)
                        .text_sm()
                        .elevate(Elevation::High, cx)
                        .child(label)
                        // Ctrl+B のあとは、? でキーの一覧、Esc で取り消し
                        .when(self.pane_prefix, |d| {
                            d.child(
                                div()
                                    .text_xs()
                                    .opacity(0.85)
                                    .child("? でヘルプ　Esc でキャンセル"),
                            )
                        }),
                )
                .test_support()
                .into_any_element(),
        )
    }
}

/// 保存した配置の名前に使えるか。最初からある配置と、ほかの保存した配置（`except` 番目を除く）と重ねない。
fn pane_preset_name_free(
    presets: &[(String, String)],
    name: &str,
    except: Option<usize>,
) -> Result<(), String> {
    let builtin = malakt_core::panes::PRESETS.iter().any(|(n, _)| *n == name);
    let taken = presets
        .iter()
        .enumerate()
        .any(|(i, (n, _))| Some(i) != except && n == name);
    if builtin || taken {
        Err(format!("「{name}」という配置はもうあります"))
    } else {
        Ok(())
    }
}
