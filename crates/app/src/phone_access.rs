use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::*;
use malakt_core::phones::Phone;
use malakt_core::{view, Id};

use crate::date_pick::pill;
use crate::feel::{self, Lit};
use crate::fonts::MonoFont;
use crate::mcp_keys::{detail_line, empty_line, lock_access_label, ENTRY_ROW_HEIGHT};
use crate::press::button;
use crate::remote::{self, Door};
use crate::render::{app_icon, col, px, row, Framed};
use crate::state::{MainView, SubModal};

const QUIET: i32 = 4;
const CODE_SIZE: Pixels = px(190.);
const TAILSCALE: &str = "https://tailscale.com/download";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PhoneSettings {
    pub open: Option<Id>,
    pub naming: Option<Id>,
    named: String,
    pub removing: Option<Id>,
    unlocking: Option<Id>,
}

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
            .id("phone-code")
            .flex_none()
            .size(CODE_SIZE)
            .rounded(feel::md())
            .overflow_hidden()
            .bg(gpui_kit::white())
            .child(art)
            .test_support(),
    )
}

fn spaced(digits: &str) -> String {
    match digits.split_at_checked(3) {
        Some((left, right)) => format!("{left} {right}"),
        None => digits.to_owned(),
    }
}

fn last_seen(phone: &Phone, online: bool) -> String {
    match phone.used_at {
        _ if online => "接続中".into(),
        Some(at) => format!("最終接続 {}", view::format_datetime(at)),
        None => "未接続".into(),
    }
}

impl MainView {
    fn phone(&self, id: &str, cx: &App) -> Option<Phone> {
        let phones = remote::shared(cx).read(cx).phones(cx);
        phones.into_iter().find(|phone| phone.id == id)
    }

    pub(crate) fn close_phone(&mut self) -> bool {
        self.phones.naming.take().is_some() || self.phones.open.take().is_some()
    }

