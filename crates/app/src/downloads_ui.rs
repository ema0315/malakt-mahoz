use malakt_words::say;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Placement, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::feel::{self, Lit, Sunk};
use crate::press::button;
use crate::render::{app_icon, col, count_bubble, file_icon, remove_x, round_icon, row, Bubble};
use crate::scroll::Menus;
use crate::shadow::{Elevate, Elevation};
use crate::term::{self, Terms};

const WIDTH: f32 = 380.;

type Down = Option<(u64, Point<Pixels>)>;

#[derive(Clone, Default)]
struct Press {
    down: Rc<Cell<Down>>,
    dragged: Rc<Cell<bool>>,
}

pub(crate) struct DownloadsBubble {
    terms: Entity<Terms>,
    page: crate::browser::PageOf,
    open: bool,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    opens: usize,
    press: Press,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl DownloadsBubble {
    pub(crate) fn new(
        page: impl Fn(&App) -> Option<u64> + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let downloads = crate::downloads::shared(cx);
        let subscriptions = vec![cx.observe(&downloads, |this, downloads, cx| {
            if this.open && downloads.read(cx).unseen() > 0 {
                downloads.update(cx, |d, cx| d.opened(cx));
            }
            cx.notify();
        })];
        Self {
            terms: term::shared(cx),
            page: Box::new(page),
            open: false,
            anchor: Rc::default(),
            opens: 0,
            press: Press::default(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.hide(cx);
        } else {
            self.show(window, cx);
        }
    }

    pub(crate) fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            window.focus(&self.focus, cx);
            return;
        }
        let page = (self.page)(cx);
        if let Some(id) = page {
            self.terms
                .update(cx, |terms, cx| terms.release_page(id, cx));
        }
        self.open = true;
        self.opens += 1;
        crate::downloads::shared(cx).update(cx, |d, cx| d.opened(cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, from)) = self.press.down.get() else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.press.down.set(None);
            return;
        }
        if !crate::file_drag::moved_enough(from, event.position) {
            return;
        }
        self.press.down.set(None);
        let downloads = crate::downloads::shared(cx);
        let Some(path) = downloads.read(cx).item(id).map(|item| item.path.clone()) else {
            return;
        };
        if !path.exists() {
            downloads.update(cx, |d, cx| d.opened(cx));
            return;
        }
        let started = crate::file_drag::drag_file(path, window, cx, move |error, cx| {
            downloads.update(cx, |d, cx| d.fail(error, cx))
        });
        self.press.dragged.set(started);
    }

    fn follow_press(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let press = self.press.clone();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let up = press.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| up.down.set(None));
                let this = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || press.down.get().is_none() {
                        return;
                    }
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |this, cx| this.moved(event, window, cx));
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    pub(crate) fn hide(&mut self, cx: &mut Context<Self>) -> bool {
        if !std::mem::take(&mut self.open) {
            return false;
        }
        if let Some(id) = (self.page)(cx) {
            self.terms.update(cx, |terms, cx| terms.focus_page(id, cx));
        }
        cx.notify();
        true
    }
}

