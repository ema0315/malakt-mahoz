use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::advice::Advice;
use malakt_core::bots::AiBot;
use malakt_core::repeat;
use malakt_core::routine::{Routine, RoutinePatch};
use malakt_core::task_events::TaskEventKind;
use malakt_core::Store;
use malakt_words::say;

use super::skills::workspace_tree;
use super::{
    col, fold_mark, name_input, name_label, newer, px, row, AiSettings, Whose, CONTROL_WIDTH,
};
use crate::feel::{self, Lit};
use crate::render::app_icon;
use crate::repeat_view::{repeat_menu, Pick};

const LABEL_WIDTH: Pixels = px(88.);

fn field(label: &'static str, value: impl IntoElement, cx: &App) -> Div {
    row()
        .gap_2()
        .items_start()
        .child(crate::render::field_name(label, LABEL_WIDTH, cx))
        .child(div().flex_1().min_w_0().flex().child(value))
}

fn trigger_label(r: &Routine, cx: &App) -> String {
    let watches = crate::plugins::get(cx).watches();
    match watches.into_iter().find(|(key, _)| *key == r.watch) {
        Some((_, watch)) => say!("{watch} の変化", watch),
        None => r.trigger_label(),
    }
}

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
    pub fn show_routines(&mut self, scope: Option<String>, cx: &mut Context<Self>) {
        if self.routines_scope != scope {
            self.routines_scope = scope;
            self.routine_open = None;
        }
        self.routines_error = None;
        cx.notify();
    }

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

    pub fn add_routine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_open_routine(cx) {
            return;
        }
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
        self.write_routines(cx, |s| s.retry_advice(&r.id));
        self.session.update(cx, |s, cx| s.want_saved_models(cx));
        let (name, prompt) = (r.name.clone(), r.prompt.clone());
        self.routine_loaded = (name.clone(), prompt.clone());
        self.routine_name
            .update(cx, |i, cx| i.set_value(name, window, cx));
        self.show_routine_branch(r, window, cx);
        self.routine_prompt
            .update(cx, |i, cx| i.set_value(prompt, window, cx));
        self.session.update(cx, |s, cx| {
            if let Some(choice) = s.routine_choice(&r.id) {
                s.want_choice_models(&choice, false, cx);
            }
        });
        cx.notify();
    }

    pub fn toggle_routine(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let same = self.routine_open.as_deref() == Some(id);
        if !self.save_open_routine(cx) {
            return;
        }
        if same {
            self.routine_open = None;
            cx.notify();
            return;
        }
        if let Some(r) = self.routine(id, cx) {
            self.open_routine_now(&r, window, cx);
        }
    }

    pub(super) fn save_open_routine(&mut self, cx: &mut Context<Self>) -> bool {
        self.save_routine_name(cx) && self.save_routine_branch(cx) && self.save_routine_prompt(cx)
    }

    fn show_routine_branch(&mut self, r: &Routine, window: &mut Window, cx: &mut Context<Self>) {
        self.routine_branch_loaded = (r.repo.clone(), r.branch.clone());
        let (repo, branch) = self.routine_branch_loaded.clone();
        self.routine_repo
            .update(cx, |i, cx| i.set_value(repo, window, cx));
        self.routine_branch
            .update(cx, |i, cx| i.set_value(branch, window, cx));
    }

    pub(super) fn save_routine_branch(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(r) = self
            .routine_open
            .clone()
            .and_then(|id| self.routine(&id, cx))
        else {
            return true;
        };
        let repo = self.routine_repo.read(cx).value().trim().to_owned();
        let branch = self.routine_branch.read(cx).value().trim().to_owned();
        let (repo_loaded, branch_loaded) = self.routine_branch_loaded.clone();
        let patch = RoutinePatch {
            repo: (repo != repo_loaded && repo != r.repo).then(|| repo.clone()),
            branch: (branch != branch_loaded && branch != r.branch).then(|| branch.clone()),
            ..RoutinePatch::default()
        };
        if patch == RoutinePatch::default() {
            return true;
        }
        let saved = self.patch_routine(&r.id, patch, cx);
        if saved {
            self.routine_branch_loaded = (repo, branch);
        }
        saved
    }

    pub(super) fn save_routine_name(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(r) = self
            .routine_open
            .clone()
            .and_then(|id| self.routine(&id, cx))
        else {
            return true;
        };
        let name = self.routine_name.read(cx).value().trim().to_owned();
        if name.is_empty() || name == r.name || name == self.routine_loaded.0.trim() {
            return true;
        }
        let patch = RoutinePatch {
            name: Some(name.clone()),
            ..RoutinePatch::default()
        };
        let saved = self.patch_routine(&r.id, patch, cx);
        if saved {
            self.routine_loaded.0 = name;
        }
        saved
    }

    pub(super) fn save_routine_prompt(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(r) = self
            .routine_open
            .clone()
            .and_then(|id| self.routine(&id, cx))
        else {
            return true;
        };
        let prompt = self.routine_prompt.read(cx).value().to_string();
        if prompt.trim() == r.prompt || prompt.trim() == self.routine_loaded.1.trim() {
            return true;
        }
        let patch = RoutinePatch {
            prompt: Some(prompt.clone()),
            ..RoutinePatch::default()
        };
        let saved = self.patch_routine(&r.id, patch, cx);
        if saved {
            self.routine_loaded.1 = prompt;
        }
        saved
    }

    pub(super) fn reload_open_routine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self
            .routine_open
            .clone()
            .and_then(|id| self.routine(&id, cx))
        else {
            return;
        };
        let shown = self.routine_name.read(cx).value();
        if let Some(name) = newer(&shown, &mut self.routine_loaded.0, r.name) {
            self.routine_name
                .update(cx, |i, cx| i.set_value(name, window, cx));
        }
        let shown = self.routine_repo.read(cx).value();
        if let Some(repo) = newer(&shown, &mut self.routine_branch_loaded.0, r.repo) {
            self.routine_repo
                .update(cx, |i, cx| i.set_value(repo, window, cx));
        }
        let shown = self.routine_branch.read(cx).value();
        if let Some(branch) = newer(&shown, &mut self.routine_branch_loaded.1, r.branch) {
            self.routine_branch
                .update(cx, |i, cx| i.set_value(branch, window, cx));
        }
        let shown = self.routine_prompt.read(cx).value();
        if let Some(prompt) = newer(&shown, &mut self.routine_loaded.1, r.prompt) {
            self.routine_prompt
                .update(cx, |i, cx| i.set_value(prompt, window, cx));
        }
    }

    pub fn cancel_routine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_keys(window, cx);
        if self.stop_fitting(cx) {
            return;
        }
        let Some(id) = self.routine_open.take() else {
            cx.propagate();
            return;
        };
        if let Some(r) = self.routine(&id, cx) {
            self.show_routine_branch(&r, window, cx);
            self.routine_name
                .update(cx, |i, cx| i.set_value(r.name, window, cx));
            self.routine_prompt
                .update(cx, |i, cx| i.set_value(r.prompt, window, cx));
        }
        self.routines_error = None;
        cx.notify();
    }

    fn patch_routine(&mut self, id: &str, patch: RoutinePatch, cx: &mut Context<Self>) -> bool {
        let id = id.to_owned();
        let now = malakt_core::view::now();
        self.write_routines(cx, |s| {
            let changed = s.update_routine(&id, &patch, &now)?;
            s.want_advice(&changed)
        })
        .is_some()
    }

    fn delete_routine(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.routine_open.as_deref() == Some(id) {
            self.routine_open = None;
        }
        let id = id.to_owned();
        self.write_routines(cx, |s| s.delete_routine(&id));
    }

    pub fn run_routine_now(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.routine_open.as_deref() == Some(id) && !self.save_open_routine(cx) {
            return;
        }
        let result = self.session.update(cx, |s, cx| s.run_routine_now(id, cx));
        self.routines_error = result.err().map(SharedString::from);
        cx.notify();
    }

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
                    .child(say!("ルーティンを読めませんでした: {error}", error))
                    .into_any_element();
            }
        };
        let tree = workspace_tree(&workspaces);
        let shown: SharedString = match &scope {
            None => say!("未所属").into(),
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
            .w_full()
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
                    let choices = std::iter::once((None, say!("未所属").to_owned(), 0)).chain(
                        tree.iter()
                            .map(|(w, depth)| (Some(w.id.clone()), w.name.clone(), *depth)),
                    );
                    for (id, name, depth) in choices {
                        let settings = settings.clone();
                        let checked = id == scope;
                        let label = format!("{}{name}", "　".repeat(depth));
                        menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                            move |_, _, cx| {
                                let _ = settings.update(cx, |this, cx| {
                                    if this.save_open_routine(cx) {
                                        this.show_routines(id.clone(), cx)
                                    }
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
                .tooltip(say!("ルーティンを追加"))
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.add_routine(window, cx))),
        );
        let top = row()
            .gap_1()
            .when(picker, |d| {
                d.child(div().w(CONTROL_WIDTH).min_w_0().child(scope_menu))
            })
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
        let name = if open {
            name_input(
                &self.routine_name,
                "routine-name",
                say!("ルーティンの名前"),
                &theme,
            )
        } else {
            div()
                .flex_1()
                .min_w(px(96.))
                .child(name_label(
                    r.name.clone(),
                    r.enabled,
                    theme.muted_foreground,
                ))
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
            .aria_expanded(open)
            .flex_1()
            .min_w_0()
            .gap_2()
            .py_1()
            .cursor_pointer()
            .child(fold_mark(
                ("routine-fold", ix),
                open,
                theme.muted_foreground,
            ))
            .child(name)
            .when(!open, |d| {
                d.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child([bot_name.to_string(), trigger_label(r, cx)].join(say!("・"))),
                )
            })
            .on_click(cx.listener({
                let id = id.clone();
                move |this, _: &ClickEvent, window, cx| {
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
        let settings = cx.entity().downgrade();
        let enabled = r.enabled;
        let state = button(("routine-state", ix))
            .ghost()
            .xsmall()
            .label(if enabled {
                say!("有効")
            } else {
                say!("停止"; "state")
            })
            .when(!enabled, |b| b.text_color(theme.muted_foreground))
            .dropdown_caret(true)
            .tooltip(say!("状態"))
            .pop_menu({
                let (settings, id) = (settings.clone(), id.clone());
                move |mut menu, _, _| {
                    for (label, on) in [(say!("有効"), true), (say!("停止"; "state"), false)] {
                        let settings = settings.clone();
                        let id = id.clone();
                        menu =
                            menu.item(PopupMenuItem::new(label).checked(on == enabled).on_click(
                                move |_, _, cx| {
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
                .child(crate::shimmer::shimmer(say!("実行中"), cx))
                .test_support()
                .into_any_element()
        } else {
            feel::gloss(quiet(
                button(("routine-run", ix))
                    .icon(app_icon("play"))
                    .tooltip(say!("今すぐ実行"))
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
                .tooltip(say!("削除"))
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

        let pick_ai: super::choice::PickChoice = std::rc::Rc::new({
            let (settings, id) = (settings.clone(), id.clone());
            move |choice, cx: &mut App| {
                let _ = settings.update(cx, |this, cx| {
                    this.session.update(cx, |s, cx| {
                        s.set_routine_choice(&id, choice.clone(), cx);
                        if let Some(choice) = choice {
                            s.want_choice_models(&choice, false, cx);
                        }
                    });
                    cx.notify();
                });
            }
        });
        let session = self.session.read(cx);
        let ai = super::choice::buttons(
            [
                "routine-service",
                "routine-model",
                "routine-effort",
                "routine-shell",
                "routine-models",
                "routine-models-fault",
            ],
            &self.session,
            session.routine_choice(&r.id),
            Some(say!("bot の AI")),
            (
                pick_ai,
                self.set_up_from_menu(Whose::Routine(id.clone()), cx),
            ),
            cx,
        );

        let pick: Pick = std::rc::Rc::new({
            let (settings, id) = (settings.clone(), id.clone());
            move |change, cx| {
                let _ = settings.update(cx, |this, cx| {
                    let patch = this.routine(&id, cx).map(|r| RoutinePatch {
                        rule: change(&r.rule),
                        ..RoutinePatch::default()
                    });
                    if let Some(patch) = patch {
                        this.patch_routine(&id, patch, cx);
                    }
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
                        .accessibility_label(say!("いつ: {value}", value = r.rule.label()))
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
                            gpui_kit::component::tooltip::Tooltip::new(say!("次に実行する日時"))
                                .build(window, cx)
                        })
                        .test_support(),
                )
            });

        let hooked = r.hook;
        let toggle = crate::render::on_off(
            hooked,
            Switch::new("routine-hook")
                .checked(hooked)
                .on_click(cx.listener({
                    let id = r.id.clone();
                    move |this, on: &bool, _, cx| {
                        let patch = RoutinePatch {
                            hook: Some(*on),
                            ..RoutinePatch::default()
                        };
                        this.patch_routine(&id, patch, cx);
                    }
                })),
            cx,
        );
        let path = format!("/webhook/{}", r.id);
        let webhook = row().gap_2().min_w_0().child(toggle).when(hooked, |d| {
            let path = path.clone();
            d.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(path.clone()),
            )
            .child(feel::gloss(
                button("routine-hook-copy")
                    .icon(app_icon("copy"))
                    .tooltip(say!("URL をコピー"))
                    .ghost()
                    .xsmall()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let saved = crate::mcp_http::config(&crate::db::shared(cx).read(cx).store);
                        let (host, saved) = saved.map_or_else(
                            |_| {
                                (
                                    malakt_core::mcp_config::USUAL_HOST.to_owned(),
                                    crate::mcp_http::DEFAULT_PORT,
                                )
                            },
                            |c| (c.host, c.port),
                        );
                        let port = crate::mcp_http::port(cx).unwrap_or(saved);
                        let url = malakt_core::mcp_config::reach_url(
                            &host,
                            port,
                            &format!("{path}?key="),
                        );
                        cx.write_to_clipboard(ClipboardItem::new_string(url));
                    })),
            ))
        });
        let watches = crate::plugins::get(cx).watches();
        let watch_shown: SharedString = match watches.iter().find(|(key, _)| *key == r.watch) {
            Some((_, title)) => title.clone().into(),
            None if r.watch.is_empty() => say!("なし").into(),
            None => r.watch.clone().into(),
        };
        let watchable = !watches.is_empty() || !r.watch.is_empty();
        let watch = div().flex().child(
            button("routine-watch")
                .accessibility_label(say!("プラグイン: {value}", value = watch_shown))
                .outline()
                .small()
                .child(menu_face("puzzle", watch_shown, cx))
                .pop_menu({
                    let (settings, id, chosen) = (settings.clone(), id.clone(), r.watch.clone());
                    move |menu, _, _| {
                        let none = std::iter::once((String::new(), say!("なし").into()));
                        none.chain(watches.clone())
                            .fold(menu, |menu, (key, title)| {
                                let (settings, id) = (settings.clone(), id.clone());
                                menu.item(
                                    PopupMenuItem::new(title).checked(key == chosen).on_click(
                                        move |_, _, cx| {
                                            let patch = RoutinePatch {
                                                watch: Some(key.clone()),
                                                ..RoutinePatch::default()
                                            };
                                            let _ = settings.update(cx, |this, cx| {
                                                this.patch_routine(&id, patch, cx);
                                            });
                                        },
                                    ),
                                )
                            })
                    }
                }),
        );
        let watched = {
            let (settings, id) = (settings.clone(), id.clone());
            let now = r.task;
            let shown = now.map_or_else(|| say!("なし").to_string(), |kind| kind.label());
            div().flex().child(
                button("routine-task")
                    .accessibility_label(say!("タスク: {value}", value = shown))
                    .outline()
                    .small()
                    .child(menu_face("list-todo", shown.into(), cx))
                    .pop_menu(move |mut menu, _, _| {
                        let choices = [
                            None,
                            Some(TaskEventKind::Added),
                            Some(TaskEventKind::Completed),
                        ];
                        for choice in choices {
                            let (settings, id) = (settings.clone(), id.clone());
                            let text = choice
                                .map_or_else(|| say!("なし").to_string(), TaskEventKind::label);
                            menu = menu.item(
                                PopupMenuItem::new(text).checked(choice == now).on_click(
                                    move |_, _, cx| {
                                        let _ = settings.update(cx, |this, cx| {
                                            this.patch_routine(
                                                &id,
                                                RoutinePatch {
                                                    task: Some(choice),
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
                    }),
            )
        };
        let repo = div().id("routine-repo").flex_1().min_w_0().child(
            Input::new(&self.routine_repo)
                .aria_label(say!("リポジトリ"))
                .small()
                .bg(theme.background),
        );
        let branch = div().id("routine-branch").flex_1().min_w_0().child(
            Input::new(&self.routine_branch)
                .aria_label(say!("ブランチ"))
                .small()
                .bg(theme.background),
        );
        let repo = repo.test_support();
        let branch = branch.test_support();
        let prompt = div()
            .id("routine-prompt")
            .flex_1()
            .min_w_0()
            .child(
                Textarea::new(&self.routine_prompt)
                    .aria_label(say!("bot への指示"))
                    .small()
                    .bg(theme.background),
            )
            .test_support();
        let advice = crate::db::shared(cx)
            .read(cx)
            .store
            .advice(r)
            .ok()
            .flatten();
        col()
            .id("routine-fields")
            .gap_2()
            .px_3()
            .pb_3()
            .pt_1()
            .child(field("bot", bot, cx))
            .child(field("AI", ai, cx))
            .when(r.timed(), |d| d.child(field(say!("いつ"), when, cx)))
            .child(field(say!("タスク"), watched, cx))
            .when(watchable && !r.hook, |d| {
                d.child(field(say!("プラグイン"), watch, cx))
            })
            .when(!r.hook && r.watch.is_empty() && r.task.is_none(), |d| {
                d.child(field(say!("リポジトリ"), repo, cx)).child(field(
                    say!("ブランチ"),
                    branch,
                    cx,
                ))
            })
            .child(field("Webhook", webhook, cx))
            .child(field(say!("指示"), prompt, cx))
            .when_some(advice, |d, advice| {
                d.child(self.advice_fields(&r.id, advice, cx))
            })
    }

    fn advice_fields(&self, id: &str, advice: Advice, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let text = |text: String| div().flex_1().min_w_0().text_sm().child(text);
        let take = button("routine-advice-take")
            .outline()
            .small()
            .label(say!("直す"))
            .on_click(cx.listener({
                let id = id.to_owned();
                move |this, _, _, cx| {
                    if this.save_open_routine(cx) {
                        let now = malakt_core::view::now();
                        this.write_routines(cx, |s| s.take_advice(&id, &now));
                    }
                }
            }));
        let close = button("routine-advice-close")
            .ghost()
            .small()
            .label(say!("閉じる"))
            .on_click(cx.listener({
                let id = id.to_owned();
                move |this, _, _, cx| {
                    this.write_routines(cx, |s| s.close_advice(&id));
                }
            }));
        col()
            .id("routine-advice")
            .gap_2()
            .child(field(say!("起こりうること"), text(advice.risk), cx))
            .child(field(
                say!("指示の案"),
                text(advice.fix).text_color(muted),
                cx,
            ))
            .child(row().gap_2().justify_end().child(take).child(close))
            .test_support()
    }
}
