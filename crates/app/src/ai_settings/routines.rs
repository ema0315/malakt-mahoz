//! bot のルーティンの一覧。未所属（どのワークスペースにも入れない）と、ワークスペースごと。
//!
//! 「＋」で「新規ルーティン」を足し、その場で名前を書く。行を押すと開き、bot・いつ・指示を
//! その場で変えられる。名前と指示は Enter かほかの場所を押すと保存し（指示は Shift+Enter で改行）、
//! Esc で書きかけを捨てて閉じる。▶ は時刻を待たずに 1 回実行する。

use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::bots::AiBot;
use malakt_core::repeat::{self, Rule};
use malakt_core::routine::{Routine, RoutinePatch};
use malakt_core::Store;

use super::rules::workspace_tree;
use super::{col, px, row, AiSettings, CONTROL_WIDTH};
use crate::feel::{self, Lit};
use crate::render::app_icon;
use crate::repeat_view::{repeat_menu, Pick};

/// 開いた行の、項目名の幅。
const LABEL_WIDTH: Pixels = px(88.);

/// 項目名と値の 1 行。
fn field(label: &'static str, value: impl IntoElement, cx: &App) -> Div {
    row()
        .gap_2()
        .items_start()
        .child(
            div()
                .w(LABEL_WIDTH)
                .flex_none()
                .pt_1()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(div().flex_1().min_w_0().flex().child(value))
}

/// メニューを開く、値を出したボタンの中身。
fn menu_face(icon: &'static str, text: SharedString, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    row()
        .min_w_0()
        .gap_2()
        .child(app_icon(icon).small().text_color(muted))
        .child(div().min_w_0().truncate().child(text))
        .child(app_icon("chevron-down").small().text_color(muted))
}

impl AiSettings {
    /// ルーティンの一覧で見る場所を変える。`None` は未所属。
    pub fn show_routines(&mut self, scope: Option<String>, cx: &mut Context<Self>) {
        if self.routines_scope != scope {
            self.routines_scope = scope;
            self.routine_open = None;
        }
        self.routines_error = None;
        cx.notify();
    }

    /// データベースを変える。1 回の操作を、元に戻す 1 つの段にする。失敗したら、一覧の下に理由を出す。
    fn write_routines<R>(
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
                self.routines_error = None;
                cx.notify();
                Some(value)
            }
            Err(error) => {
                self.routines_error = Some(error.to_string().into());
                cx.notify();
                None
            }
        }
    }

    fn routine(&self, id: &str, cx: &App) -> Option<Routine> {
        crate::db::shared(cx).read(cx).store.routine(id).ok()
    }

    /// 「新規ルーティン」を足して開き、名前を全部選んで書けるようにする。bot は今話している bot。
    pub fn add_routine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_open_routine(cx);
        let scope = self.routines_scope.clone();
        let bot = self.session.read(cx).bot.clone();
        let now = malakt_core::view::now();
        let Some(made) = self.write_routines(cx, |s| {
            let bot = s.ai_bot_or_main(bot.as_deref())?.id;
            s.create_routine(scope.as_deref(), Some(&bot), "", None, &now)
        }) else {
            return;
        };
        self.open_routine_now(&made, window, cx);
        let input = self.routine_name.clone();
        // メニューやボタンからフォーカスが戻ったあとに移す
        cx.defer_in(window, move |this, window, cx| {
            if this.routine_open.is_none() {
                return;
            }
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        });
    }

    fn open_routine_now(&mut self, r: &Routine, window: &mut Window, cx: &mut Context<Self>) {
        self.routine_open = Some(r.id.clone());
        let (name, prompt) = (r.name.clone(), r.prompt.clone());
        self.routine_name
            .update(cx, |i, cx| i.set_value(name, window, cx));
        self.routine_prompt
            .update(cx, |i, cx| i.set_value(prompt, window, cx));
        cx.notify();
    }

    /// 行を押した。閉じているなら開き、開いているなら保存して閉じる。
    pub fn toggle_routine(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let same = self.routine_open.as_deref() == Some(id);
        self.save_open_routine(cx);
        if same {
            self.routine_open = None;
            cx.notify();
            return;
        }
        if let Some(r) = self.routine(id, cx) {
            self.open_routine_now(&r, window, cx);
        }
    }

    pub(super) fn save_open_routine(&mut self, cx: &mut Context<Self>) {
        self.save_routine_name(cx);
        self.save_routine_prompt(cx);
    }

    /// 書いた名前を保存する。空にしたときと変えていないときは、今の名前のまま。
    pub(super) fn save_routine_name(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self
            .routine_open
            .clone()
            .and_then(|id| self.routine(&id, cx))
        else {
            return;
        };
        let name = self.routine_name.read(cx).value().trim().to_owned();
        if name.is_empty() || name == r.name {
            return;
        }
        self.patch_routine(
            &r.id,
            RoutinePatch {
                name: Some(name),
                ..RoutinePatch::default()
            },
            cx,
        );
    }

    pub(super) fn save_routine_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self
            .routine_open
            .clone()
            .and_then(|id| self.routine(&id, cx))
        else {
            return;
        };
        let prompt = self.routine_prompt.read(cx).value().to_string();
        if prompt.trim() == r.prompt {
            return;
        }
        self.patch_routine(
            &r.id,
            RoutinePatch {
                prompt: Some(prompt),
                ..RoutinePatch::default()
            },
            cx,
        );
    }

    /// Esc。書きかけの名前と指示を捨てて、閉じる。
    pub fn cancel_routine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.routine_open.take() else {
            return;
        };
        if let Some(r) = self.routine(&id, cx) {
            self.routine_name
                .update(cx, |i, cx| i.set_value(r.name, window, cx));
            self.routine_prompt
                .update(cx, |i, cx| i.set_value(r.prompt, window, cx));
        }
        self.routines_error = None;
        cx.notify();
    }

    fn patch_routine(&mut self, id: &str, patch: RoutinePatch, cx: &mut Context<Self>) {
        let id = id.to_owned();
        let now = malakt_core::view::now();
        self.write_routines(cx, |s| s.update_routine(&id, &patch, &now));
    }

    fn delete_routine(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.routine_open.as_deref() == Some(id) {
            self.routine_open = None;
        }
        let id = id.to_owned();
        self.write_routines(cx, |s| s.delete_routine(&id));
    }

    /// 時刻を待たずに、今 1 回実行する。書きかけの指示は先に保存する。
    pub fn run_routine_now(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.routine_open.as_deref() == Some(id) {
            self.save_open_routine(cx);
            if self.routines_error.is_some() {
                return;
            }
        }
        let result = self.session.update(cx, |s, cx| s.run_routine_now(id, cx));
        self.routines_error = result.err().map(SharedString::from);
        cx.notify();
    }

    /// ルーティンの一覧。`picker` のときは、上に場所（未所属かワークスペース）を選ぶボタンを出す。
    pub fn routines_editor(&self, picker: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let store = &crate::db::shared(cx).read(cx).store;
        let scope = self.routines_scope.clone();
        let loaded = store.workspaces().and_then(|all| {
            let scope = scope.filter(|id| all.iter().any(|w| &w.id == id));
            let list = store.routines(scope.as_deref())?;
            Ok((all, scope, list, store.ai_bots()?))
        });
        let (workspaces, scope, list, bots) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                return div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(format!("ルーティンを読めませんでした: {error}"))
                    .into_any_element();
            }
        };
        let tree = workspace_tree(&workspaces);
        let shown: SharedString = match &scope {
            None => "未所属".into(),
            Some(id) => tree
                .iter()
                .find(|(w, _)| &w.id == id)
                .map(|(w, _)| w.name.clone())
                .unwrap_or_default()
                .into(),
        };
        let settings = cx.entity().downgrade();
        let scope_menu = button("routines-scope")
            .outline()
            .w(CONTROL_WIDTH)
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
            .pop_menu({
                let scope = scope.clone();
                move |mut menu, _, _| {
                    let choices = std::iter::once((None, "未所属".to_owned(), 0)).chain(
                        tree.iter()
                            .map(|(w, depth)| (Some(w.id.clone()), w.name.clone(), *depth)),
                    );
                    for (id, name, depth) in choices {
                        let settings = settings.clone();
                        let checked = id == scope;
                        // サブワークスペースは、深さの分だけ下げて出す
                        let label = format!("{}{name}", "　".repeat(depth));
                        menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                            move |_, _, cx| {
                                // 設定を閉じたあとなら、反映する先がない
                                let _ = settings.update(cx, |this, cx| {
                                    this.save_open_routine(cx);
                                    this.show_routines(id.clone(), cx)
                                });
                            },
                        ));
                    }
                    menu
                }
            });
        let add = feel::gloss(
            button("routine-add")
                .icon(app_icon("plus"))
                .tooltip("ルーティンを追加")
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.add_routine(window, cx))),
        );
        let top = row()
            .gap_1()
            .when(picker, |d| d.child(scope_menu))
            .child(div().flex_1())
            .child(add);

        let running: Vec<String> = self
            .session
            .read(cx)
            .running_routines()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut rows = col()
            .id("routines")
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .overflow_hidden();
        for (ix, r) in list.iter().enumerate() {
            let busy = running.iter().any(|name| name == &r.name);
            rows = rows.child(self.routine_row(ix, r, &bots, busy, cx));
        }
        col()
            .w_full()
            .gap_2()
            .child(top)
            .when(!list.is_empty(), |d| d.child(rows.test_support()))
            .when_some(self.routines_error.clone(), |d, error| {
                d.child(
                    div()
                        .id("routines-error")
                        .text_xs()
                        .text_color(theme.danger)
                        .child(error)
                        .test_support(),
                )
            })
            .into_any_element()
    }

    fn routine_row(
        &self,
        ix: usize,
        r: &Routine,
        bots: &[AiBot],
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let open = self.routine_open.as_deref() == Some(r.id.as_str());
        let id = r.id.clone();
        let group = SharedString::from(format!("routine-{ix}"));
        // 名前のところ。開いているときは、同じ大きさ・位置のまま入力欄になる
        let name = if open {
            div()
                .flex_1()
                .min_w_0()
                .ml(px(-8.))
                // 右は、隣の選択やボタンとの間を空ける
                .mr_1()
                .child(
                    Input::new(&self.routine_name)
                        .id("routine-name")
                        .aria_label("ルーティンの名前")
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
                .when(!r.enabled, |d| d.text_color(theme.muted_foreground))
                .child(r.name.clone())
                .into_any_element()
        };
        let bot_name: SharedString = bots
            .iter()
            .find(|b| b.id == r.bot_id)
            .map(|b| b.name.clone())
            .unwrap_or_default()
            .into();
        let head = row()
            .id(("routine", ix))
            .flex_1()
            .min_w_0()
            .gap_2()
            .py_1()
            .cursor_pointer()
            .child(
                div()
                    .id(("routine-fold", ix))
                    .flex_none()
                    .child(
                        app_icon(if open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        })
                        .small()
                        .text_color(theme.muted_foreground),
                    )
                    .test_support(),
            )
            .child(name)
            .when(!open, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{bot_name}・{}", r.rule.label())),
                )
            })
            .on_click(cx.listener({
                let id = id.clone();
                move |this, _: &ClickEvent, window, cx| {
                    // 開いている間に名前の欄を押したときは、書き続ける
                    if this.routine_open.as_deref() == Some(id.as_str())
                        && this
                            .routine_name
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window)
                    {
                        return;
                    }
                    this.toggle_routine(&id, window, cx)
                }
            }))
            .test_support();
        // 動いているかを文字で出し、メニューで選び直す。スイッチだけでは、色でしか分からない
        let settings = cx.entity().downgrade();
        let enabled = r.enabled;
        let state = button(("routine-state", ix))
            .ghost()
            .xsmall()
            .label(if enabled { "有効" } else { "停止" })
            .when(!enabled, |b| b.text_color(theme.muted_foreground))
            .dropdown_caret(true)
            .tooltip("状態")
            .pop_menu({
                let (settings, id) = (settings.clone(), id.clone());
                move |mut menu, _, _| {
                    for (label, on) in [("有効", true), ("停止", false)] {
                        let settings = settings.clone();
                        let id = id.clone();
                        menu =
                            menu.item(PopupMenuItem::new(label).checked(on == enabled).on_click(
                                move |_, _, cx| {
                                    // 設定を閉じたあとなら、反映する先がない
                                    let _ = settings.update(cx, |this, cx| {
                                        this.patch_routine(
                                            &id,
                                            RoutinePatch {
                                                enabled: Some(on),
                                                ..RoutinePatch::default()
                                            },
                                            cx,
                                        )
                                    });
                                },
                            ));
                    }
                    menu
                }
            });
        // 乗せたときと、開いているときだけ見せる
        let quiet = |b: gpui_kit::component::button::Button| {
            b.when(!open, |b| {
                b.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
            })
        };
        let run = if busy {
            div()
                .id(("routine-running", ix))
                .flex_none()
                .px_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("実行中")
                .test_support()
                .into_any_element()
        } else {
            feel::gloss(quiet(
                button(("routine-run", ix))
                    .icon(app_icon("play"))
                    .tooltip("今すぐ実行")
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener({
                        let id = id.clone();
                        move |this, _, _, cx| this.run_routine_now(&id, cx)
                    })),
            ))
            .into_any_element()
        };
        let delete = quiet(
            button(("routine-delete", ix))
                .icon(app_icon("trash"))
                .tooltip("削除")
                .ghost()
                .xsmall()
                .on_click(cx.listener({
                    let id = id.clone();
                    move |this, _, _, cx| this.delete_routine(&id, cx)
                })),
        );
        let line = row()
            .group(group.clone())
            .gap_1()
            .px_3()
            .min_h(px(36.))
            .lit(theme.muted, cx)
            .child(head)
            .child(state)
            .child(run)
            .child(feel::gloss(delete));
        col()
            .when(ix > 0, |d| d.border_t_1().border_color(theme.border))
            .when(open, |d| d.bg(theme.accent.opacity(0.4)))
            .child(line)
            .when(open, |d| d.child(self.routine_fields(r, bots, cx)))
            // Esc は、書きかけを捨てて閉じる。設定のウィンドウは閉じない
            .on_action(
                cx.listener(|this, _: &crate::Dismiss, window, cx| this.cancel_routine(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                    this.cancel_routine(window, cx)
                }),
            )
            .into_any_element()
    }

    /// 開いたルーティンの、bot・いつ・指示。
    fn routine_fields(
        &self,
        r: &Routine,
        bots: &[AiBot],
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let settings = cx.entity().downgrade();
        let id = r.id.clone();

        let current_bot = bots.iter().find(|b| b.id == r.bot_id);
        let bot_name: SharedString = current_bot
            .map(|b| b.name.clone())
            .unwrap_or_default()
            .into();
        let choices: Vec<(String, String)> = bots
            .iter()
            .map(|b| (b.id.clone(), b.name.clone()))
            .collect();
        let bot = div().flex().child(
            button("routine-bot")
                .accessibility_label(format!("bot: {bot_name}"))
                .outline()
                .small()
                .child(menu_face("bot-message-square", bot_name, cx))
                .pop_menu({
                    let (settings, id, picked) = (settings.clone(), id.clone(), r.bot_id.clone());
                    move |mut menu, _, _| {
                        for (bot_id, name) in &choices {
                            let (settings, id, bot_id) =
                                (settings.clone(), id.clone(), bot_id.clone());
                            let checked = bot_id == picked;
                            menu = menu.item(
                                PopupMenuItem::new(name.clone()).checked(checked).on_click(
                                    move |_, _, cx| {
                                        // 設定を閉じたあとなら、反映する先がない
                                        let _ = settings.update(cx, |this, cx| {
                                            this.patch_routine(
                                                &id,
                                                RoutinePatch {
                                                    bot_id: Some(bot_id.clone()),
                                                    ..RoutinePatch::default()
                                                },
                                                cx,
                                            )
                                        });
                                    },
                                ),
                            );
                        }
                        menu
                    }
                }),
        );

        // 使う AI。選ばなければ、その bot の AI で動く
        let pick_ai: super::choice::PickChoice = std::rc::Rc::new({
            let (settings, id) = (settings.clone(), id.clone());
            move |choice, cx: &mut App| {
                // 設定を閉じたあとなら、反映する先がない
                let _ = settings.update(cx, |this, cx| {
                    this.session
                        .update(cx, |s, cx| s.set_routine_choice(&id, choice, cx));
                    cx.notify();
                });
            }
        });
        let session = self.session.read(cx);
        let ai = super::choice::buttons(
            ["routine-service", "routine-model", "routine-effort"],
            session,
            session.routine_choice(&r.id),
            Some("bot の AI"),
            pick_ai,
        );

        let pick: Pick = std::rc::Rc::new({
            let (settings, id) = (settings.clone(), id.clone());
            move |rule: Option<Rule>, cx: &mut App| {
                let Some(rule) = rule else {
                    return;
                };
                // 設定を閉じたあとなら、反映する先がない
                let _ = settings.update(cx, |this, cx| {
                    this.patch_routine(
                        &id,
                        RoutinePatch {
                            rule: Some(rule),
                            ..RoutinePatch::default()
                        },
                        cx,
                    )
                });
            }
        });
        let current = r.rule.clone();
        let when = row()
            .gap_2()
            .flex_wrap()
            .child(
                div().flex().child(
                    button("routine-rule")
                        .accessibility_label(format!("いつ: {}", r.rule.label()))
                        .outline()
                        .small()
                        .child(menu_face("repeat", r.rule.label().into(), cx))
                        .pop_menu(move |menu, window, cx| {
                            repeat_menu(menu, &pick, &current, Some(&current), false, window, cx)
                        }),
                ),
            )
            .when(r.enabled, |d| {
                d.child(
                    div()
                        .id("routine-next")
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(repeat::next_label(&r.next_at))
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("次に実行する日時")
                                .build(window, cx)
                        })
                        .test_support(),
                )
            });

        let prompt = div()
            .id("routine-prompt")
            .flex_1()
            .min_w_0()
            .child(
                Textarea::new(&self.routine_prompt)
                    .aria_label("bot への指示")
                    .small()
                    .bg(theme.background),
            )
            .test_support();
        col()
            .id("routine-fields")
            .gap_2()
            .px_3()
            .pb_3()
            .pt_1()
            .child(field("bot", bot, cx))
            .child(field("AI", ai, cx))
            .child(field("いつ", when, cx))
            .child(field("指示", prompt, cx))
    }
}