pub(crate) fn toolbar_button(bubble: &Entity<DownloadsBubble>, cx: &App) -> Option<AnyElement> {
    let downloads = crate::downloads::shared(cx);
    let (empty, unseen, activity) = {
        let d = downloads.read(cx);
        (d.items.is_empty(), d.unseen(), d.activity())
    };
    if empty {
        return None;
    }
    let theme = cx.theme().clone();
    let motion = !cx.reduce_motion();
    let bar = activity.map(|ratio| {
        let track = div()
            .absolute()
            .left(px(6.))
            .right(px(6.))
            .bottom(px(3.))
            .h(px(2.))
            .rounded_full()
            .overflow_hidden()
            .bg(theme.muted);
        match ratio {
            Some(ratio) => track.child(
                div()
                    .h_full()
                    .w(relative(ratio.max(0.04)))
                    .rounded_full()
                    .bg(theme.primary),
            ),
            None => track.child(crate::browser::loading_line(theme.primary)),
        }
    });
    let anchor = bubble.read(cx).anchor.clone();
    let bubble = bubble.clone();
    Some(
        div()
            .flex_none()
            .relative()
            .child(
                canvas(move |bounds, _, _| anchor.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(feel::gloss(
                button("open-downloads")
                    .icon(app_icon("download"))
                    .ghost()
                    .small()
                    .tooltip(say!("ダウンロード"))
                    .tooltip_placement(Placement::Top)
                    .on_click(move |_, window, cx| {
                        bubble.update(cx, |bubble, cx| bubble.toggle(window, cx))
                    }),
            ))
            .children(bar)
            .children(count_bubble(
                "open-downloads-count",
                unseen,
                Bubble::Bell,
                Some((px(-4.), px(-4.))),
                cx,
            ))
            .with_animation(
                ("open-downloads-bump", unseen as usize),
                Animation::new(Duration::from_millis(if motion { 360 } else { 1 }))
                    .with_easing(ease_in_out),
                move |d, t| {
                    if unseen == 0 {
                        return d;
                    }
                    d.top(px(-3. * (t * std::f32::consts::PI).sin()))
                },
            )
            .into_any_element(),
    )
}

fn list(press: &Press, cx: &mut App) -> Div {
    let theme = cx.theme().clone();
    let downloads = crate::downloads::shared(cx);
    let (items, error) = {
        let d = downloads.read(cx);
        (d.items.clone(), d.error.clone())
    };
    let now = malakt_core::now_ms();
    let mut list = col().gap_1p5();
    for (ix, item) in items.iter().enumerate() {
        let id = item.id;
        let running = item.running();
        let failed = matches!(item.state, crate::downloads::State::Failed { .. });
        let gone = item.missing || failed;
        let group = SharedString::from(format!("download-{ix}"));
        let icon = match item.kind {
            crate::downloads::Kind::Pdf => "file-text",
            crate::downloads::Kind::File => file_icon(&item.name()),
        };
        let menu_downloads = downloads.clone();
        let open = !running && !gone;
        let url = item.url.clone();
        let detail_color = if failed {
            theme.danger
        } else {
            theme.muted_foreground
        };
        list = list.child(
            row()
                .id(("download", ix))
                .test_support()
                .group(group.clone())
                .gap_3()
                .px_2()
                .py_1p5()
                .rounded(feel::md())
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.border.opacity(0.6))
                .when(open, |d| {
                    d.cursor_pointer()
                        .lit(theme.secondary_hover, cx)
                        .sunk(theme.accent, cx)
                })
                .child(
                    div()
                        .flex_none()
                        .size_8()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(feel::md())
                        .bg(theme.popover)
                        .text_color(if gone {
                            theme.muted_foreground
                        } else {
                            theme.foreground
                        })
                        .child(app_icon(if gone { "file-x" } else { icon }).size_4()),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .truncate()
                                .when(gone, |d| {
                                    d.line_through().text_color(theme.muted_foreground)
                                })
                                .child(item.name()),
                        )
                        .when(running, |d| {
                            let track = div()
                                .h(gpui_kit::px(3.))
                                .w_full()
                                .rounded_full()
                                .overflow_hidden()
                                .bg(theme.muted);
                            d.child(match item.ratio() {
                                Some(ratio) => track.child(
                                    div()
                                        .h_full()
                                        .w(relative(ratio.max(0.02)))
                                        .rounded_full()
                                        .bg(theme.primary),
                                ),
                                None => track.child(crate::browser::loading_line(theme.primary)),
                            })
                        })
                        .child(
                            div()
                                .text_xs()
                                .truncate()
                                .text_color(detail_color)
                                .child(item.detail(now)),
                        ),
                )
                .when(open, |d| {
                    let downloads = downloads.clone();
                    d.child(
                        div()
                            .opacity(0.)
                            .group_hover(group.clone(), |s| s.opacity(1.))
                            .child(
                                round_icon(
                                    ("download-reveal", ix),
                                    "folder-open",
                                    say!("フォルダで表示"),
                                    move |_, _, cx| downloads.update(cx, |d, cx| d.reveal(id, cx)),
                                    cx,
                                )
                                .test_support(),
                            ),
                    )
                })
                .when(!running, |d| {
                    let downloads = downloads.clone();
                    d.child(
                        div()
                            .opacity(0.)
                            .group_hover(group.clone(), |s| s.opacity(1.))
                            .child(
                                remove_x(
                                    ("download-remove", ix),
                                    say!("一覧から削除"),
                                    move |_, _, cx| downloads.update(cx, |d, cx| d.remove(id, cx)),
                                    cx,
                                )
                                .test_support(),
                            ),
                    )
                })
                .when(open, |d| {
                    let downloads = downloads.clone();
                    let (down, dragged) = (press.clone(), press.dragged.clone());
                    d.on_mouse_down(MouseButton::Left, move |event, _, _| {
                        down.dragged.set(false);
                        down.down.set(Some((id, event.position)));
                    })
                    .on_click(move |_, _, cx| {
                        if dragged.take() {
                            return;
                        }
                        downloads.update(cx, |d, cx| d.reveal(id, cx))
                    })
                })
                .right_menu(move |menu, _, _| {
                    let (reveal, opener, remover) = (
                        menu_downloads.clone(),
                        menu_downloads.clone(),
                        menu_downloads.clone(),
                    );
                    let url = url.clone();
                    menu.item(
                        PopupMenuItem::new(say!("フォルダで表示"))
                            .icon(app_icon("folder-open"))
                            .disabled(!open)
                            .on_click(move |_, _, cx| reveal.update(cx, |d, cx| d.reveal(id, cx))),
                    )
                    .item(
                        PopupMenuItem::new(say!("開く"))
                            .icon(app_icon("external-link"))
                            .disabled(!open)
                            .on_click(move |_, _, cx| {
                                opener.update(cx, |d, cx| d.open_file(id, cx))
                            }),
                    )
                    .item(
                        PopupMenuItem::new(say!("リンクをコピー"))
                            .icon(app_icon("link"))
                            .disabled(!crate::browser::is_web(&url))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(url.clone()))
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(say!("一覧から削除"))
                            .icon(app_icon("x"))
                            .disabled(running)
                            .on_click(move |_, _, cx| remover.update(cx, |d, cx| d.remove(id, cx))),
                    )
                }),
        );
    }
    let any_done = items.iter().any(|i| !i.running());
    col()
        .gap_3()
        .min_h_0()
        .when_some(error, |d, error| {
            d.child(
                div()
                    .id("downloads-error")
                    .text_sm()
                    .text_color(theme.danger)
                    .child(error)
                    .test_support(),
            )
        })
        .when(items.is_empty(), |d| {
            d.child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(say!("ダウンロードはまだありません。")),
            )
        })
        .child(
            div()
                .id("downloads-scroll")
                .flex_1()
                .min_h_0()
                .max_h(px(420.))
                .overflow_y_scrollbar()
                .child(list),
        )
        .child(
            row()
                .gap_1()
                .justify_end()
                .child(feel::gloss(
                    button("downloads-folder")
                        .icon(app_icon("folder-open"))
                        .ghost()
                        .small()
                        .tooltip(say!("ダウンロードのフォルダを開く"))
                        .on_click(|_, _, cx| cx.open_with_system(&crate::downloads::root_dir(cx))),
                ))
                .when(any_done, |d| {
                    let downloads = downloads.clone();
                    d.child(feel::gloss(
                        button("downloads-clear")
                            .icon(app_icon("list-x"))
                            .ghost()
                            .small()
                            .tooltip(say!("一覧を消去"))
                            .on_click(move |_, _, cx| downloads.update(cx, |d, cx| d.clear(cx))),
                    ))
                }),
        )
}

