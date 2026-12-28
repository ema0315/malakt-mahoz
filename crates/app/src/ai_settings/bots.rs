use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::bots::{
    AiBot, Backdrop, BotPatch, BubbleLook, Effect, Scene, Shade, Shadow, Speaker, SHADOW_ALPHAS,
    SHADOW_BLURS, SHADOW_WIDTHS,
};
use malakt_words::say;

use malakt_core::Store;

use super::{col, delete_button, fold_mark, newer, px, row, AiSettings, Whose};
use crate::bot_look;
use crate::feel::{self, Lit};
use crate::render::app_icon;

const BOT_ICONS: [&str; 16] = [
    "bot",
    "bot-message-square",
    "sparkles",
    "brain",
    "cat",
    "dog",
    "rabbit",
    "bird",
    "ghost",
    "smile",
    "star",
    "heart",
    "rocket",
    "zap",
    "coffee",
    "flower",
];
const CHECK_IN_HOURS: std::ops::RangeInclusive<u32> = 6..=22;
const ICONS_SHOWN: usize = 48;
const ROW_ICON: Pixels = px(24.);
const PREVIEW_ICON: Pixels = px(56.);
const PICK_ICON: Pixels = px(36.);

fn field_label(text: &'static str, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

impl AiSettings {
    fn write_bots<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Store) -> malakt_core::Result<R>,
    ) -> Option<R> {
        let result = crate::db::shared(cx).update(cx, |db, cx| {
            let result = db.store.undo_mark().and_then(|()| f(&mut db.store));
            let marked = db.store.undo_mark();
            cx.notify();
            result.and_then(|value| marked.map(|()| value))
        });
        match result {
            Ok(value) => {
                self.bots_error = None;
                cx.notify();
                Some(value)
            }
            Err(error) => {
                self.bots_error = Some(error.to_string().into());
                cx.notify();
                None
            }
        }
    }

    fn bot(&self, id: &str, cx: &App) -> Option<AiBot> {
        crate::db::shared(cx).read(cx).store.ai_bot(id).ok()
    }

    pub fn add_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AiBot> {
        if !self.save_open_bot(cx) {
            return None;
        }
        let bot = self.write_bots(cx, |s| s.create_ai_bot("", ""))?;
        self.open_bot_now(&bot, window, cx);
        let input = self.bot_name.clone();
        cx.defer_in(window, move |this, window, cx| {
            if this.bot_open.is_none() {
                return;
            }
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        });
        Some(bot)
    }

    pub fn open_bot(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.bot_open.as_deref() == Some(id) {
            return;
        }
        if !self.save_open_bot(cx) {
            return;
        }
        if let Some(bot) = self.bot(id, cx) {
            self.open_bot_now(&bot, window, cx);
        }
    }

    fn open_bot_now(&mut self, bot: &AiBot, window: &mut Window, cx: &mut Context<Self>) {
        self.bot_open = Some(bot.id.clone());
        self.session.update(cx, |s, cx| s.want_saved_models(cx));
        self.bot_icons_open = false;
        let (name, text) = (bot.name.clone(), bot.instructions.clone());
        self.bot_loaded = (name.clone(), text.clone());
        self.bot_name
            .update(cx, |s, cx| s.set_value(name, window, cx));
        self.bot_text
            .update(cx, |s, cx| s.set_value(text, window, cx));
        self.session.update(cx, |s, cx| {
            let choice = s.bot_choice(&bot.id);
            s.want_choice_models(&choice, false, cx);
        });
        cx.notify();
    }

    pub fn toggle_bot(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let same = self.bot_open.as_deref() == Some(id);
        if !self.save_open_bot(cx) {
            return;
        }
        if same {
            self.bot_open = None;
            cx.notify();
            return;
        }
        if let Some(bot) = self.bot(id, cx) {
            self.open_bot_now(&bot, window, cx);
        }
    }

    pub(super) fn save_open_bot(&mut self, cx: &mut Context<Self>) -> bool {
        self.save_bot_name(cx) && self.save_bot_text(cx)
    }

    pub(super) fn save_bot_name(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(bot) = self.bot_open.clone().and_then(|id| self.bot(&id, cx)) else {
            return true;
        };
        let name = self.bot_name.read(cx).value().trim().to_owned();
        if name.is_empty() || name == bot.name || name == self.bot_loaded.0.trim() {
            return true;
        }
        let patch = BotPatch {
            name: Some(name.clone()),
            ..BotPatch::default()
        };
        let saved = self.patch_bot(&bot.id, patch, cx);
        if saved {
            self.bot_loaded.0 = name;
        }
        saved
    }

    pub(super) fn save_bot_text(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(bot) = self.bot_open.clone().and_then(|id| self.bot(&id, cx)) else {
            return true;
        };
        let text = self.bot_text.read(cx).value().to_string();
        if text.trim() == bot.instructions || text.trim() == self.bot_loaded.1.trim() {
            return true;
        }
        let patch = BotPatch {
            instructions: Some(text.clone()),
            ..BotPatch::default()
        };
        let saved = self.patch_bot(&bot.id, patch, cx);
        if saved {
            self.bot_loaded.1 = text;
        }
        saved
    }

    pub(super) fn reload_open_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bot) = self.bot_open.clone().and_then(|id| self.bot(&id, cx)) else {
            return;
        };
        let shown = self.bot_name.read(cx).value();
        if let Some(name) = newer(&shown, &mut self.bot_loaded.0, bot.name) {
            self.bot_name
                .update(cx, |s, cx| s.set_value(name, window, cx));
        }
        let shown = self.bot_text.read(cx).value();
        if let Some(text) = newer(&shown, &mut self.bot_loaded.1, bot.instructions) {
            self.bot_text
                .update(cx, |s, cx| s.set_value(text, window, cx));
        }
    }

    pub fn cancel_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_keys(window, cx);
        if self.bot_icons_open {
            self.bot_icons_open = false;
            cx.notify();
            return;
        }
        let Some(id) = self.bot_open.take() else {
            cx.propagate();
            return;
        };
        if let Some(bot) = self.bot(&id, cx) {
            self.bot_loaded = (bot.name.clone(), bot.instructions.clone());
            self.bot_name
                .update(cx, |s, cx| s.set_value(bot.name, window, cx));
            self.bot_text
                .update(cx, |s, cx| s.set_value(bot.instructions, window, cx));
        }
        self.bots_error = None;
        cx.notify();
    }

    fn set_bot(&mut self, id: &str, patch: BotPatch, cx: &mut Context<Self>) {
        self.patch_bot(id, patch, cx);
    }

    fn patch_bot(&mut self, id: &str, patch: BotPatch, cx: &mut Context<Self>) -> bool {
        let id = id.to_owned();
        self.write_bots(cx, |s| s.update_ai_bot(&id, &patch))
            .is_some()
    }

    fn add_bot_image(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(say!("アイコンにする").into()),
        });
        let id = id.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let paths = match chosen.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.bots_error =
                            Some(say!("画像を選ぶ画面を開けませんでした。{error}", error).into());
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(path) = paths.first() else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.add_bot_image_file(&id, path, cx));
        })
        .detach();
    }

    pub fn add_bot_image_file(&mut self, id: &str, path: &std::path::Path, cx: &mut Context<Self>) {
        let png = match crate::icons::shrink_file(path) {
            Ok(png) => png,
            Err(error) => {
                self.bots_error = Some(error.into());
                cx.notify();
                return;
            }
        };
        let id = id.to_owned();
        self.write_bots(cx, |s| {
            let icon = s.add_custom_icon(&png)?;
            s.update_ai_bot(
                &id,
                &BotPatch {
                    icon: Some(Some(icon)),
                    ..BotPatch::default()
                },
            )
        });
    }

    fn set_main_bot(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.write_bots(cx, |s| s.set_main_ai_bot(&id));
    }

    pub fn delete_bot(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_owned();
        if self.write_bots(cx, |s| s.delete_ai_bot(&id)).is_some()
            && self.bot_open.as_deref() == Some(id.as_str())
        {
            self.bot_open = None;
        }
    }

    pub fn forget(&mut self, id: &str, fact: &str, cx: &mut Context<Self>) {
        let (id, fact) = (id.to_owned(), fact.to_owned());
        self.write_bots(cx, |s| s.forget_ai_bot(&id, &fact));
    }

    pub fn bots_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let bots = match crate::db::shared(cx).read(cx).store.ai_bots() {
            Ok(bots) => bots,
            Err(error) => {
                return div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(say!("AI bot を読めませんでした: {error}", error))
                    .into_any_element();
            }
        };
        let add = feel::gloss(
            button("ai-bot-add")
                .icon(app_icon("plus"))
                .tooltip(say!("bot を追加"))
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.add_bot(window, cx);
                })),
        );
        let mut list = col()
            .id("ai-bots")
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .overflow_hidden();
        let single = bots.len() <= 1;
        let main = match crate::db::shared(cx).read(cx).store.main_ai_bot() {
            Ok(bot) => bot.id,
            Err(error) => {
                return div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(say!("メインの bot を読めませんでした: {error}", error))
                    .into_any_element();
            }
        };
        for (ix, bot) in bots.iter().enumerate() {
            list = list.child(self.bot_row(ix, bot, single, bot.id == main, cx));
        }
        col()
            .w_full()
            .gap_2()
            .child(row().child(div().flex_1()).child(add))
            .child(list.test_support())
            .when(!self.bot_icons_open, |d| d.children(self.bots_error(cx)))
            .into_any_element()
    }

    pub fn bot_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let store = &crate::db::shared(cx).read(cx).store;
        let loaded = store.ai_bots().and_then(|bots| {
            let main = store.main_ai_bot()?.id;
            Ok((bots, main))
        });
        let (bots, main) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                return div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(say!("AI bot を読めませんでした: {error}", error))
                    .into_any_element();
            }
        };
        let single = bots.len() <= 1;
        let mut list = col()
            .id("ai-bots")
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .overflow_hidden();
        for (ix, bot) in bots.iter().enumerate() {
            if self.bot_open.as_deref() == Some(bot.id.as_str()) {
                list = list.child(self.bot_row(ix, bot, single, bot.id == main, cx));
            }
        }
        col()
            .w_full()
            .gap_2()
            .child(list.test_support())
            .when(!self.bot_icons_open, |d| d.children(self.bots_error(cx)))
            .into_any_element()
    }

    pub fn bots_error(&self, cx: &App) -> Option<AnyElement> {
        let error = self.bots_error.clone()?;
        Some(
            div()
                .id("ai-bots-error")
                .text_xs()
                .text_color(cx.theme().danger)
                .child(error)
                .test_support()
                .into_any_element(),
        )
    }

    fn bot_row(
        &self,
        ix: usize,
        bot: &AiBot,
        single: bool,
        main: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let open = self.bot_open.as_deref() == Some(bot.id.as_str());
        let id = bot.id.clone();
        let group = SharedString::from(format!("ai-bot-{ix}"));
        let name = if open {
            div()
                .flex_1()
                .min_w_0()
                .ml_1()
                .child(
                    Input::new(&self.bot_name)
                        .id("ai-bot-name")
                        .aria_label(say!("bot の名前"))
                        .text_sm()
                        .bg(theme.background)
                        .border_color(theme.ring)
                        .px_2(),
                )
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .child(bot.name.clone())
                .into_any_element()
        };
        let head = row()
            .id(("ai-bot", ix))
            .flex_1()
            .min_w_0()
            .gap_2()
            .py_1()
            .cursor_pointer()
            .child(fold_mark(("ai-bot-fold", ix), open, theme.muted_foreground))
            .child(bot_look::avatar(
                ("ai-bot-icon", ix),
                bot,
                ROW_ICON,
                false,
                cx,
            ))
            .child(name)
            .on_click(cx.listener({
                let id = id.clone();
                move |this, _: &ClickEvent, window, cx| {
                    if this.bot_open.as_deref() == Some(id.as_str())
                        && this.bot_name.read(cx).focus_handle(cx).is_focused(window)
                    {
                        return;
                    }
                    this.toggle_bot(&id, window, cx)
                }
            }))
            .test_support();
        let delete = (!single).then(|| {
            feel::gloss(
                delete_button(("ai-bot-delete", ix), open, group.clone()).on_click(cx.listener({
                    let id = id.clone();
                    move |this, _, _, cx| this.delete_bot(&id, cx)
                })),
            )
        });
        let star = feel::gloss(
            button(("ai-bot-main", ix))
                .icon(
                    app_icon(if main { bot_look::MAIN_STAR } else { "star" }).text_color(if main {
                        bot_look::main_gold()
                    } else {
                        theme.muted_foreground
                    }),
                )
                .tooltip(if main {
                    say!("メイン")
                } else {
                    say!("メインにする")
                })
                .ghost()
                .xsmall()
                .when(!main && !open, |b| {
                    b.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
                })
                .on_click(cx.listener({
                    let id = id.clone();
                    move |this, _, _, cx| this.set_main_bot(&id, cx)
                })),
        );
        let line = row()
            .group(group)
            .gap_1()
            .px_3()
            .min_h(px(36.))
            .lit(theme.muted, cx)
            .child(head)
            .child(star)
            .children(delete);
        col()
            .when(ix > 0, |d| d.border_t_1().border_color(theme.border))
            .when(open, |d| d.bg(theme.accent.opacity(0.4)))
            .child(line)
            .when(open, |d| d.child(self.bot_body(bot, cx)))
            .on_action(
                cx.listener(|this, _: &crate::Dismiss, window, cx| this.cancel_bot(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                    this.cancel_bot(window, cx)
                }),
            )
            .into_any_element()
    }

    fn bot_body(&self, bot: &AiBot, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let id = bot.id.clone();

        let colors = self.color_row(bot, cx);
        let preview = div()
            .id("ai-bot-icon-pick")
            .size(PREVIEW_ICON + px(12.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(feel::md())
            .cursor_pointer()
            .border_1()
            .border_color(if self.bot_icons_open {
                theme.ring
            } else {
                theme.border
            })
            .bg(theme.background)
            .lit(theme.secondary_hover, cx)
            .child(bot_look::avatar(
                "ai-bot-preview",
                bot,
                PREVIEW_ICON,
                false,
                cx,
            ))
            .tooltip(|window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(say!("アイコンを変える"))
                    .build(window, cx)
            })
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.bot_icons_open = !this.bot_icons_open;
                if this.bot_icons_open {
                    let input = this.bot_icon_query.clone();
                    input.update(cx, |s, cx| s.focus(window, cx));
                }
                cx.notify();
            }))
            .test_support();
        let look = row().gap_3().items_start().child(preview).child(colors);

        let icons = self.bot_icons_open.then(|| self.icon_picker(bot, cx));

        let memories: Vec<String> = bot.memories().map(str::to_owned).collect();
        let mut memory = col().id("ai-bot-memories").gap_1();
        for (ix, fact) in memories.iter().enumerate() {
            let (id, fact) = (id.clone(), fact.clone());
            memory = memory.child(
                row()
                    .gap_1()
                    .text_sm()
                    .child(div().flex_1().min_w_0().child(fact.clone()))
                    .child({
                        let forget = cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.forget(&id, &fact, cx)
                        });
                        crate::render::remove_x(("ai-bot-forget", ix), say!("忘れる"), forget, cx)
                    }),
            );
        }

        let muted = theme.muted_foreground;
        let shown = match &bot.check_in {
            Some(time) => say!("毎日 {time}", time),
            None => say!("しない").to_owned(),
        };
        let chosen = bot.check_in.clone();
        let settings = cx.entity().downgrade();
        let check_in_id = id.clone();
        let check_in = button("ai-bot-check-in")
            .outline()
            .h_8()
            .child(
                row()
                    .gap_2()
                    .child(div().child(shown))
                    .child(app_icon("chevron-down").small().text_color(muted)),
            )
            .pop_menu(move |mut menu, _, _| {
                let mut options: Vec<Option<String>> = vec![None];
                options.extend(CHECK_IN_HOURS.map(|h| Some(format!("{h:02}:00"))));
                if chosen.is_some() && !options.contains(&chosen) {
                    options.push(chosen.clone());
                }
                for time in options {
                    let label = time.clone().unwrap_or_else(|| say!("しない").to_owned());
                    let (settings, id) = (settings.clone(), check_in_id.clone());
                    let checked = time == chosen;
                    menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                        move |_, _, cx| {
                            let time = time.clone();
                            let _ = settings.update(cx, |this, cx| {
                                this.set_bot(
                                    &id,
                                    BotPatch {
                                        check_in: Some(time),
                                        ..BotPatch::default()
                                    },
                                    cx,
                                )
                            });
                        },
                    ));
                }
                menu
            });

        let pick_ai: super::choice::PickChoice = std::rc::Rc::new({
            let (settings, id) = (cx.entity().downgrade(), id.clone());
            move |choice, cx: &mut App| {
                let Some(choice) = choice else {
                    return;
                };
                let _ = settings.update(cx, |this, cx| {
                    this.session.update(cx, |s, cx| {
                        s.set_bot_choice(&id, choice.clone(), cx);
                        s.want_choice_models(&choice, false, cx);
                    });
                    cx.notify();
                });
            }
        });
        let session = self.session.read(cx);
        let ai = super::choice::buttons(
            [
                "ai-bot-service",
                "ai-bot-model",
                "ai-bot-effort",
                "ai-bot-shell",
                "ai-bot-models",
                "ai-bot-models-fault",
            ],
            &self.session,
            Some(session.bot_choice(&bot.id)),
            None,
            (pick_ai, self.set_up_from_menu(Whose::Bot(id.clone()), cx)),
            cx,
        );

        col()
            .id("ai-bot-body")
            .px_3()
            .pb_3()
            .gap_3()
            .child(
                col()
                    .gap_1()
                    .child(field_label(say!("インストラクション"), cx))
                    .child(
                        div()
                            .id("ai-bot-text")
                            .child(
                                Textarea::new(&self.bot_text)
                                    .h(px(140.))
                                    .bg(theme.background),
                            )
                            .test_support(),
                    ),
            )
            .child(
                col()
                    .gap_1()
                    .child(field_label(say!("アイコン"), cx))
                    .child(look)
                    .children(icons),
            )
            .child(
                col()
                    .gap_1()
                    .child(field_label(say!("背景"), cx))
                    .child(self.backdrop_row(bot, cx))
                    .child(self.backdrop_style_row(bot, cx))
                    .children(self.shadow_row(bot, cx)),
            )
            .child(
                col()
                    .gap_1()
                    .child(field_label(say!("吹き出し"), cx))
                    .child(self.bubble_row(bot, Speaker::Bot, false, cx))
                    .child(self.bubble_row(bot, Speaker::Me, false, cx)),
            )
            .child(col().gap_1().child(field_label("AI", cx)).child(ai))
            .child(
                col()
                    .gap_1()
                    .child(field_label(say!("毎日の声かけ"), cx))
                    .child(row().child(check_in)),
            )
            .when(!memories.is_empty(), |d| {
                d.child(
                    col()
                        .gap_1()
                        .child(field_label(say!("覚えたこと"), cx))
                        .child(memory.test_support()),
                )
            })
            .into_any_element()
    }

    fn color_row(&self, bot: &AiBot, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let id = bot.id.clone();
        let mut colors = row().gap_1().flex_wrap();
        let all =
            std::iter::once(None).chain(malakt_core::WORKSPACE_COLORS.iter().copied().map(Some));
        for (ix, key) in all.enumerate() {
            let selected = bot.color.as_deref() == key;
            let id = id.clone();
            colors = colors.child(
                div()
                    .id(("ai-bot-color", ix))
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
                            .bg(crate::render::workspace_color(key).unwrap_or(theme.foreground)),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_bot(
                            &id,
                            BotPatch {
                                color: Some(key.map(str::to_owned)),
                                ..BotPatch::default()
                            },
                            cx,
                        )
                    }))
                    .test_support(),
            );
        }
        colors
    }

    fn backdrop_row(&self, bot: &AiBot, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let chosen = bot.backdrop();
        let images = match crate::db::shared(cx).read(cx).store.custom_icons() {
            Ok(names) => names,
            Err(error) => {
                return row().child(
                    div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(say!("追加した画像を読めませんでした。{error}", error)),
                );
            }
        };
        let mut choices = vec![
            None,
            Some(Backdrop::Tint(Vec::new())),
            Some(Backdrop::Fade(Vec::new())),
            Some(Backdrop::Lines(Vec::new())),
        ];
        choices.extend(images.into_iter().map(|name| Some(Backdrop::Image(name))));
        if !choices.contains(&chosen) && !matches!(chosen, Some(Backdrop::Plugin(_))) {
            choices.push(chosen.clone());
        }
        let scene = bot.scene();
        let style = scene.style();
        let mut swatches = row().gap_1().flex_wrap();
        for (ix, choice) in choices.into_iter().enumerate() {
            let selected = choice == chosen;
            let id = bot.id.clone();
            let label = match &choice {
                None => say!("背景なし"),
                Some(Backdrop::Tint(_)) => say!("色"),
                Some(Backdrop::Fade(..)) => say!("グラデーション"),
                Some(Backdrop::Lines(_)) => say!("線"),
                Some(Backdrop::Image(_)) => say!("画像"),
                Some(Backdrop::Plugin(_)) => continue,
            };
            let key = scene.clone().with_base(choice.clone()).key();
            swatches =
                swatches.child(
                    div()
                        .id(("ai-bot-backdrop", ix))
                        .w(px(64.))
                        .h(px(40.))
                        .p(px(3.))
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
                                .size_full()
                                .rounded(px(4.))
                                .overflow_hidden()
                                .border_1()
                                .border_color(theme.border)
                                .bg(theme.background)
                                .children(choice.as_ref().map(|backdrop| {
                                    crate::backdrop::paint(backdrop, style, bot, cx)
                                })),
                        )
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
                        })
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_bot(
                                &id,
                                BotPatch {
                                    background: Some(key.clone()),
                                    ..BotPatch::default()
                                },
                                cx,
                            )
                        }))
                        .test_support(),
                );
        }
        for (i, (key, title)) in crate::studio::choices(false, cx).into_iter().enumerate() {
            let id = bot.id.clone();
            let backdrop = Backdrop::Plugin(key);
            let selected = chosen.as_ref() == Some(&backdrop);
            let key = scene.clone().with_base(Some(backdrop.clone())).key();
            swatches = swatches.child(
                div()
                    .id(("ai-bot-pack", i))
                    .aria_label(title.clone())
                    .size(px(32.))
                    .p(px(2.))
                    .rounded(feel::md())
                    .border_1()
                    .border_color(if selected {
                        theme.foreground
                    } else {
                        theme.transparent
                    })
                    .cursor_pointer()
                    .child(
                        div()
                            .size_full()
                            .rounded(px(4.))
                            .overflow_hidden()
                            .child(crate::backdrop::paint(&backdrop, style, bot, cx)),
                    )
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(title.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_bot(
                            &id,
                            BotPatch {
                                background: Some(key.clone()),
                                ..Default::default()
                            },
                            cx,
                        )
                    }))
                    .test_support(),
            );
        }
        swatches
    }

    fn backdrop_style_row(&self, bot: &AiBot, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let scene = bot.scene();
        let style = scene.style();
        let grown = if bot.background.is_none() {
            scene.clone().with_base(Some(Backdrop::Tint(Vec::new())))
        } else {
            scene.clone()
        };
        let mut choices: Vec<(ElementId, &str, &str, bool, Option<String>)> = vec![(
            "ai-bot-backdrop-vivid".into(),
            "zap",
            say!("ギラギラ"),
            style.vivid,
            Scene {
                vivid: !style.vivid,
                ..grown.clone()
            }
            .key(),
        )];
        choices.push((
            "ai-bot-backdrop-still".into(),
            "ban",
            say!("動きなし"),
            style.effects.is_empty(),
            scene.clone().still().key(),
        ));
        let effects = Effect::ALL.into_iter().enumerate().map(|(ix, effect)| {
            let (icon, label) = match effect {
                Effect::Sparkle => ("sparkles", say!("きらきら")),
                Effect::Float => ("bubbles", say!("ふわふわ")),
                Effect::Spin => ("orbit", say!("回転")),
                Effect::Fall => ("cloud-snow", say!("流れる")),
            };
            (
                ("ai-bot-backdrop-effect", ix).into(),
                icon,
                label,
                style.effects.contains(effect),
                grown.clone().toggled(effect).key(),
            )
        });
        choices.extend(effects);
        let mut chips = row().gap_1().flex_wrap();
        for (id, icon, label, selected, key) in choices {
            let bot_id = bot.id.clone();
            chips = chips.child(
                div()
                    .id(id)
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
                    .child(app_icon(icon).size(px(20.)))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_bot(
                            &bot_id,
                            BotPatch {
                                background: Some(key.clone()),
                                ..BotPatch::default()
                            },
                            cx,
                        )
                    }))
                    .test_support(),
            );
        }
        chips
    }

    fn shadow_row(&self, bot: &AiBot, cx: &mut Context<Self>) -> Option<Div> {
        let scene = bot.scene();
        if scene.layers.is_empty() {
            return None;
        }
        let theme = cx.theme().clone();
        let shadow = scene.shadow.clone().unwrap_or_default();
        let alpha = shadow.strength();
        let lit = if alpha > 0. {
            alpha
        } else {
            crate::backdrop::SHADOW_ALPHA
        };
        let width = shadow.width.unwrap_or(crate::backdrop::SHADOW_WIDTH);
        let blur = shadow.blur.unwrap_or(crate::backdrop::SHADOW_BLUR);
        let letter: Hsla = scene.text.map_or(theme.foreground, |hex| rgb(hex).into());
        let sample = |halo: TextHalo, _: &App| {
            div()
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .overflow_hidden()
                .bg(letter)
                .text_color(letter)
                .text_halo(halo)
                .child("A")
        };
        let standard: Hsla = scene
            .text
            .map(crate::backdrop::opposite)
            .map_or(theme.background, |hex| rgb(hex).into());
        let base = TextHalo {
            color: shadow
                .color
                .map_or(standard, |hex| rgb(hex).into())
                .alpha(alpha),
            solid: width,
            blur,
        };
        let shadowed = |shadow: Shadow| scene.clone().with_shadow(shadow);
        let mut chips: Vec<(usize, ElementId, String, bool, Scene, AnyElement)> = Vec::new();
        for (ix, color) in [None, Some(0xffffff), Some(0x000000)]
            .into_iter()
            .enumerate()
        {
            let ink: Hsla = color.map_or(theme.foreground, |hex| rgb(hex).into());
            let around = color
                .map(crate::backdrop::opposite)
                .map_or(theme.background, |hex| rgb(hex).into());
            chips.push((
                0,
                ("ai-bot-text-color", ix).into(),
                match color {
                    None => say!("文字の色 テーマ").into(),
                    Some(0xffffff) => say!("文字の色 白").into(),
                    Some(_) => say!("文字の色 黒").into(),
                },
                scene.text == color,
                scene.clone().with_text(color),
                div()
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .overflow_hidden()
                    .bg(hsla(0., 0., 0.5, 1.))
                    .text_color(ink)
                    .text_halo(TextHalo {
                        color: around,
                        ..base
                    })
                    .child("A")
                    .into_any_element(),
            ));
        }
        for (ix, color) in [None, Some(0xffffff), Some(0x000000)]
            .into_iter()
            .enumerate()
        {
            let fill: Hsla = color.map_or(standard, |hex| rgb(hex).into());
            chips.push((
                1,
                ("ai-bot-shadow-color", ix).into(),
                match (color, scene.text) {
                    (None, None) => say!("影の色 テーマ").into(),
                    (None, Some(_)) => say!("影の色 文字の反対").into(),
                    (Some(0xffffff), _) => say!("影の色 白").into(),
                    (Some(_), _) => say!("影の色 黒").into(),
                },
                shadow.color == color,
                shadowed(shadow.styled(|s| s.color = color)),
                div()
                    .size(px(24.))
                    .rounded_full()
                    .border_1()
                    .border_color(theme.border)
                    .bg(fill)
                    .into_any_element(),
            ));
        }
        for (ix, level) in SHADOW_ALPHAS.into_iter().enumerate() {
            chips.push((
                2,
                ("ai-bot-shadow-alpha", ix).into(),
                say!("影の濃さ {value}%", value = (level * 100.).round()),
                alpha == level,
                shadowed(shadow.faded(level)),
                sample(
                    TextHalo {
                        color: base.color.alpha(level),
                        ..base
                    },
                    cx,
                )
                .into_any_element(),
            ));
        }
        for (ix, level) in SHADOW_WIDTHS.into_iter().enumerate() {
            chips.push((
                3,
                ("ai-bot-shadow-width", ix).into(),
                say!("影の幅 {level}px", level),
                width == level,
                shadowed(shadow.styled(|s| {
                    s.width = (level != crate::backdrop::SHADOW_WIDTH).then_some(level)
                })),
                sample(
                    TextHalo {
                        color: base.color.alpha(lit),
                        solid: level,
                        ..base
                    },
                    cx,
                )
                .into_any_element(),
            ));
        }
        for (ix, level) in SHADOW_BLURS.into_iter().enumerate() {
            chips.push((
                4,
                ("ai-bot-shadow-blur", ix).into(),
                say!("影のぼかし {level}px", level),
                blur == level,
                shadowed(
                    shadow.styled(|s| {
                        s.blur = (level != crate::backdrop::SHADOW_BLUR).then_some(level)
                    }),
                ),
                sample(
                    TextHalo {
                        color: base.color.alpha(lit),
                        blur: level,
                        ..base
                    },
                    cx,
                )
                .into_any_element(),
            ));
        }
        let mut groups: Vec<Vec<AnyElement>> = (0..5).map(|_| Vec::new()).collect();
        for (group, id, label, selected, choice, face) in chips {
            let bot_id = bot.id.clone();
            let key = choice.key();
            let label = SharedString::from(label);
            groups[group].push(
                div()
                    .id(id)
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
                    .child(face)
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_bot(
                            &bot_id,
                            BotPatch {
                                background: Some(key.clone()),
                                ..BotPatch::default()
                            },
                            cx,
                        )
                    }))
                    .test_support()
                    .into_any_element(),
            );
        }
        Some(
            row().gap_x_4().gap_y_1().flex_wrap().children(
                groups
                    .into_iter()
                    .map(|group| row().gap_1().children(group)),
            ),
        )
    }

    fn bubble_row(
        &self,
        bot: &AiBot,
        speaker: Speaker,
        centered: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme().clone();
        let bubbles = bot.bubbles();
        let written = Shade::ALL.map(|shade| bubbles.written(speaker, shade));
        let plain = written[1].is_empty() && written[2].is_empty();
        let mut looks: Vec<BubbleLook> = crate::bubbles::choices()
            .into_iter()
            .map(|fill| fill.map(BubbleLook::filled).unwrap_or_default())
            .collect();
        let custom = !plain || !looks.contains(&written[0]);
        let (prefix, icon, label) = match speaker {
            Speaker::Bot => ("ai-bot-bubble-bot", "bot", say!("台詞")),
            Speaker::Me => ("ai-bot-bubble-me", "user", say!("発言"; "me")),
        };
        if custom {
            looks.push(crate::bubbles::look(bot, speaker, cx));
        }
        let (ground, ink) = match speaker {
            Speaker::Bot => (theme.secondary, theme.foreground),
            Speaker::Me => (theme.primary, theme.primary_foreground),
        };
        let count = looks.len();
        let mut swatches = row()
            .flex_basis(px(0.))
            .flex_grow_1()
            .min_w_0()
            .gap_1()
            .flex_wrap()
            .when(centered, |d| d.justify_center());
        for (ix, look) in looks.into_iter().enumerate() {
            let selected = if custom {
                ix + 1 == count
            } else {
                look == written[0]
            };
            let current = custom && ix + 1 == count;
            let colors = crate::bubbles::painted(look, ground, ink, cx);
            let id = bot.id.clone();
            let line = |width: f32| div().w(px(width)).h(px(2.)).rounded_full().bg(colors.text);
            swatches = swatches.child(
                div()
                    .id((prefix, ix))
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
                        col()
                            .relative()
                            .w(px(30.))
                            .h(px(20.))
                            .px(px(6.))
                            .gap(px(3.))
                            .justify_center()
                            .rounded(px(9.))
                            .overflow_hidden()
                            .bg(colors.fill)
                            .border_1()
                            .border_color(colors.border.unwrap_or(theme.border))
                            .child(line(16.))
                            .child(line(10.)),
                    )
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if current {
                            return;
                        }
                        let bubbles = this
                            .bot(&id, cx)
                            .map(|bot| bot.bubbles())
                            .unwrap_or_default()
                            .with(speaker, look);
                        this.set_bot(
                            &id,
                            BotPatch {
                                bubbles: Some(bubbles.key()),
                                ..BotPatch::default()
                            },
                            cx,
                        )
                    }))
                    .test_support(),
            );
        }
        row()
            .gap_1()
            .items_start()
            .child(
                div()
                    .id(prefix)
                    .flex_none()
                    .mt(px(6.))
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.muted_foreground)
                    .child(app_icon(icon).size(px(18.)))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
                    }),
            )
            .child(swatches)
    }

    pub fn bot_looks(&self, bot: &AiBot, cx: &mut Context<Self>) -> AnyElement {
        col()
            .gap_2()
            .child(self.color_row(bot, cx).justify_center())
            .child(self.backdrop_row(bot, cx).justify_center())
            .child(self.backdrop_style_row(bot, cx).justify_center())
            .children(self.shadow_row(bot, cx).map(|row| row.justify_center()))
            .child(self.icon_picker(bot, cx))
            .child(self.bubble_row(bot, Speaker::Bot, true, cx))
            .child(self.bubble_row(bot, Speaker::Me, true, cx))
            .into_any_element()
    }

    pub fn focus_icon_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.bot_icon_query.update(cx, |s, cx| s.focus(window, cx));
    }

    pub fn rename_bot(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        self.set_bot(
            id,
            BotPatch {
                name: Some(name.to_owned()),
                ..BotPatch::default()
            },
            cx,
        );
    }

    fn icon_picker(&self, bot: &AiBot, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let query = self.bot_icon_query.read(cx).value().to_string();
        let found = crate::icons::search(&query, None, &BOT_ICONS, ICONS_SHOWN);
        let custom = if query.trim().is_empty() {
            match crate::db::shared(cx).read(cx).store.custom_icons() {
                Ok(names) => names,
                Err(error) => {
                    return col()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.danger)
                                .child(say!("追加した画像を読めませんでした。{error}", error)),
                        )
                        .into_any_element();
                }
            }
        } else {
            Vec::new()
        };
        let chosen = bot.icon_name().to_owned();
        let mut grid = row().gap_1().flex_wrap();
        let names = custom
            .into_iter()
            .chain(found.into_iter().map(str::to_owned));
        for (ix, name) in names.enumerate() {
            let selected = chosen == name;
            let id = bot.id.clone();
            grid = grid.child(
                div()
                    .id(("ai-bot-icon-choice", ix))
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
                    .child(bot_look::look(
                        ("ai-bot-icon-look", ix),
                        &name,
                        bot.color.as_deref(),
                        PICK_ICON,
                        false,
                        cx,
                    ))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_bot(
                            &id,
                            BotPatch {
                                icon: Some(Some(name.clone())),
                                ..BotPatch::default()
                            },
                            cx,
                        )
                    }))
                    .test_support(),
            );
        }
        col()
            .id("ai-bot-icons")
            .gap_2()
            .p_2()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                row()
                    .gap_1()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.bot_icon_query)
                                .id("ai-bot-icon-search")
                                .aria_label(say!("アイコンを検索")),
                        ),
                    )
                    .child(feel::gloss(
                        button("ai-bot-icon-image")
                            .icon(app_icon("image-plus"))
                            .ghost()
                            .large()
                            .tooltip(say!("画像を追加"))
                            .on_click(cx.listener({
                                let id = bot.id.clone();
                                move |this, _, window, cx| this.add_bot_image(&id, window, cx)
                            })),
                    )),
            )
            .children(self.bots_error(cx))
            .child(grid)
            .drag_over::<ExternalPaths>(crate::render::drop_tint)
            .on_drop(cx.listener({
                let id = bot.id.clone();
                move |this, paths: &ExternalPaths, _, cx| {
                    if let Some(path) = paths.paths().first() {
                        this.add_bot_image_file(&id, path, cx);
                    }
                }
            }))
            .test_support()
            .into_any_element()
    }
}
