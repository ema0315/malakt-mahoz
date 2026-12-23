use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::phones::Phone;
use malakt_core::{lock, view, Id};

use crate::clock::{self, BarHold};
use crate::date_pick::pill;
use crate::db;
use crate::feel;
use crate::mcp_keys::ENTRY_ROW_HEIGHT;
use crate::passkey::{self, Passkey};
use crate::press::button;
use crate::remote::{self, Door, Remote};
use crate::render::{app_icon, col, px, row, Framed};
use crate::shadow::{Elevate, Elevation};
use crate::state::MainView;

pub const TITLE: &str = "デバイス間同期";
const QUIET: i32 = 4;
const CODE_SIZE: Pixels = px(190.);
const WINDOW_KEY: &str = "window.sync";

actions!(sync_window, [CloseSyncEdit]);

struct Opened(AnyWindowHandle);

impl Global for Opened {}

type Runs = Vec<(i32, i32, i32)>;

pub(crate) fn dark_runs(text: &str) -> Option<(i32, Runs)> {
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let side = code.size();
    let mut runs = Vec::new();
    for y in 0..side {
        let mut x = 0;
        while x < side {
            let from = x;
            while x < side && code.get_module(x, y) {
                x += 1;
            }
            if x > from {
                runs.push((from, y, x - from));
            }
            x += 1;
        }
    }
    Some((side, runs))
}

fn code_picture(text: &str) -> Option<impl IntoElement> {
    let (side, runs) = dark_runs(text)?;
    let art = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scale = window.scale_factor();
            let whole = f32::from(bounds.size.width);
            let cell = (whole * scale / (side + 2 * QUIET) as f32).floor().max(1.) / scale;
            let margin = (whole - cell * side as f32) / 2.;
            let at = |n: i32| gpui_kit::px(margin + cell * n as f32);
            for (x, y, width) in &runs {
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.origin.x + at(*x), bounds.origin.y + at(*y)),
                        size(gpui_kit::px(cell * *width as f32), gpui_kit::px(cell)),
                    ),
                    gpui_kit::black(),
                ));
            }
        },
    )
    .size_full();
    Some(
        div()
            .id("sync-code")
            .flex_none()
            .size(CODE_SIZE)
            .rounded(feel::md())
            .overflow_hidden()
            .bg(gpui_kit::white())
            .child(art)
            .test_support(),
    )
}

fn last_seen(phone: &Phone, online: bool) -> String {
    match phone.used_at {
        _ if online => "接続中".into(),
        Some(at) => format!("最終接続 {}", view::format_datetime(at)),
        None => "未接続".into(),
    }
}

pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", CloseSyncEdit, Some("SyncWindow"))]);
}

pub fn window(cx: &App) -> Option<AnyWindowHandle> {
    let handle = cx.try_global::<Opened>()?.0;
    cx.windows().contains(&handle).then_some(handle)
}

pub fn open_anywhere(cx: &mut App) {
    if crate::ipc::is_child(cx) {
        crate::ipc::allow_foreground();
        crate::ipc::tell_parent(
            serde_json::json!({ "spawn": crate::child::Open::Sync.arg() }),
            cx,
        );
        return;
    }
    if let Err(error) = open(cx) {
        crate::ai::shared(cx).update(cx, |s, cx| {
            s.set_error(
                Some(format!("ウィンドウを開けませんでした: {error}").into()),
                cx,
            )
        });
    }
}

pub fn open(cx: &mut App) -> Result<Option<AnyWindowHandle>> {
    if db::locked(cx) {
        crate::profile_menu::come_to_front(cx);
        return Ok(None);
    }
    if let Some(handle) = window(cx) {
        handle.update(cx, |_, window, _| window.activate_window())?;
        return Ok(Some(handle));
    }
    let options = clock::window_options(
        TITLE,
        WINDOW_KEY,
        size(px(400.), px(620.)),
        size(px(340.), px(420.)),
        cx,
    );
    let (handle, _) = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| SyncWindow::new(window, cx))
    })?;
    cx.set_global(Opened(handle));
    crate::guard_close(handle, cx);
    crate::ipc::window_opened(handle, cx);
    crate::profile_icon::opened(handle, cx);
    crate::app_look::titled_window(handle, Some(TITLE), cx);
    handle.update(cx, |_, window, _| window.activate_window())?;
    Ok(Some(handle))
}