    pub fn rename_phone(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(phone) = self.phone(&id, cx) else {
            return;
        };
        self.phones.named = phone.name.clone();
        self.inputs.phone_name.update(cx, |s, cx| {
            s.set_value(phone.name, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.phones.naming = Some(id);
        cx.notify();
    }

    pub fn save_phone_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.phones.naming.take() else {
            return;
        };
        let name = self.inputs.phone_name.read(cx).value().trim().to_owned();
        if !name.is_empty() && name != self.phones.named {
            remote::shared(cx).update(cx, |remote, cx| remote.rename(&id, &name, cx));
        }
        self.leave_input(&self.inputs.phone_name.clone(), window, cx);
        cx.notify();
    }

    pub fn set_phone_while_locked(
        &mut self,
        id: Id,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(phone) = self.phone(&id, cx).filter(|p| p.while_locked != on) else {
            return;
        };
        if !on || !self.lock_enabled(cx) {
            remote::shared(cx).update(cx, |remote, cx| remote.while_locked(&phone.id, on, cx));
            return;
        }
        self.phones.unlocking = Some(id);
        let what = "ロック中もこのスマホからの接続を許可する";
        self.with_passkey(what, window, cx, |this, cx| {
            if let Some(id) = this.phones.unlocking.take() {
                remote::shared(cx).update(cx, |remote, cx| remote.while_locked(&id, true, cx));
            }
        });
    }

    fn remove_phone(&mut self, cx: &mut Context<Self>) {
        self.sub_modal = None;
        if let Some(id) = self.phones.removing.take() {
            self.phones.open = None;
            remote::shared(cx).update(cx, |remote, cx| remote.remove(&id, cx));
        }
        cx.notify();
    }

    fn copy_phone_code(&mut self, cx: &mut Context<Self>) {
        let code = remote::shared(cx).read(cx).door.code.clone();
        if let Some(code) = code {
            cx.write_to_clipboard(ClipboardItem::new_string(code));
            self.show_notice("コードをコピーしました。".into());
        }
        cx.notify();
    }

    pub(crate) fn phone_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(phone) = self.phones.open.as_ref().and_then(|id| self.phone(id, cx)) {
            return self.phone_detail(phone, cx);
        }
        let door = remote::shared(cx).read(cx).door.clone();
        let theme = cx.theme().clone();
        let phones = remote::shared(cx).read(cx).phones(cx);
        let ready = !door.addresses.is_empty();
        let head = row()
            .gap_4()
            .child(div().flex_1().min_w_0().text_sm().child("スマホからの接続"))
            .child(crate::render::on_off(
                door.on,
                Switch::new("phone-access")
                    .checked(door.on)
                    .on_click(cx.listener(|_, on: &bool, _, cx| {
                        let on = *on;
                        remote::shared(cx).update(cx, |remote, cx| remote.turn(on, cx));
                    })),
                cx,
            ));
        let asked = door.joining.is_some() || door.code.is_some();
        let failed = door.error.is_some() || door.blocked.is_some();
        let none = phones.is_empty() && door.on && !failed && !asked;
        let list = (!phones.is_empty()).then(|| {
            col()
                .gap_2()
                .children(phones.iter().enumerate().map(|(ix, phone)| {
                    let online = door.online.contains(&phone.id);
                    self.phone_row(ix, phone, online, cx)
                }))
        });
        let asking = match (&door.joining, &door.code) {
            (Some((name, digits)), _) => Some(self.phone_question(name, digits, cx)),
            (None, Some(code)) => Some(self.phone_code(code, door.until, cx)),
            (None, None) => None,
        };
        let add = (asking.is_none() && door.on && ready).then(|| {
            row().child(feel::gloss(
                button("phone-add")
                    .icon(app_icon("plus"))
                    .label("スマホを追加")
                    .framed(cx)
                    .on_click(cx.listener(|_, _, _, cx| {
                        remote::shared(cx).update(cx, |remote, cx| remote.offer(cx));
                    })),
            ))
        });
        col()
            .gap_3()
            .child(head)
            .children(self.door_state(&door, cx))
            .children(asking)
            .children(none.then(|| empty_line("phone-none", "スマホなし", &theme)))
            .children(list)
            .children(add)
            .into_any_element()
    }

    fn door_state(&self, door: &Door, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        if let Some(error) = door.error.as_ref().or(door.blocked.as_ref()) {
            let error = malakt_ai::brief(error).to_owned();
            return Some(
                row()
                    .id("phone-error")
                    .aria_label(error.clone())
                    .gap_1p5()
                    .items_start()
                    .child(
                        app_icon("circle-alert")
                            .size_4()
                            .flex_none()
                            .mt_0p5()
                            .text_color(theme.danger),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .text_color(theme.danger)
                            .child(error),
                    )
                    .test_support()
                    .into_any_element(),
            );
        }
        if !door.on {
            return None;
        }
        let line = |color: Hsla, text: &'static str| {
            row()
                .gap_2()
                .flex_wrap()
                .child(div().size_2().flex_none().rounded_full().bg(color))
                .child(
                    div()
                        .id("phone-state")
                        .aria_label(text)
                        .text_sm()
                        .text_color(theme.foreground)
                        .child(text)
                        .test_support(),
                )
        };
        if door.busy {
            return Some(line(theme.muted_foreground, "準備中").into_any_element());
        }
        let port = door.port.unwrap_or_default();
        let Some(first) = door.addresses.first() else {
            return Some(
                line(theme.muted_foreground, "Tailscale 未接続")
                    .child(feel::gloss(
                        button("phone-look")
                            .icon(app_icon("refresh-cw"))
                            .ghost()
                            .small()
                            .tooltip("再確認")
                            .on_click(cx.listener(|_, _, _, cx| {
                                remote::shared(cx).update(cx, |remote, cx| remote.look(cx));
                            })),
                    ))
                    .child(feel::gloss(
                        button("phone-tailscale")
                            .icon(app_icon("external-link"))
                            .label("Tailscale")
                            .ghost()
                            .small()
                            .on_click(|_, _, cx| cx.open_url(TAILSCALE)),
                    ))
                    .into_any_element(),
            );
        };
        let address = format!("{first}:{port}");
        Some(
            line(theme.success, "受付中")
                .child(
                    div()
                        .id("phone-address")
                        .aria_label(address.clone())
                        .min_w_0()
                        .text_sm()
                        .mono_font(cx)
                        .child(address)
                        .test_support(),
                )
                .into_any_element(),
        )
    }

