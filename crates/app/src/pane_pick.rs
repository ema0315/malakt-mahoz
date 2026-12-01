//! ペインの中身を選ぶところ。名前を打って Tab・矢印で選び、Enter で置く。
//!
//! ペインの右クリックの「中身を変える…」と、分けたばかりのペインに出す。
//! 上に名前の入力欄、その下に候補の名前を並べ、選んでいる候補を下に大きく出す。

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::bots::AiBot;

use crate::feel::{self, Lit};
use crate::render::app_icon;
use crate::state::Nav;

/// 参照する寸法を、画面全体の拡大率に合わせる。
const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

/// 候補を横に並べる数。↑↓ は、この数だけ動く。
const COLUMNS: usize = 3;

/// ペインに出すもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// タスクの画面の場所。
    Place(Nav),
    /// bot との会話。
    Bot(String),
    /// ターミナル（シェルのタブ）。
    Term,
    /// 全 bot の会話の一覧。
    Chats,
}

/// 候補の 1 つ。
#[derive(Clone)]
pub struct Candidate {
    pub target: Target,
    pub name: SharedString,
    /// 何が出るかの 1 行。
    pub about: SharedString,
    pub icon: &'static str,
    /// bot なら、その顔を出す。
    pub bot: Option<AiBot>,
    /// 名前のほかに、この言葉でも見つかる。
    pub words: Vec<&'static str>,
}

impl Candidate {
    pub fn place(nav: Nav, name: impl Into<SharedString>, icon: &'static str) -> Self {
        let (about, words): (&str, Vec<&'static str>) = match &nav {
            Nav::Home => (
                "期限が近いタスクとワークスペース",
                vec!["home", "ほーむ", "top"],
            ),
            Nav::All => (
                "すべてのワークスペースのタスク",
                vec!["all", "tasks", "task", "たすく", "すべて", "全部"],
            ),
            Nav::Unfiled => (
                "どのワークスペースにも入れていないタスク",
                vec!["unfiled", "inbox", "みしょぞく", "未所属"],
            ),
            Nav::Workspace(_) => ("ワークスペースのタスク", vec!["workspace", "ws"]),
        };
        Self {
            target: Target::Place(nav),
            name: name.into(),
            about: about.into(),
            icon,
            bot: None,
            words,
        }
    }

    pub fn bot(bot: AiBot) -> Self {
        Self {
            target: Target::Bot(bot.id.clone()),
            name: bot.name.clone().into(),
            about: "この bot との会話".into(),
            icon: "bot",
            bot: Some(bot),
            words: vec!["bot", "ai", "chat", "ぼっと", "ボット", "チャット"],
        }
    }

    pub fn term() -> Self {
        Self {
            target: Target::Term,
            name: "ターミナル".into(),
            about: "シェルとブラウザのタブ".into(),
            icon: "terminal",
            bot: None,
            words: vec![
                "terminal",
                "term",
                "shell",
                "sh",
                "bash",
                "たーみなる",
                "シェル",
            ],
        }
    }

    pub fn chats() -> Self {
        Self {
            target: Target::Chats,
            name: "会話の一覧".into(),
            about: "すべての bot の会話".into(),
            icon: "message-square",
            bot: None,
            words: vec![
                "chats",
                "chat",
                "history",
                "list",
                "かいわ",
                "りれき",
                "会話",
                "履歴",
                "一覧",
            ],
        }
    }

    /// 候補の一覧に出す名前。英字は大文字にそろえる。
    pub fn tag(&self) -> SharedString {
        self.name.to_uppercase().into()
    }

    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.name.to_lowercase().contains(query)
            || self.words.iter().any(|word| word.starts_with(query))
    }
}

pub enum PickEvent {
    Picked(Target),
    Cancelled,
}

