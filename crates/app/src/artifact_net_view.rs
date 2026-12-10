use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Placement, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::view::format_bytes;

use crate::artifact_net::{Ask, Sent, State};
use crate::feel::{self, Lit};
use crate::fonts::MonoFont;
use crate::press::button;
use crate::render::{app_icon, col, remove_x, row};
use crate::shadow::{Elevate, Elevation};
use crate::term::{self, Terms};

const WIDTH: f32 = 560.;

struct Adding {
    path: PathBuf,
    ask: Option<Ask>,
}

pub(crate) struct NetView {
    terms: Entity<Terms>,
    page: crate::browser::PageOf,
    open: bool,
    opens: usize,
    anchor: Rc<Cell<Bounds<Pixels>>>,
    pick: Option<(Ask, Option<String>)>,
    adding: Option<Adding>,
    password: Entity<InputState>,
    reading: bool,
    error: Option<SharedString>,
    shown: HashSet<u64>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

pub(crate) fn artifact_of(page: &crate::browser::Page) -> Option<String> {
    crate::artifact::id_in(&page.url)
}

impl NetView {
    pub(crate) fn new(
        page: impl Fn(&App) -> Option<u64> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let terms = term::shared(cx);
        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("パスワード")
        });
        let subscriptions = vec![
            cx.observe(&terms, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &password,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.submit(window, cx);
                    }
                },
            ),
        ];
        Self {
            terms,
            page: Box::new(page),
            open: false,
            opens: 0,
            anchor: Rc::default(),
            pick: None,
            adding: None,
            password,
            reading: false,
            error: None,
            shown: HashSet::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    fn artifact(&self, cx: &App) -> Option<String> {
        let id = (self.page)(cx)?;
        self.terms.read(cx).page(id).and_then(artifact_of)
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
        if let Some(id) = (self.page)(cx) {
            self.terms
                .update(cx, |terms, cx| terms.release_page(id, cx));
        }
        self.open = true;
        self.opens += 1;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn hide(&mut self, cx: &mut Context<Self>) -> bool {
        if !std::mem::take(&mut self.open) {
            return false;
        }
        if self.adding.as_ref().is_some_and(|a| a.ask.is_none()) {
            self.adding = None;
        }
        if let Some(id) = (self.page)(cx) {
            self.terms.update(cx, |terms, cx| terms.focus_page(id, cx));
        }
        cx.notify();
        true
    }

    fn pick_file(&mut self, ask: Option<Ask>, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("証明書を追加".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match chosen.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    if let Err(gone) = this.update(cx, |this, cx| {
                        this.error = Some(format!("ファイルを選べませんでした。{error}").into());
                        cx.notify();
                    }) {
                        eprintln!("証明書のファイルを選べませんでした: {error} ({gone})");
                    }
                    return;
                }
            };
            let Some(path) = paths.first().cloned() else {
                return;
            };
            if let Err(gone) =
                this.update_in(cx, |this, window, cx| this.add_file(path, ask, window, cx))
            {
                eprintln!("証明書を追加する画面が閉じていました: {gone}");
            }
        })
        .detach();
    }

    pub(crate) fn add_file(
        &mut self,
        path: PathBuf,
        ask: Option<Ask>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.adding = Some(Adding { path, ask });
        self.error = None;
        self.password.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    fn cancel_adding(&mut self, cx: &mut Context<Self>) {
        self.adding = None;
        self.error = None;
        cx.notify();
    }

    pub(crate) fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(adding) = self.adding.as_ref() else {
            return;
        };
        if self.reading {
            return;
        }
        let path = adding.path.to_string_lossy().into_owned();
        let password = self.password.read(cx).value().to_string();
        self.reading = true;
        cx.notify();
        let (read_path, read_password) = (path.clone(), password.clone());
        let read = cx
            .background_executor()
            .spawn(async move { crate::artifact_net::read_identity(&read_path, &read_password) });
        cx.spawn(async move |this, cx| {
            let read = read.await.map(|_| ());
            if let Err(gone) = this.update(cx, |this, cx| this.added(path, password, read, cx)) {
                eprintln!("証明書を追加する画面が閉じていました: {gone}");
            }
        })
        .detach();
    }

    fn added(
        &mut self,
        path: String,
        password: String,
        read: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.reading = false;
        if let Err(error) = read {
            self.error = Some(error.into());
            cx.notify();
            return;
        }
        let Some(adding) = self.adding.take() else {
            return;
        };
        let id = malakt_core::model::new_id();
        let name = file_name(&adding.path);
        self.terms.update(cx, |terms, cx| {
            terms.net_add_cert(&id, &name, &path, &password, cx)
        });
        if let Some(ask) = adding.ask {
            self.pick = Some((ask, Some(id)));
        }
        self.error = None;
        cx.notify();
    }

    fn picked_for(&self, ask: &Ask) -> Option<String> {
        self.pick
            .as_ref()
            .filter(|(picked, _)| picked == ask)
            .and_then(|(_, cert)| cert.clone())
    }

    fn decide(&mut self, ask: &Ask, allowed: bool, cx: &mut Context<Self>) {
        let cert = allowed.then(|| self.picked_for(ask)).flatten();
        self.pick = None;
        if self
            .adding
            .as_ref()
            .is_some_and(|a| a.ask.as_ref() == Some(ask))
        {
            self.adding = None;
        }
        self.terms.update(cx, |terms, cx| {
            terms.net_decide(&ask.artifact, &ask.origin, allowed, cert, cx)
        });
        cx.notify();
    }

    fn adding_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        let adding = self.adding.as_ref()?;
        let theme = cx.theme().clone();
        Some(
            col()
                .gap_1()
                .child(
                    row()
                        .gap_2()
                        .child(app_icon("file-key").size_4().flex_none())
                        .child(
                            div()
                                .flex_none()
                                .max_w(px(160.))
                                .truncate()
                                .text_sm()
                                .child(file_name(&adding.path)),
                        )
                        .child(
                            div()
                                .id("net-cert-password")
                                .flex_1()
                                .min_w(px(120.))
                                .child(Input::new(&self.password).small())
                                .test_support(),
                        )
                        .child(feel::gloss(
                            button("net-cert-add")
                                .label("追加")
                                .primary()
                                .small()
                                .loading(self.reading)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.submit(window, cx)),
                                ),
                        ))
                        .child(
                            remove_x(
                                "net-cert-cancel",
                                "やめる",
                                cx.listener(|this, _, _, cx| this.cancel_adding(cx)),
                                cx,
                            )
                            .test_support(),
                        ),
                )
                .when_some(self.error.clone(), |d, error| {
                    d.child(
                        div()
                            .id("net-cert-error")
                            .text_xs()
                            .text_color(theme.danger)
                            .child(error)
                            .test_support(),
                    )
                }),
        )
    }

    fn cert_button(
        &self,
        id: impl Into<ElementId>,
        chosen: Option<String>,
        on_pick: impl Fn(Option<String>, &mut Window, &mut App) + 'static,
        on_add: impl Fn(&mut Window, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        let net = &self.terms.read(cx).net;
        let label: SharedString = chosen
            .as_deref()
            .and_then(|id| net.cert_name(id))
            .map_or("証明書なし".into(), |n| n.to_owned().into());
        let certs: Vec<(String, String)> = net
            .certs
            .iter()
            .map(|c| (c.id.clone(), c.name.clone()))
            .collect();
        let on_pick = Rc::new(on_pick);
        let on_add = Rc::new(on_add);
        div()
            .flex_none()
            .max_w(px(180.))
            .child(
                button(id)
                    .icon(app_icon("file-key"))
                    .label(label)
                    .ghost()
                    .small()
                    .tooltip("クライアント証明書")
                    .tooltip_placement(Placement::Top)
                    .pop_menu(move |mut menu, _, cx| {
                        crate::browser::note_menu(cx);
                        let none = on_pick.clone();
                        menu = menu.item(
                            PopupMenuItem::new("証明書なし")
                                .checked(chosen.is_none())
                                .on_click(move |_, window, cx| none(None, window, cx)),
                        );
                        for (id, name) in &certs {
                            let pick = on_pick.clone();
                            let picked = id.clone();
                            menu = menu.item(
                                PopupMenuItem::new(name.clone())
                                    .checked(chosen.as_deref() == Some(id))
                                    .on_click(move |_, window, cx| {
                                        pick(Some(picked.clone()), window, cx)
                                    }),
                            );
                        }
                        let add = on_add.clone();
                        menu.separator().item(
                            PopupMenuItem::new("p12 を追加")
                                .icon(app_icon("plus"))
                                .on_click(move |_, window, cx| add(window, cx)),
                        )
                    }),
            )
            .into_any_element()
    }

    fn ask_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let artifact = self.artifact(cx)?;
        let (ask, error) = {
            let net = &self.terms.read(cx).net;
            (net.ask_of(&artifact)?.clone(), net.error.clone())
        };
        let theme = cx.theme().clone();
        let adding_here = self
            .adding
            .as_ref()
            .is_some_and(|a| a.ask.as_ref() == Some(&ask));
        let me = cx.entity().downgrade();
        let cert = if adding_here {
            None
        } else {
            let (pick_me, add_me, pick_ask, add_ask) =
                (me.clone(), me.clone(), ask.clone(), ask.clone());
            Some(self.cert_button(
                "net-ask-cert",
                self.picked_for(&ask),
                move |cert, _, cx| {
                    if let Some(me) = pick_me.upgrade() {
                        me.update(cx, |this, cx| {
                            this.pick = Some((pick_ask.clone(), cert));
                            cx.notify();
                        });
                    }
                },
                move |window, cx| {
                    if let Some(me) = add_me.upgrade() {
                        me.update(cx, |this, cx| {
                            this.pick_file(Some(add_ask.clone()), window, cx)
                        });
                    }
                },
                cx,
            ))
        };
        let (allow, deny) = (ask.clone(), ask.clone());
        let drop_ask = ask.clone();
        Some(
            col()
                .id("net-ask")
                .flex_none()
                .gap_1()
                .px_3()
                .py_1p5()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(cx.theme().accent))
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                    if let Some(path) = paths.paths().first() {
                        this.add_file(path.clone(), Some(drop_ask.clone()), window, cx);
                    }
                }))
                .child(
                    row()
                        .gap_2()
                        .child(app_icon("globe-lock").size_4().flex_none())
                        .child(
                            div()
                                .id("net-ask-origin")
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .child(format!("{} と通信", ask.origin))
                                .test_support(),
                        )
                        .children(cert)
                        .child(feel::gloss(
                            button("net-ask-allow")
                                .label("許可")
                                .primary()
                                .small()
                                .on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.decide(&allow, true, cx)
                                    }),
                                ),
                        ))
                        .child(feel::gloss(
                            button("net-ask-deny")
                                .label("拒否")
                                .ghost()
                                .small()
                                .on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.decide(&deny, false, cx)
                                    }),
                                ),
                        )),
                )
                .when(adding_here, |d| d.children(self.adding_row(cx)))
                .when_some(error, |d, error| {
                    d.child(
                        div()
                            .id("net-ask-error")
                            .text_xs()
                            .text_color(theme.danger)
                            .child(error)
                            .test_support(),
                    )
                })
                .test_support()
                .into_any_element(),
        )
    }

    fn hosts(&self, artifact: &str, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let hosts: Vec<_> = self
            .terms
            .read(cx)
            .net
            .hosts_of(artifact)
            .cloned()
            .collect();
        let mut list = col().gap_1();
        for (ix, host) in hosts.into_iter().enumerate() {
            let me = cx.entity().downgrade();
            let terms = self.terms.clone();
            let (pick_host, state_host, forget_host) = (host.clone(), host.clone(), host.clone());
            let (pick_terms, state_terms, forget_terms) = (terms.clone(), terms.clone(), terms);
            let cert = self.cert_button(
                ("net-host-cert", ix),
                host.cert_id.clone(),
                move |cert, _, cx| {
                    let host = pick_host.clone();
                    pick_terms.update(cx, |terms, cx| {
                        terms.net_decide(&host.artifact_id, &host.origin, host.allowed, cert, cx)
                    })
                },
                move |window, cx| {
                    if let Some(me) = me.upgrade() {
                        me.update(cx, |this, cx| this.pick_file(None, window, cx));
                    }
                },
                cx,
            );
            list = list.child(
                row()
                    .id(("net-host", ix))
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(feel::md())
                    .bg(theme.secondary)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(host.origin.clone()),
                    )
                    .child(cert)
                    .child(feel::gloss(
                        button(("net-host-state", ix))
                            .label(if host.allowed { "許可" } else { "拒否" })
                            .ghost()
                            .small()
                            .when(!host.allowed, |b| b.text_color(theme.danger))
                            .tooltip(if host.allowed {
                                "拒否にする"
                            } else {
                                "許可にする"
                            })
                            .on_click(move |_, _, cx| {
                                let host = state_host.clone();
                                state_terms.update(cx, |terms, cx| {
                                    terms.net_decide(
                                        &host.artifact_id,
                                        &host.origin,
                                        !host.allowed,
                                        host.cert_id.clone(),
                                        cx,
                                    )
                                })
                            }),
                    ))
                    .child(
                        remove_x(
                            ("net-host-forget", ix),
                            "許可を取り消す",
                            move |_, _, cx| {
                                let host = forget_host.clone();
                                forget_terms.update(cx, |terms, cx| {
                                    terms.net_forget(&host.artifact_id, &host.origin, cx)
                                })
                            },
                            cx,
                        )
                        .test_support(),
                    )
                    .test_support(),
            );
        }
        list
    }

    fn certs(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let certs = self.terms.read(cx).net.certs.clone();
        let mut list = col().gap_1();
        for (ix, cert) in certs.into_iter().enumerate() {
            let terms = self.terms.clone();
            let id = cert.id.clone();
            list = list.child(
                row()
                    .id(("net-cert", ix))
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(feel::md())
                    .bg(theme.secondary)
                    .child(app_icon("file-key").size_4().flex_none())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(cert.name.clone()),
                    )
                    .child(
                        remove_x(
                            ("net-cert-remove", ix),
                            "証明書を外す",
                            move |_, _, cx| {
                                terms.update(cx, |terms, cx| terms.net_remove_cert(&id, cx))
                            },
                            cx,
                        )
                        .test_support(),
                    )
                    .test_support(),
            );
        }
        list
    }

    fn log(&self, artifact: &str, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let sent: Vec<Sent> = self
            .terms
            .read(cx)
            .net
            .log_of(artifact)
            .rev()
            .cloned()
            .collect();
        let mut list = col().gap_1();
        for sent in sent {
            let n = sent.n;
            let open = self.shown.contains(&n);
            let (state, bad) = state_label(&sent.state);
            let detail = open.then(|| {
                let mut lines = col().gap_0p5().pt_1().text_xs().mono_font(cx);
                lines = lines.child(div().child(sent.url.clone()));
                if let Some(cert) = &sent.cert {
                    lines = lines.child(div().child(format!("証明書: {cert}")));
                }
                for (name, value) in &sent.headers {
                    lines = lines.child(div().child(format!("{name}: {value}")));
                }
                if !sent.body.is_empty() {
                    lines = lines.child(
                        div()
                            .mt_1()
                            .p_1()
                            .rounded(feel::md())
                            .bg(theme.background)
                            .child(sent.body.clone()),
                    );
                }
                if let State::Failed { error } = &sent.state {
                    lines = lines.child(div().text_color(theme.danger).child(error.clone()));
                }
                lines
            });
            list = list.child(
                col()
                    .id(("net-sent", n as usize))
                    .px_2()
                    .py_1()
                    .rounded(feel::md())
                    .bg(theme.secondary)
                    .cursor_pointer()
                    .lit(theme.secondary_hover, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.shown.remove(&n) {
                            this.shown.insert(n);
                        }
                        cx.notify();
                    }))
                    .child(
                        row()
                            .gap_2()
                            .text_sm()
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .mono_font(cx)
                                    .child(clock(sent.at)),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .mono_font(cx)
                                    .child(sent.method.clone()),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(sent.url.clone()))
                            .when(sent.cert.is_some(), |d| {
                                d.child(app_icon("file-key").size_3p5().flex_none())
                            })
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .mono_font(cx)
                                    .text_color(if bad {
                                        theme.danger
                                    } else {
                                        theme.muted_foreground
                                    })
                                    .child(state),
                            ),
                    )
                    .children(detail)
                    .test_support(),
            );
        }
        list
    }
}

