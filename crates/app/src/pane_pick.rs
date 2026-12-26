use gpui_kit::base::TestSupportExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::bots::AiBot;
use malakt_words::{mark, say};

use crate::feel::{self, Lit};
use crate::render::app_icon;
use crate::state::Nav;

const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

const COLUMNS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Place(Nav),
    Bot(String),
    Term,
    Chats,
}

#[derive(Clone)]
pub struct Candidate {
    pub target: Target,
    pub name: SharedString,
    pub about: SharedString,
    pub icon: &'static str,
    pub bot: Option<AiBot>,
    pub words: Vec<&'static str>,
}

impl Candidate {
    pub fn place(nav: Nav, name: impl Into<SharedString>, icon: &'static str) -> Self {
        let (about, words): (&str, Vec<&'static str>) = match &nav {
            Nav::Home => (
                say!("期限が近いタスクとワークスペース"),
                vec!["home", "ほーむ", "top"],
            ),
            Nav::All => (
                say!("すべてのワークスペースのタスク"),
                vec!["all", "tasks", "task", "たすく", "すべて", "全部"],
            ),
            Nav::Unfiled => (
                say!("どのワークスペースにも入れていないタスク"),
                vec!["unfiled", "inbox", "みしょぞく", "未所属"],
            ),
            Nav::Workspace(_) => (say!("ワークスペースのタスク"), vec!["workspace", "ws"]),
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
            about: say!("この bot との会話").into(),
            icon: "bot",
            bot: Some(bot),
            words: vec!["bot", "ai", "chat", "ぼっと", "ボット", "チャット"],
        }
    }

    pub fn term() -> Self {
        Self {
            target: Target::Term,
            name: say!("ターミナル").into(),
            about: say!("シェルとブラウザのタブ").into(),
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
            name: say!("会話の一覧").into(),
            about: say!("すべての bot の会話").into(),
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
    cursor: usize,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PickEvent> for PanePick {}

impl PanePick {
    pub fn new(
        all: Vec<Candidate>,
        current: Option<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx
            .new(|cx| InputState::new(window, cx).placeholder(mark!("ペインの名前（Tab で補完）")));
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

    pub fn shown(&self, cx: &App) -> Vec<Candidate> {
        let query = self.query(cx);
        self.all
            .iter()
            .filter(|c| c.matches(&query))
            .cloned()
            .collect()
    }

    pub fn selected(&self, cx: &App) -> Option<Candidate> {
        let shown = self.shown(cx);
        shown
            .get(self.cursor.min(shown.len().saturating_sub(1)))
            .cloned()
    }

    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.shown(cx).len() as isize;
        if count == 0 {
            return;
        }
        let at = (self.cursor as isize).min(count - 1);
        self.cursor = (at + by).rem_euclid(count) as usize;
        cx.notify();
    }

    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(chosen) = self.selected(cx) {
            cx.emit(PickEvent::Picked(chosen.target));
        }
    }

    fn face(candidate: &Candidate, size: Pixels, cx: &App) -> AnyElement {
        match &candidate.bot {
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
            .bg(crate::render::page_fill(&theme, cx))
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let by = match e.keystroke.key.as_str() {
                    "tab" if e.keystroke.modifiers.shift => -1,
                    "tab" | "right" => 1,
                    "left" => -1,
                    "down" => COLUMNS as isize,
                    "up" => -(COLUMNS as isize),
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
                            .aria_label(say!("ペインの名前"))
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
                        .child(say!("「{typed}」というペインはありません", typed)),
                )
            })
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(say!("Tab・矢印で選んで Enter。Ctrl+B ? でキー操作の一覧")),
            )
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle};

    use super::{Candidate, PanePick, PickEvent, Target};
    use crate::state::Nav;

    type Picked = Rc<RefCell<Vec<Option<Target>>>>;

