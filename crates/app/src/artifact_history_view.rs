use malakt_words::{say, tell};
use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Placement, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::artifact::history::{by_name, Entry};
use malakt_core::Actor;

use crate::feel::{self, Lit};
use crate::fonts::MonoFont;
use crate::press::button;
use crate::render::{app_icon, col, row};
use crate::term::{self, Terms};

pub(crate) const WIDTH: f32 = 420.;
pub(crate) const ICON: &str = "history";
pub(crate) const LABEL: &str = malakt_words::mark!("履歴");

struct Held {
    artifact: String,
    stamp: Option<i64>,
    entries: Vec<Entry>,
}

pub(crate) struct HistoryView {
    terms: Entity<Terms>,
    page: crate::browser::PageOf,
    open: bool,
    opens: usize,
    held: Option<Held>,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl HistoryView {
    pub(crate) fn new(
        page: impl Fn(&App) -> Option<u64> + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let terms = term::shared(cx);
        let mut subscriptions = vec![cx.observe(&terms, |_, _, cx| cx.notify())];
        if let Some(db) = cx.try_global::<crate::db::Shared>().map(|s| s.0.clone()) {
            subscriptions.push(cx.observe(&db, |_, _, cx| cx.notify()));
        }
        Self {
            terms,
            page: Box::new(page),
            open: false,
            opens: 0,
            held: None,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    fn shown(&self, cx: &App) -> Option<(u64, String, String)> {
        let id = (self.page)(cx)?;
        let page = self.terms.read(cx).page(id)?;
        let artifact = crate::artifact::id_in(&page.url)?;
        Some((id, artifact, page.url.clone()))
    }

    pub(crate) fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.close(cx);
        } else {
            self.open = true;
            self.opens += 1;
            self.error = None;
            cx.notify();
        }
    }

    pub(crate) fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.error = None;
        if let Some((id, artifact, url)) = self.shown(cx) {
            if crate::artifact::version_in(&url).is_some() {
                let latest = crate::artifact::page_url(&artifact);
                self.terms
                    .update(cx, |terms, cx| terms.navigate(id, &latest, cx));
            }
        }
        cx.notify();
    }

    fn show(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        let Some((id, artifact, _)) = self.shown(cx) else {
            return;
        };
        let to = if entry.latest {
            crate::artifact::page_url(&artifact)
        } else {
            crate::artifact::version_url(&artifact, &entry.artifact_id, entry.n)
        };
        self.terms
            .update(cx, |terms, cx| terms.navigate(id, &to, cx));
    }

    fn restore(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        let Some((id, artifact, _)) = self.shown(cx) else {
            return;
        };
        let Some(db) = cx.try_global::<crate::db::Shared>().map(|s| s.0.clone()) else {
            return;
        };
        let restored = db.update(cx, |db, cx| {
            let store = &mut db.store;
            let done = store
                .undo_mark()
                .and_then(|()| store.restore_artifact(&entry.artifact_id, entry.n))
                .and_then(|_| store.undo_mark());
            cx.notify();
            done
        });
        match restored {
            Ok(()) => {
                self.error = None;
                let latest = crate::artifact::page_url(&artifact);
                self.terms
                    .update(cx, |terms, cx| terms.navigate(id, &latest, cx));
            }
            Err(error) => {
                self.error = Some(
                    say!(
                        "バージョン {n} に戻せませんでした: {error}",
                        n = entry.n,
                        error
                    )
                    .into(),
                );
            }
        }
        cx.notify();
    }

    fn entries(&mut self, artifact: &str, cx: &App) -> Result<Vec<Entry>, String> {
        let Some(db) = cx.try_global::<crate::db::Shared>().map(|s| s.0.clone()) else {
            return Ok(Vec::new());
        };
        let store = &db.read(cx).store;
        let stamp = store
            .artifact_stamp(artifact)
            .map_err(|e| say!("履歴を読めませんでした: {e}", e))?;
        if let Some(held) = &self.held {
            if held.artifact == artifact && held.stamp == stamp {
                return Ok(held.entries.clone());
            }
        }
        let entries = store
            .artifact_history(artifact)
            .map_err(|e| say!("履歴を読めませんでした: {e}", e))?;
        self.held = Some(Held {
            artifact: artifact.to_owned(),
            stamp,
            entries: entries.clone(),
        });
        Ok(entries)
    }