pub struct SyncWindow {
    remote: Entity<Remote>,
    focus: FocusHandle,
    bar_pressed: bool,
    pub removing: Option<Id>,
    typed: bool,
    copied: bool,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl SyncWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let remote = remote::shared(cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        remote.update(cx, |remote, cx| {
            if remote.door.code.is_none() && remote.door.joining.is_none() && remote.door.on {
                remote.offer(cx);
            }
            remote.nearby(cx);
        });
        let subscriptions = vec![
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.remote.update(cx, |remote, cx| remote.nearby(cx));
                }
            }),
            cx.observe(&remote, |this, remote, cx| {
                if remote.read(cx).door.code.is_none() {
                    this.typed = false;
                    this.copied = false;
                }
                cx.notify()
            }),
            cx.observe(&db::shared(cx), |this, _, cx| {
                if db::locked(cx) {
                    this.removing = None;
                }
                cx.notify()
            }),
            cx.on_release(|this, cx| {
                let remote = this.remote.clone();
                cx.defer(move |cx| remote.update(cx, |remote, cx| remote.withdraw(cx)));
            }),
        ];
        Self {
            remote,
            focus,
            bar_pressed: false,
            removing: None,
            typed: false,
            copied: false,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    fn door(&self, cx: &App) -> Door {
        self.remote.read(cx).door.clone()
    }

    fn verified(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: fn(&mut Self, &mut Context<Self>),
    ) {
        let verify = cx.global::<Passkey>().0.clone();
        let request = passkey::Request {
            app: crate::APP_NAME.into(),
            action: action.into(),
            window: passkey::native_window(window),
        };
        if !db::begin_verifying(cx) {
            return;
        }
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { verify(request) }).await;
            cx.update(db::end_verifying);
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => done(this, cx),
                    Err(failure) => this.error = Some(failure.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn enable_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.verified("ロックを有効にする", window, cx, |this, cx| {
            let enabled = db::shared(cx).update(cx, |db, cx| {
                let enabled = lock::enable(&mut db.store);
                cx.notify();
                enabled
            });
            match enabled {
                Ok(()) => {
                    db::sync_open_mark(cx);
                    this.turn(true, cx);
                }
                Err(e) => this.error = Some(format!("ロックを有効にできませんでした: {e}").into()),
            }
        });
    }

    fn turn(&mut self, on: bool, cx: &mut Context<Self>) {
        self.remote.update(cx, |remote, cx| {
            remote.turn(on, cx);
            if on {
                remote.offer(cx);
            }
        });
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.removing.take() {
            self.remote.update(cx, |remote, cx| remote.remove(&id, cx));
        }
        cx.notify();
    }

    fn copy_code(&mut self, cx: &mut Context<Self>) {
        if let Some(code) = self.door(cx).typed {
            cx.write_to_clipboard(ClipboardItem::new_string(code));
            self.copied = true;
        }
        cx.notify();
    }

    fn close_edit(&mut self, cx: &mut Context<Self>) {
        if self.removing.take().is_none() && self.error.take().is_none() {
            cx.propagate();
        }
        cx.notify();
    }

    fn render_bar(&self, locked: bool, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let door = self.door(cx);
        let mut right = Vec::new();
        if !locked && db::lock_enabled(cx) {
            right.push(
                div()
                    .px_1()
                    .child(
                        Switch::new("sync-on")
                            .checked(door.on)
                            .small()
                            .on_click(cx.listener(|this, on: &bool, _, cx| this.turn(*on, cx))),
                    )
                    .into_any_element(),
            );
        }
        let profile = &crate::profiles::global(cx).profile;
        let name = format!("{TITLE}　{}", profile.label());
        let icon = div()
            .px_1()
            .child(crate::profile_menu::glyph(profile, cx).size_4())
            .into_any_element();
        clock::bar("sync-bar", icon, name.into(), right, window, cx)
    }

    fn render_locked(&self, cx: &mut Context<Self>) -> Div {
        let verifying = db::shared(cx).read(cx).verifying;
        self.middle(
            "lock",
            "ロックされています",
            button("sync-unlock")
                .icon(app_icon("fingerprint-pattern"))
                .label("パスキーで解除")
                .primary()
                .loading(verifying)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.verified("ロックを解除", window, cx, |_, cx| db::unlock(cx))
                })),
            cx,
        )
    }

    fn middle(&self, icon: &str, text: &'static str, button: impl IntoElement, cx: &App) -> Div {
        let theme = cx.theme();
        col()
            .items_center()
            .gap_4()
            .py_8()
            .child(
                app_icon(icon)
                    .size(px(44.))
                    .text_color(theme.muted_foreground),
            )
            .child(div().text_center().child(text))
            .child(button)
    }

    fn render_add(&self, door: &Door, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !db::lock_enabled(cx) {
            let verifying = db::shared(cx).read(cx).verifying;
            let ask = button("sync-lock")
                .icon(app_icon("fingerprint-pattern"))
                .label("ロックをオンにする")
                .primary()
                .loading(verifying)
                .on_click(cx.listener(|this, _, window, cx| this.enable_lock(window, cx)));
            let text = "アプリのロックをオンにする必要があります";
            return Some(self.middle("lock", text, ask, cx).into_any_element());
        }
        if !door.on {
            return None;
        }
        if let Some((name, asked)) = &door.joining {
            return Some(self.question(name, *asked, door.edit, cx));
        }
        if let Some(name) = &door.asking {
            return Some(self.asking(name, door.edit, cx));
        }
        if let Some(code) = &door.code {
            return Some(self.code(code, door, cx));
        }
        if door.busy || (door.error.is_some() && door.port.is_none()) {
            return None;
        }
        if !door.on_lan() {
            let look = button("sync-look")
                .icon(app_icon("refresh-cw"))
                .label("再確認")
                .framed(cx)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.remote.update(cx, |remote, cx| remote.look(cx));
                }));
            let text = "ネットワークに接続していません";
            return Some(self.middle("wifi-off", text, look, cx).into_any_element());
        }
        let add = button("sync-add")
            .icon(app_icon("qr-code"))
            .label("端末を追加")
            .framed(cx)
            .on_click(cx.listener(|this, _, _, cx| {
                this.remote.update(cx, |remote, cx| remote.offer(cx));
            }));
        Some(row().justify_center().py_4().child(add).into_any_element())
    }

    fn access(
        &self,
        name: &'static str,
        ix: usize,
        edit: bool,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Remote, bool, &mut Context<Remote>) + Clone + 'static,
    ) -> Div {
        let mut both = row().flex_none().gap_1();
        for (n, (label, on)) in [("編集", true), ("閲覧のみ", false)]
            .into_iter()
            .enumerate()
        {
            let set = set.clone();
            both = both.child(
                pill((name, ix * 2 + n), label, edit == on, false, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.remote.update(cx, |remote, cx| set(remote, on, cx));
                    }))
                    .test_support(),
            );
        }
        both
    }

    fn code(&self, code: &str, door: &Door, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let until = door.until.map(|at| {
            let time = view::format_chat_time(at, malakt_core::now_ms());
            let shown = format!("期限 {time}");
            div().text_xs().text_color(muted).child(shown)
        });
        let turn = button("sync-code-turn")
            .icon(app_icon(if self.typed { "qr-code" } else { "keyboard" }))
            .label(if self.typed {
                "QR を表示"
            } else {
                "コードを表示"
            })
            .framed(cx)
            .small()
            .on_click(cx.listener(|this, _, _, cx| {
                this.typed = !this.typed;
                this.copied = false;
                cx.notify();
            }));
        let typed = door.typed.as_deref().filter(|_| self.typed);
        let shown = match typed {
            Some(typed) => Some(self.typed_code(typed, cx)),
            None => code_picture(code).map(IntoElement::into_any_element),
        };
        col()
            .items_center()
            .gap_3()
            .child(self.access("sync-new-access", 0, door.edit, cx, Remote::set_edit))
            .children(shown)
            .child(
                row()
                    .flex_wrap()
                    .justify_center()
                    .gap_3()
                    .children(until)
                    .child(turn),
            )
            .into_any_element()
    }

    fn typed_code(&self, typed: &str, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let parts: Vec<&str> = typed.split(' ').collect();
        let line = |parts: &[&str]| {
            row()
                .justify_center()
                .gap_3()
                .children(parts.iter().map(|part| div().child((*part).to_owned())))
        };
        col()
            .id("sync-typed")
            .aria_label(typed.to_owned())
            .flex_none()
            .size(CODE_SIZE)
            .justify_center()
            .gap_3()
            .rounded(feel::md())
            .overflow_hidden()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .hover(|d| d.bg(theme.accent))
            .cursor_pointer()
            .font_family(theme.mono_font_family.clone())
            .text_xl()
            .children(parts.chunks(2).map(line))
            .child(
                row()
                    .justify_center()
                    .gap_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(app_icon(if self.copied { "check" } else { "copy" }).size_3())
                    .child(if self.copied {
                        "コピー済み"
                    } else {
                        "コピー"
                    }),
            )
            .on_click(cx.listener(|this, _, _, cx| this.copy_code(cx)))
            .test_support()
            .into_any_element()
    }

    fn asking(&self, name: &str, edit: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        col()
            .items_center()
            .gap_3()
            .py_4()
            .child(
                app_icon("smartphone")
                    .size(px(44.))
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .id("sync-asking")
                    .aria_label(name.to_owned())
                    .max_w_full()
                    .text_xl()
                    .truncate()
                    .child(name.to_owned())
                    .test_support(),
            )
            .child(self.access("sync-new-access", 0, edit, cx, Remote::set_edit))
            .child("相手の端末で「はい」を押してください")
            .child(
                button("sync-ask-stop")
                    .label("中止")
                    .framed(cx)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.remote.update(cx, |remote, cx| remote.offer(cx));
                    })),
            )
            .into_any_element()
    }

    fn near(&self, door: &Door, cx: &mut Context<Self>) -> Option<Div> {
        if !door.on || !door.outside || door.needs_lock || door.near.is_empty() {
            return None;
        }
        let theme = cx.theme().clone();
        let rows = door.near.iter().enumerate().map(|(ix, near)| {
            let id = near.id.clone();
            row()
                .id(("sync-near", ix))
                .aria_label(near.name.clone())
                .gap_3()
                .min_h(ENTRY_ROW_HEIGHT)
                .pl_3()
                .pr_1()
                .rounded(feel::md())
                .border_1()
                .border_color(theme.border)
                .child(
                    app_icon("smartphone")
                        .size_4()
                        .flex_none()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .truncate()
                        .child(near.name.clone()),
                )
                .child(if near.online {
                    button(("sync-ask", ix))
                        .icon(app_icon("plus"))
                        .ghost()
                        .small()
                        .tooltip("登録")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remote.update(cx, |remote, cx| remote.ask(&id, cx));
                        }))
                        .into_any_element()
                } else {
                    div()
                        .pr_2()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("オフライン")
                        .into_any_element()
                })
                .test_support()
        });
        Some(col().gap_2().children(rows.collect::<Vec<_>>()))
    }

    fn question(&self, name: &str, asked: u64, edit: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        col()
            .items_center()
            .gap_1()
            .py_4()
            .child(
                app_icon("smartphone")
                    .size(px(44.))
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .id("sync-joining")
                    .aria_label(name.to_owned())
                    .max_w_full()
                    .pt_2()
                    .text_xl()
                    .truncate()
                    .child(name.to_owned())
                    .test_support(),
            )
            .child(self.access("sync-new-access", 0, edit, cx, Remote::set_edit))
            .child(div().pt_4().pb_2().child("同期しますか？"))
            .child(
                row()
                    .gap_2()
                    .child(
                        button("sync-no")
                            .label("いいえ")
                            .framed(cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.remote.update(cx, |remote, cx| remote.deny(cx));
                            })),
                    )
                    .child(
                        button("sync-yes")
                            .label("はい")
                            .primary()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.remote.update(cx, |remote, cx| remote.allow(asked, cx));
                            })),
                    ),
            )
            .into_any_element()
    }

    fn outside(&self, door: &Door, cx: &mut Context<Self>) -> Option<Div> {
        let shown = door.on && (door.outside || self.remote.read(cx).has_outside());
        shown.then(|| {
            row()
                .gap_3()
                .py_3()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(div().flex_1().min_w_0().text_sm().child("Tailscale で接続"))
                .child(
                    Switch::new("sync-outside")
                        .checked(door.outside)
                        .small()
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            let on = *on;
                            this.remote
                                .update(cx, |remote, cx| remote.set_outside(on, cx));
                        })),
                )
        })
    }

    fn device(&self, ix: usize, phone: &Phone, door: &Door, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let online = door.online.contains(&phone.id);
        let name = div().text_sm().truncate().child(phone.name.clone());
        let (id, gone) = (phone.id.clone(), phone.id.clone());
        let access = self.access(
            "sync-access",
            ix,
            phone.can_edit,
            cx,
            move |remote, on, cx| remote.can_edit(&id, on, cx),
        );
        row()
            .id(("sync-device", ix))
            .aria_label(phone.name.clone())
            .flex_wrap()
            .gap_3()
            .min_h(ENTRY_ROW_HEIGHT)
            .pl_3()
            .pr_1()
            .py_2()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .child(
                app_icon("smartphone")
                    .size_4()
                    .flex_none()
                    .text_color(if online {
                        theme.success
                    } else {
                        theme.muted_foreground
                    }),
            )
            .child(
                col().flex_1().min_w(px(110.)).gap_0p5().child(name).child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .truncate()
                        .child(last_seen(phone, online)),
                ),
            )
            .child(
                row().flex_none().child(access).child(
                    button(("sync-remove", ix))
                        .icon(app_icon("trash"))
                        .ghost()
                        .small()
                        .tooltip("登録を取り消す")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.removing = Some(gone.clone());
                            cx.notify();
                        })),
                ),
            )
            .test_support()
            .into_any_element()
    }

    fn removal(&self, phones: &[Phone], cx: &mut Context<Self>) -> Option<Div> {
        let theme = cx.theme().clone();
        let phone = phones
            .iter()
            .find(|phone| self.removing.as_ref() == Some(&phone.id))?;
        let ask = format!("「{}」の登録を取り消しますか？", phone.name);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .bg(theme.overlay)
                .child(
                    col()
                        .id("sync-removal")
                        .w_full()
                        .max_w(px(360.))
                        .p_4()
                        .gap_4()
                        .rounded(feel::lg())
                        .overflow_hidden()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.background)
                        .elevate(Elevation::High, cx)
                        .child(ask)
                        .child(
                            row()
                                .justify_end()
                                .gap_2()
                                .child(button("sync-remove-no").label("いいえ").ghost().on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.removing = None;
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    button("sync-remove-yes")
                                        .label("はい")
                                        .danger()
                                        .on_click(cx.listener(|this, _, _, cx| this.remove(cx))),
                                ),
                        )
                        .test_support(),
                ),
        )
    }

    fn render_body(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let door = self.door(cx);
        let phones = self.remote.read(cx).phones(cx);
        let devices = phones
            .iter()
            .enumerate()
            .map(|(ix, phone)| self.device(ix, phone, &door, cx))
            .collect::<Vec<_>>();
        let muted = cx.theme().muted_foreground;
        let problem = door.error.as_ref().or(door.blocked.as_ref());
        let problem = problem.map(|error| {
            let error = malakt_ai::brief(error).to_owned();
            div()
                .id("sync-problem")
                .aria_label(error.clone())
                .text_sm()
                .text_color(cx.theme().danger)
                .child(error)
                .test_support()
        });
        let body = col()
            .p_4()
            .gap_4()
            .children(problem)
            .children(self.render_add(&door, cx))
            .children(self.outside(&door, cx))
            .children(self.near(&door, cx))
            .when(!devices.is_empty(), |d| {
                d.child(
                    col()
                        .gap_2()
                        .child(div().text_xs().text_color(muted).child("同期中"))
                        .children(devices),
                )
            });
        div()
            .id("sync-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(body)
    }
}