    fn phone_row(
        &self,
        ix: usize,
        phone: &Phone,
        online: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let id = phone.id.clone();
        let mut facts = vec![last_seen(phone, online)];
        if phone.while_locked {
            facts.push("ロック中アクセス許可".into());
        }
        div()
            .id(("phone", ix))
            .aria_label(phone.name.clone())
            .flex()
            .items_center()
            .gap_3()
            .min_h(ENTRY_ROW_HEIGHT)
            .px_3()
            .py_2()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .cursor_pointer()
            .lit(theme.muted, cx)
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
                col()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().text_sm().truncate().child(phone.name.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(facts.join("・")),
                    ),
            )
            .child(
                app_icon("chevron-right")
                    .size_4()
                    .flex_none()
                    .text_color(theme.muted_foreground),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.phones.open = Some(id.clone());
                cx.notify();
            }))
            .test_support()
            .into_any_element()
    }

    fn phone_box(&self, cx: &App) -> Div {
        col()
            .gap_3()
            .p_3()
            .rounded(feel::md())
            .border_1()
            .border_color(cx.theme().border)
            .overflow_hidden()
    }

    fn phone_code(&self, code: &str, until: Option<i64>, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let quiet = |text: String| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        self.phone_box(cx).child(
            row()
                .flex_wrap()
                .gap_4()
                .children(code_picture(code))
                .child(
                    col()
                        .min_w_0()
                        .gap_2()
                        .child(quiet("スマホの「PC を追加」で読み取る".into()))
                        .children(
                            until.map(|at| quiet(format!("期限 {}", view::format_datetime(at)))),
                        )
                        .child(
                            row()
                                .flex_wrap()
                                .gap_1p5()
                                .child(feel::gloss(
                                    button("phone-code-copy")
                                        .icon(app_icon("copy"))
                                        .label("コードをコピー")
                                        .framed(cx)
                                        .small()
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.copy_phone_code(cx)),
                                        ),
                                ))
                                .child(feel::gloss(
                                    button("phone-code-stop")
                                        .label("中止")
                                        .ghost()
                                        .small()
                                        .on_click(cx.listener(|_, _, _, cx| {
                                            remote::shared(cx)
                                                .update(cx, |remote, cx| remote.withdraw(cx));
                                        })),
                                )),
                        ),
                ),
        )
    }

    fn phone_question(&self, name: &str, digits: &str, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let shown = digits.to_owned();
        self.phone_box(cx)
            .child(
                row()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        app_icon("smartphone")
                            .size_5()
                            .flex_none()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w(px(120.))
                            .gap_0p5()
                            .child(
                                div()
                                    .id("phone-joining")
                                    .aria_label(name.to_owned())
                                    .text_sm()
                                    .truncate()
                                    .child(name.to_owned())
                                    .test_support(),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("スマホの数字と同じなら許可"),
                            ),
                    )
                    .child(
                        div()
                            .id("phone-digits")
                            .aria_label(spaced(digits))
                            .flex_none()
                            .text_2xl()
                            .mono_font(cx)
                            .child(spaced(digits))
                            .test_support(),
                    ),
            )
            .child(
                row()
                    .justify_end()
                    .gap_2()
                    .child(feel::gloss(
                        button("phone-deny")
                            .label("拒否")
                            .ghost()
                            .on_click(cx.listener(|_, _, _, cx| {
                                remote::shared(cx).update(cx, |remote, cx| remote.deny(cx));
                            })),
                    ))
                    .child(feel::gloss(
                        button("phone-allow")
                            .label("許可")
                            .primary()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                remote::shared(cx)
                                    .update(cx, |remote, cx| remote.allow(&shown, cx));
                            })),
                    )),
            )
    }

    fn phone_name_control(&self, phone: &Phone, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        if self.phones.naming.as_ref() == Some(&phone.id) {
            return div()
                .on_mouse_down_out(
                    cx.listener(|this, _, window, cx| this.save_phone_name(window, cx)),
                )
                .child(
                    Input::new(&self.inputs.phone_name)
                        .id("phone-name-input")
                        .aria_label("スマホの名前")
                        .small()
                        .bg(theme.background)
                        .border_color(theme.ring),
                )
                .into_any_element();
        }
        let id = phone.id.clone();
        row()
            .child(
                row()
                    .id("phone-name")
                    .min_w_0()
                    .gap_1p5()
                    .px_2()
                    .ml(px(-8.))
                    .h(px(26.))
                    .rounded(feel::md())
                    .cursor_pointer()
                    .lit(theme.muted, cx)
                    .child(div().text_sm().truncate().child(phone.name.clone()))
                    .child(
                        app_icon("pencil")
                            .size_3p5()
                            .flex_none()
                            .text_color(theme.muted_foreground),
                    )
                    .tooltip(|window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("名前を変更").build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.rename_phone(id.clone(), window, cx)
                    }))
                    .test_support(),
            )
            .into_any_element()
    }

    fn phone_detail(&self, phone: Phone, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let online = remote::shared(cx).read(cx).door.online.contains(&phone.id);
        let words = |id: &'static str, text: String| {
            div()
                .id(id)
                .aria_label(text.clone())
                .pt_1()
                .text_sm()
                .child(text)
                .test_support()
                .into_any_element()
        };
        let mut locked = row().gap_1p5().flex_wrap();
        for (ix, on) in [true, false].into_iter().enumerate() {
            let id = phone.id.clone();
            locked = locked.child(
                pill(
                    ("phone-locked", ix),
                    lock_access_label(on),
                    phone.while_locked == on,
                    self.verifying(cx),
                    cx,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.set_phone_while_locked(id.clone(), on, window, cx)
                }))
                .test_support(),
            );
        }
        let lines = [
            ("名前", self.phone_name_control(&phone, cx)),
            ("状態", words("phone-online", last_seen(&phone, online))),
            ("ロック中", locked.into_any_element()),
            (
                "登録",
                words("phone-since", view::format_datetime(phone.created_at)),
            ),
        ];
        let mut body = col();
        for (ix, (label, content)) in lines.into_iter().enumerate() {
            body = body.child(detail_line(label, content, ix == 0, self.slim(), &theme));
        }
        let id = phone.id.clone();
        col()
            .id("phone-detail")
            .gap_2()
            .child(
                row().child(feel::gloss(
                    button("phone-back")
                        .icon(app_icon("chevron-left"))
                        .label("スマホからの接続")
                        .ghost()
                        .small()
                        .tooltip("一覧に戻る")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.phones = PhoneSettings::default();
                            cx.notify();
                        })),
                )),
            )
            .child(
                body.px_3()
                    .rounded(feel::md())
                    .border_1()
                    .border_color(theme.border),
            )
            .child(
                row().child(feel::gloss(
                    button("phone-remove")
                        .icon(app_icon("trash"))
                        .label("登録を取り消す")
                        .danger_framed(cx)
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.phones.removing = Some(id.clone());
                            this.sub_modal = Some(SubModal::RemovePhone);
                            cx.notify();
                        })),
                )),
            )
            .into_any_element()
    }

    pub(crate) fn phone_removal(&self, cx: &mut Context<Self>) -> Div {
        let name = self
            .phones
            .removing
            .as_ref()
            .and_then(|id| self.phone(id, cx))
            .map(|phone| phone.name)
            .unwrap_or_default();
        col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("「{name}」の登録を取り消しますか？")),
            )
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("phone-remove-no")
                            .label("いいえ")
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sub_modal = None;
                                cx.notify();
                            })),
                    ))
                    .child(feel::gloss(
                        button("phone-remove-yes")
                            .label("はい")
                            .danger()
                            .on_click(cx.listener(|this, _, _, cx| this.remove_phone(cx))),
                    )),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{dark_runs, spaced};

    #[test]
    fn the_picture_of_a_code_has_the_three_corner_marks() {
        let (side, runs) = dark_runs("malakt-link:q7xk2mvp").unwrap();
        assert!(side >= 21);
        for corner in [(0, 0, 7), (side - 7, 0, 7), (0, side - 1, 7)] {
            assert!(runs.contains(&corner), "{corner:?}");
        }
        assert!(runs.iter().all(|(x, _, width)| x + width <= side));
    }

    #[test]
    fn digits_are_shown_in_two_groups() {
        assert_eq!(spaced("482913"), "482 913");
    }
}