impl Render for DownloadsBubble {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return div().into_any_element();
        }
        let page = (self.page)(cx);
        let theme = cx.theme().clone();
        let anchor = self.anchor.get();
        let body = list(&self.press, cx);
        let panel = col()
            .id("downloads")
            .key_context(crate::shell_keys::DOWNLOADS)
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &crate::shell_keys::CloseDownloads, _, cx| {
                    this.hide(cx);
                }),
            )
            .occlude()
            .w(px(WIDTH))
            .p_3()
            .gap_2()
            .rounded(feel::lg())
            .border_1()
            .border_color(feel::rim(cx))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .elevate(Elevation::High, cx)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.hide(cx);
            }))
            .child(self.follow_press(cx))
            .child(
                row()
                    .child(div().flex_1().text_base().child(say!("ダウンロード")))
                    .child(feel::gloss(
                        button("downloads-settings")
                            .icon(app_icon("settings"))
                            .tooltip(say!("ダウンロードの設定"))
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hide(cx);
                                crate::open_settings_in(
                                    None,
                                    Some(crate::state::CustomizeSection::Browser),
                                    cx,
                                );
                            })),
                    ))
                    .child(feel::gloss(
                        button("downloads-close")
                            .icon(app_icon("x"))
                            .tooltip(say!("閉じる（Esc）"))
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hide(cx);
                            })),
                    )),
            )
            .child(body)
            .test_support()
            .with_animation(
                ("downloads-in", self.opens),
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                |d, t| d.opacity(0.3 + 0.7 * t).mt(px(-8. * (1. - t))),
            );
        div()
            .absolute()
            .size_0()
            .children(page.map(crate::browser::cover))
            .child(
                deferred(
                    anchored()
                        .position(point(anchor.right(), anchor.bottom() + px(6.)))
                        .anchor(Anchor::TopRight)
                        .snap_to_window_with_margin(px(8.))
                        .child(panel),
                )
                .with_priority(2),
            )
            .into_any_element()
    }
}