fn clock(at: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

pub(crate) fn state_label(state: &State) -> (String, bool) {
    match state {
        State::Waiting => ("許可待ち".into(), false),
        State::Sending => ("送信中".into(), false),
        State::Done { status, received } => (
            format!("{status} · {}", format_bytes(*received as u64)),
            !(200..400).contains(status),
        ),
        State::Failed { .. } => ("失敗".into(), true),
        State::Refused => ("拒否".into(), true),
    }
}

pub(crate) fn toolbar_button(view: &Entity<NetView>, cx: &App) -> Option<AnyElement> {
    let artifact = view.read(cx).artifact(cx)?;
    let (count, busy) = {
        let net = &view.read(cx).terms.read(cx).net;
        let count = net.log_of(&artifact).count();
        if count == 0 && net.hosts_of(&artifact).next().is_none() {
            return None;
        }
        let busy = net
            .log_of(&artifact)
            .any(|s| matches!(s.state, State::Waiting | State::Sending));
        (count, busy)
    };
    let theme = cx.theme().clone();
    let anchor = view.read(cx).anchor.clone();
    let view = view.clone();
    let tip: SharedString = if count == 0 {
        "通信".into()
    } else {
        format!("通信 {count} 件").into()
    };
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
                button("open-net")
                    .icon(app_icon("arrow-up-down"))
                    .ghost()
                    .small()
                    .tooltip(tip)
                    .tooltip_placement(Placement::Top)
                    .on_click(move |_, window, cx| {
                        view.update(cx, |view, cx| view.toggle(window, cx))
                    }),
            ))
            .when(busy, |d| {
                d.child(
                    div()
                        .id("open-net-busy")
                        .absolute()
                        .left(px(6.))
                        .right(px(6.))
                        .bottom(px(3.))
                        .h(px(2.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(theme.muted)
                        .child(crate::browser::loading_line(theme.primary))
                        .test_support(),
                )
            })
            .into_any_element(),
    )
}