    fn open(cx: &mut TestAppContext) -> (WindowHandle<PanePick>, Entity<PanePick>, Picked) {
        cx.update(|cx| crate::init(malakt_core::Store::open_in_memory().unwrap(), cx));
        let all = vec![
            Candidate::place(Nav::Home, "ホーム", "house"),
            Candidate::place(Nav::All, "すべてのタスク", "list-todo"),
            Candidate::place(Nav::Unfiled, "未所属", "inbox"),
            Candidate::chats(),
            Candidate::term(),
        ];
        let picked: Picked = Rc::default();
        let log = picked.clone();
        let window = cx.add_window(move |window, cx| {
            let pick = PanePick::new(all, Some(Target::Place(Nav::All)), window, cx);
            cx.subscribe_self(move |_, event: &PickEvent, _| {
                log.borrow_mut().push(match event {
                    PickEvent::Picked(target) => Some(target.clone()),
                    PickEvent::Cancelled => None,
                })
            })
            .detach();
            pick
        });
        let pick = window.root(cx).unwrap();
        cx.run_until_parked();
        (window, pick, picked)
    }

    fn ui(
        cx: &mut TestAppContext,
        window: WindowHandle<PanePick>,
        f: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            f(window, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn selected(cx: &mut TestAppContext, pick: &Entity<PanePick>) -> Target {
        cx.update(|cx| pick.read(cx).selected(cx).unwrap().target)
    }

    #[gpui_kit::test]
    fn it_starts_on_the_current_pane_and_keys_move_the_choice(cx: &mut TestAppContext) {
        let (window, pick, picked) = open(cx);
        assert_eq!(selected(cx, &pick), Target::Place(Nav::All));
        for (key, then) in [
            ("tab", Target::Place(Nav::Unfiled)),
            ("right", Target::Chats),
            ("left", Target::Place(Nav::Unfiled)),
            ("shift-tab", Target::Place(Nav::All)),
            ("down", Target::Term),
            ("up", Target::Place(Nav::All)),
            ("left", Target::Place(Nav::Home)),
            ("left", Target::Term),
        ] {
            ui(cx, window, |window, cx| window.press(key, cx));
            assert_eq!(selected(cx, &pick), then, "{key}");
        }
        ui(cx, window, |window, cx| window.press("enter", cx));
        assert_eq!(*picked.borrow(), [Some(Target::Term)]);
        ui(cx, window, |window, cx| window.press("escape", cx));
        assert_eq!(*picked.borrow(), [Some(Target::Term), None]);
    }

    #[gpui_kit::test]
    fn typing_narrows_the_panes_by_name_and_word(cx: &mut TestAppContext) {
        let (window, pick, _) = open(cx);
        ui(cx, window, |window, cx| window.input("shell", cx));
        let names: Vec<String> = cx.update(|cx| {
            pick.read(cx)
                .shown(cx)
                .iter()
                .map(|c| c.name.to_string())
                .collect()
        });
        assert_eq!(names, ["ターミナル"]);
        assert_eq!(selected(cx, &pick), Target::Term);
        ui(cx, window, |window, _| {
            assert!(window.find("pane-pick-preview").visible());
        });
    }

    #[gpui_kit::test]
    fn a_name_that_matches_nothing_shows_no_pane_and_picks_nothing(cx: &mut TestAppContext) {
        let (window, pick, picked) = open(cx);
        ui(cx, window, |window, cx| window.input("q8zv", cx));
        cx.update(|cx| assert!(pick.read(cx).shown(cx).is_empty()));
        ui(cx, window, |window, cx| {
            assert!(window.try_find("pane-pick-preview").is_none());
            window.press("tab", cx);
            window.press("enter", cx);
        });
        assert!(picked.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn hovering_chooses_and_clicking_picks(cx: &mut TestAppContext) {
        let (window, pick, picked) = open(cx);
        ui(cx, window, |window, cx| {
            window.hover(("pane-pick", 3usize), cx)
        });
        assert_eq!(selected(cx, &pick), Target::Chats);
        ui(cx, window, |window, cx| {
            window.click(("pane-pick", 4usize), cx)
        });
        assert_eq!(*picked.borrow(), [Some(Target::Term)]);
    }

    #[gpui_kit::test]
    fn focus_returns_to_the_name(cx: &mut TestAppContext) {
        let (window, pick, _) = open(cx);
        ui(cx, window, |window, cx| {
            pick.update(cx, |p, cx| p.focus(window, cx))
        });
        ui(cx, window, |window, cx| window.input("term", cx));
        assert_eq!(selected(cx, &pick), Target::Term);
    }
}
