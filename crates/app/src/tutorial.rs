use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::tutorial::{guide_url, Progress, Step};
use malakt_words::say;

use crate::ai::KeyState;
use crate::ai_view::AiPane;
use crate::db::Db;
use crate::press::button;
use crate::render::{app_icon, col, px, row};
use crate::state::{MainView, Modal};

const WIDTH: f32 = 288.;
const BOTTOM: f32 = 44.;
const BANNER_HEIGHT: f32 = 112.;

pub(crate) fn progress(db: &Entity<Db>, cx: &App) -> Progress {
    db.read(cx).store.tutorial().unwrap_or_default()
}

pub(crate) fn change(
    db: &Entity<Db>,
    cx: &mut App,
    f: impl FnOnce(&mut Progress, &malakt_core::Store) -> malakt_core::Result<()>,
) -> malakt_core::Result<()> {
    db.update(cx, |db, cx| {
        let before = db.store.tutorial()?;
        let mut after = before.clone();
        f(&mut after, &db.store)?;
        if after != before {
            db.store.save_tutorial(&after)?;
            cx.notify();
        }
        Ok(())
    })
}

pub(crate) struct Hint {
    pub id: &'static str,
    pub text: SharedString,
    pub link: Option<String>,
    pub below: bool,
}

fn bubble(hint: Hint, close: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> Div {
    let theme = cx.theme();
    let below = hint.below;
    let shown = row()
        .id(hint.id)
        .gap_3()
        .px_3()
        .py_2()
        .rounded(px(10.))
        .bg(theme.foreground)
        .text_color(theme.background)
        .text_sm()
        .font_weight(FontWeight::BOLD)
        .whitespace_nowrap()
        .shadow_lg()
        .occlude()
        .child(div().child(hint.text))
        .when_some(hint.link, |d, url| {
            d.child(
                div()
                    .id("tutorial-guide")
                    .cursor_pointer()
                    .underline()
                    .child(say!("手順"))
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .test_support(),
            )
        })
        .child(
            div()
                .id("tutorial-hint-close")
                .cursor_pointer()
                .aria_label(say!("閉じる"))
                .child(app_icon("x"))
                .on_click(move |_, window, cx| close(window, cx))
                .test_support(),
        )
        .test_support();
    let corner = if below {
        Anchor::TopLeft
    } else {
        Anchor::BottomLeft
    };
    div().child(deferred(
        anchored()
            .anchor(corner)
            .snap_to_window_with_margin(px(8.))
            .child(div().py_2().child(shown)),
    ))
}

pub(crate) fn pointed(
    target: impl IntoElement,
    hint: Hint,
    close: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let ring = div()
        .absolute()
        .top(px(-3.))
        .left(px(-3.))
        .right(px(-3.))
        .bottom(px(-3.))
        .rounded(px(10.))
        .border_2()
        .border_color(cx.theme().primary);
    let corner = div().absolute().left_0();
    let corner = if hint.below {
        corner.bottom_0()
    } else {
        corner.top_0()
    };
    div()
        .relative()
        .child(target)
        .child(ring)
        .child(corner.child(bubble(hint, close, cx)))
}

impl AiPane {
    pub(crate) fn tutorial_step(&self, cx: &App) -> Option<Step> {
        let session = self.session.read(cx);
        let chosen = session.provider.is_agent() || matches!(session.key, KeyState::Present { .. });
        progress(&self.db, cx).bot_step().map(|step| match step {
            Step::Choose if chosen => Step::Send,
            step => step,
        })
    }

    pub(crate) fn tutorial_bubble(&self, cx: &mut Context<Self>) -> Option<Div> {
        let step = self.tutorial_step(cx);
        let session = self.session.read(cx);
        let answered = session
            .items
            .iter()
            .any(|item| matches!(item, crate::ai::Item::Assistant(_)));
        let failing = progress(&self.db, cx).on && !answered;
        let guide = session
            .error
            .as_ref()
            .filter(|_| session.provider.is_agent() && (step.is_some() || failing))
            .and_then(|_| {
                let japanese = malakt_words::lang() == malakt_words::Lang::Ja;
                guide_url(session.provider.as_str(), japanese)
            });
        let (id, text) = match (&guide, step) {
            (Some(_), _) => ("tutorial-trouble", say!("接続できないときは")),
            (None, None) => return None,
            (None, Some(Step::Choose)) => ("tutorial-choose", say!("下の欄からサービスを選ぶ")),
            (None, Some(_)) => ("tutorial-send", say!("何か送ってみる")),
        };
        let view = cx.entity().downgrade();
        let hint = Hint {
            id,
            text: text.into(),
            link: guide,
            below: false,
        };
        Some(bubble(
            hint,
            move |_, cx| {
                let _ = view.update(cx, |this, cx| this.close_tutorial_hint(cx));
            },
            cx,
        ))
    }

    fn close_tutorial_hint(&mut self, cx: &mut Context<Self>) {
        let result = change(&self.db, cx, |progress, _| {
            progress.close();
            Ok(())
        });
        self.report_tutorial(result, cx);
    }

    pub(crate) fn tutorial_sent(&mut self, cx: &mut Context<Self>) {
        let result = change(&self.db, cx, |progress, _| {
            progress.mark(Step::Choose);
            progress.mark(Step::Send);
            Ok(())
        });
        self.report_tutorial(result, cx);
    }

    fn report_tutorial(&mut self, result: malakt_core::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            let text = say!("設定を保存できませんでした。{e}", e = error);
            self.session
                .update(cx, |session, _| session.error = Some(text.into()));
        }
        cx.notify();
    }
}