    fn row(
        &self,
        ix: usize,
        entry: &Entry,
        chosen: bool,
        me: WeakEntity<Self>,
        cx: &App,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let group: SharedString = format!("artifact-version-{ix}").into();
        let who = by_name(&entry.by);
        let face = match &entry.by {
            Actor::Me => Some("user"),
            other if other.machine_name().is_some() => Some(other.machine_icon()),
            _ => None,
        };
        let (show_me, back_me) = (me.clone(), me);
        let (show_entry, back_entry) = (entry.clone(), entry.clone());
        let mono = |text: String| {
            div()
                .flex_none()
                .text_xs()
                .mono_font(cx)
                .text_color(theme.muted_foreground)
                .child(text)
        };
        row()
            .id(("artifact-version", ix))
            .group(group.clone())
            .gap_2()
            .px_2()
            .py_1()
            .rounded(feel::md())
            .overflow_hidden()
            .border_1()
            .border_color(if chosen {
                theme.primary
            } else {
                transparent_black()
            })
            .bg(if chosen {
                theme.accent
            } else {
                theme.secondary
            })
            .text_sm()
            .cursor_pointer()
            .lit(theme.secondary_hover, cx)
            .on_click(move |_, _, cx| {
                if let Some(me) = show_me.upgrade() {
                    me.update(cx, |this, cx| this.show(&show_entry, cx));
                }
            })
            .child(mono(format!("#{}", entry.n)))
            .child(mono(clock(entry.at)))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .children(face.map(|icon| app_icon(icon).size_3p5().flex_none()))
                    .children(
                        who.map(|name| div().flex_none().max_w(px(140.)).truncate().child(name)),
                    )
                    .when(!entry.own, |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(entry.title.clone()),
                        )
                    }),
            )
            .children(entry.restored.map(|from| {
                row()
                    .flex_none()
                    .gap_0p5()
                    .text_xs()
                    .mono_font(cx)
                    .text_color(theme.muted_foreground)
                    .child(app_icon("rotate-ccw").size_3())
                    .child(format!("#{from}"))
            }))
            .child(
                row()
                    .flex_none()
                    .gap_1()
                    .text_xs()
                    .mono_font(cx)
                    .child(
                        div()
                            .text_color(theme.success)
                            .child(format!("+{}", entry.added)),
                    )
                    .child(
                        div()
                            .text_color(theme.danger)
                            .child(format!("−{}", entry.removed)),
                    ),
            )
            .child(if entry.latest {
                div()
                    .id(("artifact-version-latest", ix))
                    .flex_none()
                    .px_2()
                    .rounded_full()
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(say!("最新"))
                    .test_support()
                    .into_any_element()
            } else {
                let restore = button(("artifact-version-restore", ix))
                    .icon(app_icon("rotate-ccw"))
                    .label(say!("戻す"))
                    .xsmall()
                    .tooltip(say!("このバージョンに戻す"))
                    .tooltip_placement(Placement::Top)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        if let Some(me) = back_me.upgrade() {
                            me.update(cx, |this, cx| this.restore(&back_entry, cx));
                        }
                    });
                let restore = if chosen {
                    restore.primary()
                } else {
                    restore.outline()
                };
                div()
                    .flex_none()
                    .when(!chosen, |d| {
                        d.invisible().group_hover(group, |s| s.visible())
                    })
                    .child(feel::gloss(restore))
                    .into_any_element()
            })
            .test_support()
    }
}

fn clock(at: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

pub(crate) fn toolbar_button(view: &Entity<HistoryView>, cx: &App) -> Option<AnyElement> {
    view.read(cx).shown(cx)?;
    let open = view.read(cx).open;
    let view = view.clone();
    Some(
        feel::gloss(
            button("browser-artifact-history")
                .icon(app_icon(ICON))
                .tooltip(tell(LABEL))
                .tooltip_placement(Placement::Top)
                .ghost()
                .small()
                .selected(open)
                .on_click(move |_, _, cx| view.update(cx, |view, cx| view.toggle(cx))),
        )
        .into_any_element(),
    )
}

impl Render for HistoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.shown(cx);
        if self.open && shown.is_none() {
            self.open = false;
        }
        let Some((_, artifact, url)) = shown.filter(|_| self.open) else {
            return div().flex_none().into_any_element();
        };
        let theme = cx.theme().clone();
        let viewing = crate::artifact::version_in(&url);
        let (entries, failed) = match self.entries(&artifact, cx) {
            Ok(entries) => (entries, None),
            Err(error) => (Vec::new(), Some(SharedString::from(error))),
        };
        let error = failed.or_else(|| self.error.clone());
        let me = cx.entity().downgrade();
        let mut list = col().gap_1();
        for (ix, entry) in entries.iter().enumerate() {
            let chosen = match &viewing {
                Some((id, n)) => id.eq_ignore_ascii_case(&entry.artifact_id) && *n == entry.n,
                None => false,
            };
            list = list.child(self.row(ix, entry, chosen, me.clone(), cx));
        }
        col()
            .id("artifact-history")
            .flex_none()
            .w(px(WIDTH))
            .h_full()
            .min_h_0()
            .p_3()
            .gap_2()
            .border_l_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .child(
                row()
                    .child(div().flex_1().text_base().child(tell(LABEL)))
                    .child(feel::gloss(
                        button("artifact-history-close")
                            .icon(app_icon("x"))
                            .tooltip(say!("閉じる"))
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )),
            )
            .when_some(error, |d, error| {
                d.child(
                    div()
                        .id("artifact-history-error")
                        .text_sm()
                        .text_color(theme.danger)
                        .child(error)
                        .test_support(),
                )
            })
            .child(
                div()
                    .id("artifact-history-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(list),
            )
            .test_support()
            .with_animation(
                ("artifact-history-in", self.opens),
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                |d, t| d.opacity(0.3 + 0.7 * t),
            )
            .into_any_element()
    }
}