pub struct PanePick {
    input: Entity<InputState>,
    all: Vec<Candidate>,
    /// 選んでいる候補（絞り込んだ一覧の位置）。
    cursor: usize,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PickEvent> for PanePick {}

impl PanePick {
    /// `current` は今そのペインに出ているもの。開いたときに選んでおく。
    pub fn new(
        all: Vec<Candidate>,
        current: Option<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("ペインの名前（Tab で補完）"));
        let subscriptions = vec![cx.subscribe_in(
            &input,
            window,
            |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::PressEnter { .. } => this.confirm(cx),
                InputEvent::Change => {
                    this.cursor = 0;
                    cx.notify();
                }
                _ => {}
            },
        )];
        let cursor = current
            .and_then(|current| all.iter().position(|c| c.target == current))
            .unwrap_or(0);
        input.update(cx, |s, cx| s.focus(window, cx));
        Self {
            input,
            all,
            cursor,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |s, cx| s.focus(window, cx));
    }

    fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_lowercase()
    }

    /// 打った名前に合う候補。
    pub fn shown(&self, cx: &App) -> Vec<Candidate> {
        let query = self.query(cx);
        self.all
            .iter()
            .filter(|c| c.matches(&query))
            .cloned()
            .collect()
    }

    /// 選んでいる候補。
    pub fn selected(&self, cx: &App) -> Option<Candidate> {
        let shown = self.shown(cx);
        shown
            .get(self.cursor.min(shown.len().saturating_sub(1)))
            .cloned()
    }

    /// 選んでいる候補を `by` だけ動かす。端では反対の端へ回る。
    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.shown(cx).len() as isize;
        if count == 0 {
            return;
        }
        let at = (self.cursor as isize).min(count - 1);
        self.cursor = (at + by).rem_euclid(count) as usize;
        cx.notify();
    }

    /// Enter で、選んでいる候補を置く。
    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(chosen) = self.selected(cx) {
            cx.emit(PickEvent::Picked(chosen.target));
        }
    }

    fn face(candidate: &Candidate, size: Pixels, cx: &App) -> AnyElement {
        match &candidate.bot {
            // メインの bot なら、顔の右下に星を付ける
            Some(bot) => crate::bot_look::with_main(
                "pane-pick-main",
                crate::bot_look::face("pane-pick-face", bot, size, false, cx),
                size,
                crate::db::shared(cx)
                    .read(cx)
                    .store
                    .main_ai_bot()
                    .is_ok_and(|main| main.id == bot.id),
                cx,
            ),
            None => app_icon(candidate.icon)
                .size(size)
                .text_color(cx.theme().muted_foreground)
                .into_any_element(),
        }
    }
}

impl Render for PanePick {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mono = theme.mono_font_family.clone();
        let shown = self.shown(cx);
        let cursor = self.cursor.min(shown.len().saturating_sub(1));
        let typed = self.input.read(cx).value().trim().to_string();
        let mut grid = div()
            .id("pane-pick-list")
            .flex()
            .flex_row()
            .flex_wrap()
            .max_h(px(168.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .font_family(mono)
            .text_xs();
        for (ix, candidate) in shown.iter().enumerate() {
            let target = candidate.target.clone();
            grid = grid.child(
                div()
                    .id(("pane-pick", ix))
                    .w(relative(1. / COLUMNS as f32))
                    .px_2()
                    .py_1()
                    .rounded(feel::md())
                    .truncate()
                    .cursor_pointer()
                    .when(ix == cursor, |d| {
                        d.bg(theme.primary).text_color(theme.primary_foreground)
                    })
                    .when(ix != cursor, |d| d.lit(theme.muted, cx))
                    .child(candidate.tag())
                    // マウスを乗せた候補を、矢印の続きの場所にする
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.cursor != ix {
                            this.cursor = ix;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                        cx.emit(PickEvent::Picked(target.clone()))
                    }))
                    .test_support(),
            );
        }
        let preview = shown.get(cursor).map(|candidate| {
            div()
                .id("pane-pick-preview")
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(120.))
                .rounded(feel::md())
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted.opacity(0.4))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(Self::face(candidate, px(56.), cx))
                        .child(div().text_lg().child(candidate.name.clone())),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .text_xs()
                        .child(
                            div()
                                .flex_none()
                                .px_1p5()
                                .rounded(feel::md())
                                .bg(theme.foreground.opacity(0.75))
                                .text_color(theme.background)
                                .font_family(theme.mono_font_family.clone())
                                .child(candidate.tag()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.muted_foreground)
                                .child(candidate.about.clone()),
                        ),
                )
                .test_support()
        });
        div()
            .id("pane-pick")
            .key_context("PanePick")
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(theme.background)
            // Tab と矢印は候補を動く。入力欄の中では動かさない
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let by = match e.keystroke.key.as_str() {
                    "tab" if e.keystroke.modifiers.shift => -1,
                    "tab" | "right" => 1,
                    "left" => -1,
                    "down" => COLUMNS as isize,
                    "up" => -(COLUMNS as isize),
                    // Esc は、選ぶのをやめる
                    "escape" => {
                        cx.emit(PickEvent::Cancelled);
                        cx.stop_propagation();
                        return;
                    }
                    _ => return,
                };
                this.step(by, cx);
                crate::caret::cancel(cx);
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        app_icon("chevron-right")
                            .size_4()
                            .flex_none()
                            .text_color(theme.primary),
                    )
                    .child(
                        Input::new(&self.input)
                            .id("pane-pick-input")
                            .aria_label("ペインの名前")
                            .appearance(false)
                            .flex_1(),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(grid)
                    .child(crate::scroll::bar("pane-pick", &self.scroll)),
            )
            .children(preview)
            .when(shown.is_empty(), |d| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(format!("「{typed}」というペインはありません")),
                )
            })
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Tab・矢印で選んで Enter。Ctrl+B ? でキー操作の一覧"),
            )
            .test_support()
    }
}