impl Render for NetView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = self.ask_bar(cx);
        let artifact = self.artifact(cx);
        if self.open && artifact.is_none() {
            self.open = false;
        }
        let Some(artifact) = artifact.filter(|_| self.open) else {
            return div().flex_none().children(bar).into_any_element();
        };
        let page = (self.page)(cx);
        let theme = cx.theme().clone();
        let anchor = self.anchor.get();
        let error = self.terms.read(cx).net.error.clone();
        let adding_here = self.adding.as_ref().is_some_and(|a| a.ask.is_none());
        let section = |title: &'static str| {
            div()
                .pt_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(title)
        };
        let panel = col()
            .id("net")
            .key_context(crate::shell_keys::NET)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &crate::shell_keys::CloseNet, _, cx| {
                this.hide(cx);
            }))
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
            .drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(cx.theme().accent))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths.paths().first() {
                    this.add_file(path.clone(), None, window, cx);
                }
            }))
            .child(
                row()
                    .child(div().flex_1().text_base().child("通信"))
                    .child(feel::gloss(
                        button("net-close")
                            .icon(app_icon("x"))
                            .tooltip("閉じる（Esc）")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hide(cx);
                            })),
                    )),
            )
            .when_some(error, |d, error| {
                d.child(
                    div()
                        .id("net-error")
                        .text_sm()
                        .text_color(theme.danger)
                        .child(error)
                        .test_support(),
                )
            })
            .child(
                div()
                    .id("net-scroll")
                    .flex_1()
                    .min_h_0()
                    .max_h(px(480.))
                    .overflow_y_scrollbar()
                    .child(
                        col()
                            .gap_2()
                            .child(section("送り先"))
                            .child(self.hosts(&artifact, cx))
                            .child(
                                row().child(div().flex_1().child(section("証明書"))).child(
                                    feel::gloss(
                                        button("net-cert-pick")
                                            .icon(app_icon("plus"))
                                            .tooltip("p12 を追加")
                                            .ghost()
                                            .small()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.pick_file(None, window, cx)
                                            })),
                                    ),
                                ),
                            )
                            .children(adding_here.then(|| self.adding_row(cx)).flatten())
                            .child(self.certs(cx))
                            .child(section("記録"))
                            .child(self.log(&artifact, cx)),
                    ),
            )
            .test_support()
            .with_animation(
                ("net-in", self.opens),
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                |d, t| d.opacity(0.3 + 0.7 * t).mt(px(-8. * (1. - t))),
            );
        div()
            .flex_none()
            .children(bar)
            .child(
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
                    ),
            )
            .into_any_element()
    }
}
