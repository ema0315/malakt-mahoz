use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::catch::{CatchPatch, CatchRule, DEFAULT_PROMPT};
use malakt_core::Store;
use malakt_words::{mark, say};

use super::{col, delete_button, fold_mark, name_input, name_label, newer, px, row, AiSettings};
use crate::catch::{Cmd, State};
use crate::feel::{self, Lit};
use crate::render::app_icon;

const LABEL_WIDTH: Pixels = px(88.);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Name,
    App,
    Text,
    Skip,
    Prompt,
}

impl Part {
    const ALL: [Part; 5] = [Part::Name, Part::App, Part::Text, Part::Skip, Part::Prompt];

    fn of(self, r: &CatchRule) -> &str {
        match self {
            Part::Name => &r.name,
            Part::App => &r.app,
            Part::Text => &r.text,
            Part::Skip => &r.skip,
            Part::Prompt => &r.prompt,
        }
    }
}

#[derive(Default)]
pub(super) struct CatchTexts([String; Part::ALL.len()]);

impl CatchTexts {
    fn of(r: &CatchRule) -> Self {
        Self(Part::ALL.map(|part| part.of(r).to_owned()))
    }
}

pub struct CatchInputs {
    name: Entity<InputState>,
    app: Entity<InputState>,
    text: Entity<InputState>,
    skip: Entity<InputState>,
    prompt: Entity<TextareaState>,
}

impl CatchInputs {
    pub fn new(window: &mut Window, cx: &mut Context<AiSettings>) -> Self {
        CatchInputs {
            name: cx.new(|cx| InputState::new(window, cx)),
            app: cx.new(|cx| InputState::new(window, cx).placeholder(mark!("すべて"))),
            text: cx.new(|cx| InputState::new(window, cx).placeholder(mark!("すべて"))),
            skip: cx.new(|cx| InputState::new(window, cx).placeholder(mark!("なし"))),
            prompt: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .submit_on_enter(true)
                    .auto_grow(2, 8)
                    .placeholder(DEFAULT_PROMPT)
            }),
        }
    }

    pub fn subscribe(
        &self,
        window: &mut Window,
        cx: &mut Context<AiSettings>,
    ) -> Vec<Subscription> {
        let line = |part: Part| {
            move |this: &mut AiSettings,
                  _: &Entity<InputState>,
                  event: &InputEvent,
                  _: &mut Window,
                  cx: &mut Context<AiSettings>| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.save_catch_part(part, cx);
                }
            }
        };
        vec![
            cx.subscribe_in(&self.name, window, line(Part::Name)),
            cx.subscribe_in(&self.app, window, line(Part::App)),
            cx.subscribe_in(&self.text, window, line(Part::Text)),
            cx.subscribe_in(&self.skip, window, line(Part::Skip)),
            cx.subscribe_in(
                &self.prompt,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(
                        event,
                        InputEvent::PressEnter { shift: false, .. } | InputEvent::Blur
                    ) {
                        this.save_catch_part(Part::Prompt, cx);
                    }
                },
            ),
        ]
    }

    fn set(&self, r: &CatchRule, window: &mut Window, cx: &mut App) {
        for part in Part::ALL {
            self.set_part(part, part.of(r).to_owned(), window, cx);
        }
    }

    fn set_part(&self, part: Part, value: String, window: &mut Window, cx: &mut App) {
        let line = match part {
            Part::Name => &self.name,
            Part::App => &self.app,
            Part::Text => &self.text,
            Part::Skip => &self.skip,
            Part::Prompt => {
                self.prompt
                    .update(cx, |i, cx| i.set_value(value, window, cx));
                return;
            }
        };
        line.update(cx, |i, cx| i.set_value(value, window, cx));
    }

    fn value(&self, part: Part, cx: &App) -> String {
        match part {
            Part::Name => self.name.read(cx).value().trim().to_owned(),
            Part::App => self.app.read(cx).value().trim().to_owned(),
            Part::Text => self.text.read(cx).value().trim().to_owned(),
            Part::Skip => self.skip.read(cx).value().trim().to_owned(),
            Part::Prompt => self.prompt.read(cx).value().trim().to_owned(),
        }
    }
}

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

fn patch(part: Part, value: String) -> CatchPatch {
    let mut patch = CatchPatch::default();
    match part {
        Part::Name => patch.name = Some(value),
        Part::App => patch.app = Some(value),
        Part::Text => patch.text = Some(value),
        Part::Skip => patch.skip = Some(value),
        Part::Prompt => patch.prompt = Some(value),
    }
    patch
}

