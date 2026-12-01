//! ペインに置く会話の一覧。上に bot の顔を大きく並べ、下に全 bot の会話を新しい順に並べる。
//!
//! ペインの「中身を変える…」で「会話の一覧」を選ぶと置ける。行を押すとその会話を開き、
//! bot の顔を押すとその bot と話す。開く場所は、ペインを持つウィンドウが決める
//! （`MainView::open_listed_chat`・`MainView::open_listed_bot`）。

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::*;

use crate::ai;
use crate::ai_view::icon_button;
use crate::db;
use crate::feel::{self, Lit};
use crate::press::button;
use crate::render::{app_icon, col, row};
use crate::state::MainView;

/// 参照する寸法を、画面全体の拡大率に合わせる。
const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

/// 上に並べる bot の顔の大きさ。
const BOT_FACE: f32 = 48.;
/// 会話の行の bot の顔の大きさ。
const ROW_FACE: f32 = 34.;

pub struct ChatsPane {
    /// 会話を開く・bot と話すのを頼む、このペインがあるウィンドウの画面。
    root: WeakEntity<MainView>,
    search: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl ChatsPane {
    pub fn new(root: WeakEntity<MainView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("検索"));
        let subscriptions = vec![
            // 会話が増えた・消えた・動き始めた・終わった
            cx.observe(&ai::shared(cx), |_, _, cx| cx.notify()),
            // bot の名前・顔・メインが変わった
            cx.observe(&db::shared(cx), |_, _, cx| cx.notify()),
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        Self {
            root,
            search,
            _subscriptions: subscriptions,
        }
    }

    /// 検索欄に書いた文字。
    pub fn query(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    /// 一覧に出す会話の ID。新しい順。検索欄の文字で、題・最後の発言・bot の名前を絞る。
    pub fn shown_chats(&self, cx: &App) -> Vec<String> {
        let query = self.query(cx);
        let bots = db::shared(cx).read(cx).store.ai_bots().unwrap_or_default();
        let mut chats: Vec<&ai::ChatInfo> = ai::shared(cx)
            .read(cx)
            .chats
            .iter()
            .filter(|c| {
                let name = c
                    .bot
                    .as_ref()
                    .and_then(|id| bots.iter().find(|b| &b.id == id))
                    .map(|b| b.name.to_lowercase());
                query.is_empty()
                    || c.title.to_lowercase().contains(&query)
                    || c.preview.to_lowercase().contains(&query)
                    || name.is_some_and(|name| name.contains(&query))
            })
            .collect();
        chats.sort_by_key(|c| std::cmp::Reverse(c.updated));
        chats.into_iter().map(|c| c.id.clone()).collect()
    }
}

impl Render for ChatsPane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let now = malakt_core::now_ms();
        // bot が決まっていない会話と、消した bot の会話は、メインの bot のものにする。
        // 読めなければ、もとの印を出す（失敗は bot を使う所で出る）
        let (bots, main) = {
            let store = &db::shared(cx).read(cx).store;
            (
                store.ai_bots().unwrap_or_default(),
                store.main_ai_bot().ok(),
            )
        };
        let main_id = main.as_ref().map(|b| b.id.clone());
        let bot_of = |id: Option<&str>| {
            id.and_then(|id| bots.iter().find(|b| b.id == id))
                .or(main.as_ref())
        };
        let shared = ai::shared(cx).read(cx);
        // 動いている bot。bot を決めていない会話・消した bot の会話・アプリが始めた実行は、メインの bot がする
        let working: std::collections::HashSet<String> = shared
            .working_bots(cx)
            .into_iter()
            .filter_map(|bot| {
                bot.filter(|id| bots.iter().any(|b| b.id == *id))
                    .or_else(|| main_id.clone())
            })
            .collect();
        let ids = self.shown_chats(cx);
        let query_empty = self.query(cx).is_empty();

        // 上に検索と bot の追加（今のチャットの会話の一覧と同じ）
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
                        Input::new(&self.search)
                            .id("chats-pane-search")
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
            .child(feel::gloss({
                let root = self.root.clone();
                icon_button("chats-pane-add-bot", "plus", "bot を追加").on_click(
                    move |_, window, cx| {
                        // 足した bot の名前を、左のメニューでそのまま書ける
                        if let Some(root) = root.upgrade() {
                            root.update(cx, |v, cx| v.add_listed_bot(window, cx));
                        }
                    },
                )
            }));

        // bot の顔を大きく横に並べる。押すと、その bot と話す
        let mut faces = row()
            .flex_none()
            .flex_wrap()
            .items_start()
            .px_2()
            .pt_2()
            .gap_1();
        for (ix, bot) in bots.iter().enumerate() {
            let id = bot.id.clone();
            let root = self.root.clone();
            let busy = working.contains(&bot.id);
            faces = faces.child(
                col()
                    .id(("chats-pane-bot", ix))
                    .w(px(68.))
                    .py_1p5()
                    .gap_1()
                    .items_center()
                    .rounded(feel::md())
                    .lit(theme.muted, cx)
                    .cursor_pointer()
                    .child(crate::bot_look::with_main(
                        ("chats-pane-bot-main", ix),
                        crate::bot_look::face(
                            ("chats-pane-bot-face", ix),
                            bot,
                            px(BOT_FACE),
                            busy,
                            cx,
                        ),
                        px(BOT_FACE),
                        main_id.as_deref() == Some(bot.id.as_str()),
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
                    .on_click(move |_, window, cx| {
                        if let Some(root) = root.upgrade() {
                            root.update(cx, |v, cx| v.open_listed_bot(&id, window, cx));
                        }
                    })
                    .test_support(),
            );
        }

        let mut list = col().gap_0p5().p_2();
        if ids.is_empty() {
            list = list.child(
                div()
                    .id("chats-pane-empty")
                    .pt_10()
                    .text_center()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(if query_empty {
                        "会話はまだありません"
                    } else {
                        "見つかりません"
                    })
                    .test_support(),
            );
        }
        for (ix, id) in ids.iter().enumerate() {
            let Some(chat) = shared.chats.iter().find(|c| &c.id == id) else {
                continue;
            };
            let running = shared.chat_running(&chat.id)
                || (shared.chat_id() == chat.id && shared.busy)
                || shared.pane_chat_busy(&chat.id, cx);
            let bot = bot_of(chat.bot.as_deref());
            let face = match bot {
                Some(bot) => crate::bot_look::with_main(
                    ("chats-pane-row-main", ix),
                    crate::bot_look::face(
                        ("chats-pane-row-face", ix),
                        bot,
                        px(ROW_FACE),
                        running,
                        cx,
                    ),
                    px(ROW_FACE),
                    main_id.as_deref() == Some(bot.id.as_str()),
                    cx,
                ),
                None => div()
                    .flex_none()
                    .size(px(ROW_FACE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.muted_foreground)
                    .child(app_icon("bot").size_4())
                    .into_any_element(),
            };
            let name: SharedString =
                bot.map_or_else(|| chat.title.clone(), |b| b.name.clone().into());
            // 最後の発言がない前の版の会話は、題を出す
            let line: SharedString = if chat.preview.is_empty() {
                chat.title.clone()
            } else {
                chat.preview.clone()
            };
            let group: SharedString = format!("chats-pane-row-{ix}").into();
            let (open, delete) = (chat.id.clone(), chat.id.clone());
            let root = self.root.clone();
            list = list.child(
                row()
                    .group(group.clone())
                    .gap_2()
                    .items_center()
                    .px_2()
                    .h(px(52.))
                    .rounded(feel::md())
                    .lit(theme.muted, cx)
                    .child(
                        row()
                            .id(("chats-pane-row", ix))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .gap_2p5()
                            .items_center()
                            .cursor_pointer()
                            .child(face)
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        row()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_sm()
                                                    .child(name),
                                            )
                                            // 動いている会話（開いていない間も裏で続く）には、時刻の代わりに印を出す
                                            .child(if running {
                                                div()
                                                    .id(("chats-pane-running", ix))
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
                                    .child(
                                        div()
                                            .id(("chats-pane-preview", ix))
                                            .truncate()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(line)
                                            .test_support(),
                                    ),
                            )
                            .on_click(move |_, window, cx| {
                                if let Some(root) = root.upgrade() {
                                    root.update(cx, |v, cx| v.open_listed_chat(&open, window, cx));
                                }
                            })
                            .test_support(),
                    )
                    .child(
                        div()
                            .flex_none()
                            .invisible()
                            .group_hover(group, |s| s.visible())
                            .child(feel::gloss(
                                button(("chats-pane-delete", ix))
                                    .icon(app_icon("trash"))
                                    .ghost()
                                    .xsmall()
                                    .tooltip("会話を消す")
                                    .on_click(move |_, _, cx: &mut App| {
                                        ai::shared(cx)
                                            .update(cx, |s, cx| s.delete_chat(&delete, cx));
                                    }),
                            )),
                    ),
            );
        }

        col()
            .id("chats-pane")
            .size_full()
            .child(head)
            .child(faces)
            .child(
                div()
                    .id("chats-pane-list")
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .test_support()
                    .overflow_y_scrollbar(),
            )
            .test_support()
    }
}