impl MainView {
    pub fn offer_tutorial(&mut self, cx: &mut Context<Self>) {
        self.tutorial_offered = !progress(&self.db, cx).answered;
        cx.notify();
    }

    pub fn start_tutorial(&mut self, cx: &mut Context<Self>) {
        self.tutorial_offered = false;
        let result = change(&self.db, cx, |progress, store| {
            progress.start(store.tutorial_counts()?);
            Ok(())
        });
        self.report_tutorial(result, cx);
        self.go(crate::state::Nav::All, cx);
    }

    pub fn close_tutorial(&mut self, cx: &mut Context<Self>) {
        self.tutorial_offered = false;
        let result = change(&self.db, cx, |progress, _| {
            progress.close();
            Ok(())
        });
        self.report_tutorial(result, cx);
        cx.notify();
    }

    pub(crate) fn follow_tutorial(&mut self, cx: &mut Context<Self>) {
        if !progress(&self.db, cx).on {
            return;
        }
        let result = change(&self.db, cx, |progress, store| {
            progress.observe(store.tutorial_counts()?);
            Ok(())
        });
        self.report_tutorial(result, cx);
    }

    fn report_tutorial(&mut self, result: malakt_core::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            self.error = Some(say!("設定を保存できませんでした。{e}", e = error).into());
            cx.notify();
        }
    }

    pub(crate) fn task_step(&self, cx: &App) -> Option<Step> {
        let progress = progress(&self.db, cx);
        let bot_first = self.ai_docked(cx) && progress.bot_step().is_some();
        let covered = self.modal != Modal::None || self.sub_modal.is_some();
        progress.task_step().filter(|_| !bot_first && !covered)
    }

    pub(crate) fn task_pointed(
        &self,
        target: impl IntoElement,
        step: Step,
        cx: &mut Context<Self>,
    ) -> Div {
        let (id, text) = match step {
            Step::CompleteTask => ("tutorial-complete", say!("状態を押して完了にする")),
            _ => ("tutorial-add", say!("ここに書いて Enter")),
        };
        let view = cx.entity().downgrade();
        pointed(
            target,
            Hint {
                id,
                text: text.into(),
                link: None,
                below: step == Step::CompleteTask,
            },
            move |_, cx| {
                let _ = view.update(cx, |this, cx| this.close_tutorial(cx));
            },
            cx,
        )
    }

    pub(crate) fn render_tutorial_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.tutorial_offered || self.update_note.is_some() {
            return None;
        }
        let theme = cx.theme().clone();
        let look = crate::app_look::current(cx).clone();
        let card = col()
            .id("tutorial-card")
            .relative()
            .w_full()
            .rounded(px(16.))
            .overflow_hidden()
            .bg(theme.background)
            .child(
                row()
                    .h(px(BANNER_HEIGHT))
                    .flex_none()
                    .justify_center()
                    .bg(crate::update_note::banner_color(&look, cx))
                    .child(crate::app_look::icon_element(
                        look.icon.as_deref(),
                        look.color.as_deref(),
                        px(72.),
                        cx,
                    )),
            )
            .child(
                div()
                    .id("tutorial-card-x")
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .text_color(white())
                    .hover(|style| style.bg(white().opacity(0.18)))
                    .aria_label(say!("閉じる"))
                    .child(app_icon("x"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_tutorial(cx)))
                    .test_support(),
            )
            .child(
                col()
                    .p(px(22.))
                    .gap_3()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child(say!("チュートリアル")),
                    )
                    .child(crate::feel::gloss(
                        button("tutorial-start")
                            .label(say!("チュートリアルを始める"))
                            .primary()
                            .small()
                            .w_full()
                            .on_click(cx.listener(|this, _, _, cx| this.start_tutorial(cx))),
                    ))
                    .child(crate::feel::gloss(
                        button("tutorial-dismiss")
                            .label(say!("閉じる"))
                            .ghost()
                            .small()
                            .w_full()
                            .on_click(cx.listener(|this, _, _, cx| this.close_tutorial(cx))),
                    )),
            );
        Some(
            col()
                .id("tutorial-welcome")
                .absolute()
                .left(px(12.))
                .bottom(px(BOTTOM))
                .w(px(WIDTH))
                .occlude()
                .child(div().rounded(px(16.)).shadow_lg().child(card))
                .child(crate::browser::cover_under())
                .test_support()
                .into_any_element(),
        )
    }
}