impl AiSettings {
    fn write_catch<R>(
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
                self.catch_error = None;
                cx.notify();
                Some(value)
            }
            Err(error) => {
                self.catch_error = Some(error.to_string().into());
                cx.notify();
                None
            }
        }
    }

    fn catch_rule(&self, id: &str, cx: &App) -> Option<CatchRule> {
        crate::db::shared(cx).read(cx).store.catch_rule(id).ok()
    }

    pub fn add_catch_rule(
        &mut self,
        made: impl FnOnce(&mut Store) -> malakt_core::Result<CatchRule>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.save_open_catch(cx) {
            return;
        }
        let Some(rule) = self.write_catch(cx, made) else {
            return;
        };
        self.open_catch_now(&rule, window, cx);
        let input = self.catch_inputs.name.clone();
        cx.defer_in(window, move |this, window, cx| {
            if this.catch_open.is_none() {
                return;
            }
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        });
        cx.notify();
    }

    fn open_catch_now(&mut self, rule: &CatchRule, window: &mut Window, cx: &mut Context<Self>) {
        self.catch_open = Some(rule.id.clone());
        self.catch_loaded = CatchTexts::of(rule);
        self.catch_inputs.set(rule, window, cx);
        cx.notify();
    }

    pub fn toggle_catch(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let same = self.catch_open.as_deref() == Some(id);
        if !self.save_open_catch(cx) {
            return;
        }
        if same {
            self.catch_open = None;
            cx.notify();
            return;
        }
        if let Some(r) = self.catch_rule(id, cx) {
            self.open_catch_now(&r, window, cx);
        }
    }

    fn open_catch(&self, cx: &App) -> Option<CatchRule> {
        self.catch_open
            .as_deref()
            .and_then(|id| self.catch_rule(id, cx))
    }

    pub(crate) fn close_catch(&mut self, cx: &mut Context<Self>) {
        if self.save_open_catch(cx) {
            self.catch_open = None;
            cx.notify();
        }
    }

    pub(super) fn save_open_catch(&mut self, cx: &mut Context<Self>) -> bool {
        Part::ALL
            .into_iter()
            .all(|part| self.save_catch_part(part, cx))
    }

    pub(super) fn save_catch_part(&mut self, part: Part, cx: &mut Context<Self>) -> bool {
        let Some(r) = self.open_catch(cx) else {
            return true;
        };
        let value = self.catch_inputs.value(part, cx);
        if value == part.of(&r)
            || value == self.catch_loaded.0[part as usize].trim()
            || (part == Part::Name && value.is_empty())
        {
            return true;
        }
        let saved = self.patch_catch(&r.id, patch(part, value.clone()), cx);
        if saved {
            self.catch_loaded.0[part as usize] = value;
        }
        saved
    }

    pub(super) fn reload_open_catch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.open_catch(cx) else {
            return;
        };
        for part in Part::ALL {
            let shown = self.catch_inputs.value(part, cx);
            let loaded = &mut self.catch_loaded.0[part as usize];
            if let Some(value) = newer(&shown, loaded, part.of(&r).to_owned()) {
                self.catch_inputs.set_part(part, value, window, cx);
            }
        }
    }

    pub fn cancel_catch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_keys(window, cx);
        let Some(id) = self.catch_open.take() else {
            cx.propagate();
            return;
        };
        if let Some(r) = self.catch_rule(&id, cx) {
            self.catch_inputs.set(&r, window, cx);
        }
        self.catch_error = None;
        cx.notify();
    }

    fn patch_catch(&mut self, id: &str, patch: CatchPatch, cx: &mut Context<Self>) -> bool {
        let id = id.to_owned();
        self.write_catch(cx, |s| s.update_catch_rule(&id, &patch))
            .is_some()
    }

    fn delete_catch(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.catch_open.as_deref() == Some(id) {
            self.catch_open = None;
        }
        let id = id.to_owned();
        self.write_catch(cx, |s| s.delete_catch_rule(&id));
    }

    pub fn catch_os(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let catcher = crate::catch::shared(cx).read(cx);
        let (on, state) = (catcher.os, catcher.state.clone());
        let error = catcher.error.clone();
        let shown = on || matches!(state, State::Failed(_));
        let label = state.label().filter(|_| shown);
        let action = state.action().filter(|_| shown);
        let failure = state.error().filter(|_| shown);
        col()
            .items_end()
            .gap_1()
            .child(
                row()
                    .gap_2()
                    .when_some(label, |d, label| {
                        d.child(
                            div()
                                .id("catch-os-state")
                                .text_xs()
                                .px_2()
                                .rounded_full()
                                .when(state == State::Listening, |d| {
                                    d.bg(theme.success.opacity(0.15)).text_color(theme.success)
                                })
                                .when(state != State::Listening, |d| {
                                    d.bg(theme.warning.opacity(0.15)).text_color(theme.warning)
                                })
                                .child(label)
                                .test_support(),
                        )
                    })
                    .when_some(action, |d, (text, cmd)| {
                        d.child(feel::gloss(
                            button("catch-os-action")
                                .outline()
                                .xsmall()
                                .label(text)
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    let cmd = cmd.clone();
                                    crate::catch::shared(cx).update(cx, |c, cx| c.act(cmd, cx));
                                })),
                        ))
                    })
                    .child(crate::render::on_off(
                        on,
                        Switch::new("catch-os").checked(on).on_click(cx.listener(
                            |_, on: &bool, _, cx| {
                                let on = *on;
                                crate::catch::shared(cx)
                                    .update(cx, |c, cx| c.act(Cmd::SetOs { on }, cx));
                            },
                        )),
                        cx,
                    )),
            )
            .children(
                failure
                    .into_iter()
                    .chain(error.map(|e| e.to_string()))
                    .map(|text| {
                        div()
                            .max_w(super::CONTROL_WIDTH)
                            .text_xs()
                            .text_color(theme.danger)
                            .child(text)
                    }),
            )
            .into_any_element()
    }

    pub fn catch_browser(&self, cx: &mut Context<Self>) -> AnyElement {
        let on = crate::catch::shared(cx).read(cx).browser;
        crate::render::on_off(
            on,
            Switch::new("catch-browser")
                .checked(on)
                .on_click(cx.listener(|_, on: &bool, _, cx| {
                    let on = *on;
                    crate::catch::shared(cx).update(cx, |c, cx| c.act(Cmd::SetBrowser { on }, cx));
                })),
            cx,
        )
        .into_any_element()
    }

    pub fn catch_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let list = match crate::db::shared(cx).read(cx).store.catch_rules() {
            Ok(list) => list,
            Err(error) => {
                return div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(say!("外部通知のルールを読めませんでした: {error}", error))
                    .into_any_element();
            }
        };
        let add = feel::gloss(
            button("catch-add")
                .icon(app_icon("plus"))
                .tooltip(say!("ルールを追加"))
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.add_catch_rule(|s| s.create_catch_rule(""), window, cx)
                })),
        );
        let mut rows = col()
            .id("catch-rules")
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .overflow_hidden();
        for (ix, r) in list.iter().enumerate() {
            rows = rows.child(self.catch_row(ix, r, cx));
        }
        col()
            .w_full()
            .gap_2()
            .child(row().child(div().flex_1()).child(add))
            .when(!list.is_empty(), |d| d.child(rows.test_support()))
            .when_some(self.catch_error.clone(), |d, error| {
                d.child(
                    div()
                        .id("catch-error")
                        .text_xs()
                        .text_color(theme.danger)
                        .child(error)
                        .test_support(),
                )
            })
            .into_any_element()
    }

    fn catch_row(&self, ix: usize, r: &CatchRule, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let open = self.catch_open.as_deref() == Some(r.id.as_str());
        let id = r.id.clone();
        let group = SharedString::from(format!("catch-{ix}"));
        let name = if open {
            name_input(
                &self.catch_inputs.name,
                "catch-name",
                say!("ルールの名前"),
                &theme,
            )
        } else {
            name_label(r.name.clone(), r.enabled, theme.muted_foreground)
        };
        let from: SharedString = if r.app.is_empty() {
            say!("すべての通知元").into()
        } else {
            r.app.clone().into()
        };
        let head = row()
            .id(("catch", ix))
            .flex_1()
            .min_w_0()
            .gap_2()
            .py_1()
            .cursor_pointer()
            .child(fold_mark(("catch-fold", ix), open, theme.muted_foreground))
            .child(name)
            .when(!open, |d| {
                d.child(
                    div()
                        .flex_none()
                        .max_w(px(200.))
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(from),
                )
            })
            .on_click(cx.listener({
                let id = id.clone();
                move |this, _: &ClickEvent, window, cx| {
                    let typing = this
                        .catch_inputs
                        .name
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window);
                    if this.catch_open.as_deref() == Some(id.as_str()) && typing {
                        return;
                    }
                    this.toggle_catch(&id, window, cx)
                }
            }))
            .test_support();
        let settings = cx.entity().downgrade();
        let enabled = r.enabled;
        let state = button(("catch-state", ix))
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
                let id = id.clone();
                move |mut menu, _, _| {
                    for (label, on) in [(say!("有効"), true), (say!("停止"; "state"), false)] {
                        let (settings, id) = (settings.clone(), id.clone());
                        menu =
                            menu.item(PopupMenuItem::new(label).checked(on == enabled).on_click(
                                move |_, _, cx| {
                                    let _ = settings.update(cx, |this, cx| {
                                        this.patch_catch(
                                            &id,
                                            CatchPatch {
                                                enabled: Some(on),
                                                ..CatchPatch::default()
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
        let delete =
            delete_button(("catch-delete", ix), open, group.clone()).on_click(cx.listener({
                let id = id.clone();
                move |this, _, _, cx| this.delete_catch(&id, cx)
            }));
        let line = row()
            .group(group.clone())
            .gap_1()
            .px_3()
            .min_h(px(36.))
            .lit(theme.muted, cx)
            .child(head)
            .child(state)
            .child(feel::gloss(delete));
        col()
            .when(ix > 0, |d| d.border_t_1().border_color(theme.border))
            .when(open, |d| d.bg(theme.accent.opacity(0.4)))
            .child(line)
            .when(open, |d| d.child(self.catch_fields(cx)))
            .on_action(
                cx.listener(|this, _: &crate::Dismiss, window, cx| this.cancel_catch(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                    this.cancel_catch(window, cx)
                }),
            )
            .into_any_element()
    }

    fn catch_fields(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let input = |state: &Entity<InputState>, id: &'static str, label: &'static str| {
            div().flex_1().min_w_0().child(
                Input::new(state)
                    .id(id)
                    .aria_label(label)
                    .small()
                    .bg(theme.background),
            )
        };
        col()
            .id("catch-fields")
            .gap_2()
            .px_3()
            .pb_3()
            .pt_1()
            .child(field(
                say!("通知元"),
                input(
                    &self.catch_inputs.app,
                    "catch-app",
                    say!("通知元の正規表現"),
                ),
                cx,
            ))
            .child(field(
                say!("一致"),
                input(
                    &self.catch_inputs.text,
                    "catch-text",
                    say!("一致の正規表現"),
                ),
                cx,
            ))
            .child(field(
                say!("除外"),
                input(
                    &self.catch_inputs.skip,
                    "catch-skip",
                    say!("除外の正規表現"),
                ),
                cx,
            ))
            .child(field(
                say!("指示"),
                div()
                    .id("catch-prompt")
                    .flex_1()
                    .min_w_0()
                    .child(
                        Textarea::new(&self.catch_inputs.prompt)
                            .aria_label(say!("メイン bot への指示"))
                            .small()
                            .bg(theme.background),
                    )
                    .test_support(),
                cx,
            ))
    }

    pub fn catch_recent(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let recent = crate::catch::shared(cx).read(cx).recent.clone();
        let mut rows = col()
            .id("catch-recent")
            .w_full()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .overflow_hidden();
        for (ix, item) in recent.into_iter().enumerate() {
            let group = SharedString::from(format!("catch-recent-{ix}"));
            let text = item.caught.text().replace('\n', " ");
            let app = item.caught.app.clone();
            let rule: AnyElement = match item.rule {
                Some(rule) => div()
                    .flex_none()
                    .max_w(px(160.))
                    .truncate()
                    .text_xs()
                    .px_2()
                    .rounded_full()
                    .bg(theme.success.opacity(0.15))
                    .text_color(theme.success)
                    .child(rule)
                    .into_any_element(),
                None => feel::gloss(
                    button(("catch-recent-add", ix))
                        .icon(app_icon("plus"))
                        .tooltip(say!("この通知元でルールを追加"))
                        .ghost()
                        .xsmall()
                        .opacity(0.)
                        .group_hover(group.clone(), |s| s.opacity(1.))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let app = app.clone();
                            this.add_catch_rule(
                                move |s| {
                                    let made = s.create_catch_rule(&app)?;
                                    s.update_catch_rule(
                                        &made.id,
                                        &CatchPatch {
                                            app: Some(malakt_core::catch::exact(&app)),
                                            ..CatchPatch::default()
                                        },
                                    )
                                },
                                window,
                                cx,
                            )
                        })),
                )
                .into_any_element(),
            };
            rows = rows.child(
                row()
                    .id(("catch-recent-row", ix))
                    .group(group)
                    .gap_2()
                    .px_3()
                    .min_h(px(32.))
                    .text_sm()
                    .when(ix > 0, |d| d.border_t_1().border_color(theme.border))
                    .child(
                        div()
                            .flex_none()
                            .font_family(theme.mono_font_family.clone())
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(item.at),
                    )
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(160.))
                            .truncate()
                            .child(item.caught.app),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(text),
                    )
                    .child(rule)
                    .test_support(),
            );
        }
        rows.test_support().into_any_element()
    }
}