impl BarHold for SyncWindow {
    fn bar_pressed(&mut self) -> &mut bool {
        &mut self.bar_pressed
    }
}

impl Render for SyncWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let locked = db::locked(cx);
        let phones = self.remote.read(cx).phones(cx);
        let dialog = self.removal(&phones, cx).filter(|_| !locked);
        let body = if locked {
            self.render_locked(cx).into_any_element()
        } else {
            self.render_body(cx).into_any_element()
        };
        col()
            .id("sync-window")
            .key_context("SyncWindow")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(cx.listener(|this, _: &CloseSyncEdit, _, cx| this.close_edit(cx)))
            .child(crate::autoscroll::layer(window, cx))
            .child(db::input_watcher())
            .child(self.render_bar(locked, window, cx))
            .children(self.error.clone().map(|error| {
                clock::error_row("sync", error, cx, |this, cx| {
                    this.error = None;
                    cx.notify();
                })
            }))
            .child(body)
            .children(dialog)
            .test_support()
    }
}

impl MainView {
    pub(crate) fn sync_entry(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let profile = crate::profiles::global(cx).profile.clone();
        let count = remote::shared(cx).read(cx).phones(cx).len();
        row()
            .flex_wrap()
            .gap_3()
            .min_h(ENTRY_ROW_HEIGHT)
            .px_3()
            .py_2()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .child(crate::profile_menu::glyph(&profile, cx).size_4())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .truncate()
                    .child(profile.label().to_owned()),
            )
            .when(count > 0, |d| {
                d.child(
                    row()
                        .gap_1()
                        .text_sm()
                        .child(app_icon("smartphone").size_4())
                        .child(count.to_string()),
                )
            })
            .child(feel::gloss(
                button("open-sync")
                    .icon(app_icon("refresh-cw"))
                    .label(TITLE)
                    .framed(cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.defer(open_anywhere))),
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::dark_runs;

    #[test]
    fn the_picture_of_a_code_has_the_three_corner_marks() {
        let (side, runs) = dark_runs("malakt-link:q7xk2mvp").unwrap();
        assert!(side >= 21);
        for corner in [(0, 0, 7), (side - 7, 0, 7), (0, side - 1, 7)] {
            assert!(runs.contains(&corner), "{corner:?}");
        }
        assert!(runs.iter().all(|(x, _, width)| x + width <= side));
    }
}
