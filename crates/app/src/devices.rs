use crate::db::{self, Db};
use crate::feel;
use crate::fonts::MonoFont;
use crate::press::button;
use crate::render::{app_icon, chip, col, row, Framed};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::peer::{Packet, Review, Selection};
use malakt_link::pair::{self, Event, Pair};
use malakt_words::{mark, say};
use std::time::Duration;

fn review_value(field: &str, value: &str) -> String {
    match (field, value) {
        (_, "") => say!("（なし）").into(),
        ("status", _) => malakt_core::Status::parse(value)
            .map_or(value, |s| s.label())
            .into(),
        _ => value.into(),
    }
}

fn field_label(field: &str) -> &str {
    match field {
        "title" => say!("タイトル"),
        "name" => say!("名前"),
        "description" => say!("説明"),
        "instructions" => say!("指示"),
        "memory" => say!("記憶"),
        "design" => say!("会話の装飾"),
        "due" => say!("期限"),
        "workspace" => say!("ワークスペース"),
        "parent" => say!("親"),
        "status" => say!("状態"),
        "start" => say!("開始日"),
        "priority" => say!("優先度"),
        "percent" => say!("進捗"),
        "parent_task" => say!("親タスク"),
        "links" => say!("副所属"),
        "categories" => say!("ラベル"),
        "urls" => say!("リンク"),
        "estimate" => say!("予想工数"),
        "time_basis" => say!("所要時間の基準"),
        "repeat" => say!("繰り返し"),
        "comment" => say!("コメント"),
        "task_ref" => say!("関連タスク"),
        "posted" => say!("作成時刻"),
        "comment_type" => say!("種類・返信先"),
        "pinned" => say!("ピン留め"),
        "resolved" => say!("解決済み"),
        "filename" => say!("添付名"),
        "bytes" => say!("添付内容"),
        "format" => say!("形式"),
        "body" => say!("本文"),
        "assets" => say!("素材"),
        other => other,
    }
}

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Connecting(Pair),
    Compare(Pair, String),
    Sending(Pair, Packet),
    Check(Review, Vec<Option<bool>>),
}

pub struct Devices {
    db: Entity<Db>,
    address: Entity<InputState>,
    scope: Selection,
    stage: Stage,
    message: String,
    failed: bool,
    generation: usize,
    _lock: Subscription,
}

impl Devices {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let db = db::shared(cx);
        let lock = cx.observe(&db, |this, db, cx| {
            if !db.read(cx).unlocked {
                this.finish(String::new(), cx);
            }
        });
        Self {
            db,
            address: cx.new(|cx| InputState::new(window, cx).placeholder(mark!("アドレス"))),
            scope: Selection::Tasks,
            stage: Stage::Idle,
            message: String::new(),
            failed: false,
            generation: 0,
            _lock: lock,
        }
    }

    fn finish(&mut self, message: String, cx: &mut Context<Self>) {
        self.generation += 1;
        self.stage = Stage::Idle;
        self.message = message;
        self.failed = false;
        cx.notify();
    }

    fn fail(&mut self, error: impl ToString, cx: &mut Context<Self>) {
        self.finish(error.to_string(), cx);
        self.failed = true;
    }

    pub fn start(&mut self, listen: Option<String>, cx: &mut Context<Self>) {
        if !self.db.read(cx).unlocked || !matches!(self.stage, Stage::Idle) {
            return;
        }
        let local = listen.is_some();
        let address = listen.unwrap_or_else(|| self.address.read(cx).value().trim().to_string());
        let connection = match Pair::start(self.scope, &address, local) {
            Ok(pair) => pair,
            Err(e) => return self.fail(e, cx),
        };
        self.message = if local {
            say!("接続を待っています")
        } else {
            say!("接続しています")
        }
        .into();
        self.failed = false;
        self.stage = Stage::Connecting(connection);
        self.generation += 1;
        let generation = self.generation;
        cx.notify();
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let more = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return false;
                }
                this.poll(cx);
                matches!(
                    this.stage,
                    Stage::Connecting(_) | Stage::Compare(..) | Stage::Sending(..)
                )
            });
            if !matches!(more, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        let pair = match &self.stage {
            Stage::Connecting(p) | Stage::Compare(p, _) | Stage::Sending(p, _) => p,
            _ => return,
        };
        let event = match pair.poll() {
            Ok(Some(event)) => event,
            Ok(None) => return,
            Err(e) => return self.fail(e, cx),
        };
        self.message.clear();
        self.stage = match (std::mem::take(&mut self.stage), event) {
            (Stage::Connecting(pair), Event::Code(code)) => Stage::Compare(pair, code),
            (Stage::Sending(_, local), Event::Received(remote)) => match local.review(remote) {
                Ok(review) => {
                    let count = review
                        .changes()
                        .iter()
                        .filter(|change| change.conflict)
                        .count();
                    Stage::Check(review, vec![None; count])
                }
                Err(e) => return self.fail(e, cx),
            },
            _ => return self.fail(say!("接続し直してください"), cx),
        };
        cx.notify();
    }

    fn approve(&mut self, cx: &mut Context<Self>) {
        if !self.db.read(cx).unlocked {
            return;
        }
        let Stage::Compare(pair, _) = std::mem::take(&mut self.stage) else {
            return;
        };
        let packet = self
            .db
            .update(cx, |db, _| db.store.peer_packet(pair.selection));
        let packet = match packet {
            Ok(packet) => packet,
            Err(e) => return self.fail(e, cx),
        };
        if let Err(e) = pair.approve(packet.clone()) {
            return self.fail(e, cx);
        }
        self.stage = Stage::Sending(pair, packet);
        self.message = say!("相手の承認を待っています").into();
        cx.notify();
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        if !self.db.read(cx).unlocked {
            return;
        }
        let Stage::Check(_, choices) = &self.stage else {
            return;
        };
        let Some(choices) = choices.iter().copied().collect::<Option<Vec<_>>>() else {
            return;
        };
        let Stage::Check(review, _) = std::mem::take(&mut self.stage) else {
            return;
        };
        let result = self.db.update(cx, |db, cx| {
            review.apply(&mut db.store, &choices)?;
            cx.notify();
            Ok::<_, malakt_core::Error>(())
        });
        match result {
            Ok(()) => self.finish(say!("同期しました").into(), cx),
            Err(e) => self.fail(e, cx),
        }
    }
}

impl Devices {
    fn scope_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let current = self.scope;
        let view = cx.entity().downgrade();
        button("peer-scope")
            .outline()
            .small()
            .max_w_full()
            .tooltip(say!("範囲"))
            .disabled(!matches!(self.stage, Stage::Idle))
            .child(
                row()
                    .min_w_0()
                    .gap_2()
                    .child(div().min_w_0().truncate().child(current.label()))
                    .child(
                        app_icon("chevron-down")
                            .small()
                            .flex_none()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .pop_menu_at(Anchor::TopRight, move |menu, _, _| {
                Selection::ALL.into_iter().fold(menu, |menu, scope| {
                    let view = view.clone();
                    menu.item(
                        PopupMenuItem::new(scope.label())
                            .checked(scope == current)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.scope = scope;
                                    cx.notify();
                                });
                            }),
                    )
                })
            })
    }

    fn listen_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ips = pair::addresses().ok()?;
        let listen = button("peer-listen")
            .label(say!("待機"; "listen"))
            .small()
            .outline();
        if let [ip] = ips.as_slice() {
            let ip = ip.to_string();
            return Some(
                feel::gloss(listen.on_click(
                    cx.listener(move |this, _, _, cx| this.start(Some(format!("{ip}:0")), cx)),
                ))
                .into_any_element(),
            );
        }
        let view = cx.entity().downgrade();
        (!ips.is_empty()).then(|| {
            listen.pop_menu_at(Anchor::TopRight, move |menu, _, _| {
                ips.iter().fold(menu, |menu, ip| {
                    let (view, ip) = (view.clone(), ip.to_string());
                    menu.item(PopupMenuItem::new(ip.clone()).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| this.start(Some(format!("{ip}:0")), cx));
                    }))
                })
            })
        })
    }

    fn stop_button(&self, cx: &mut Context<Self>) -> AnyElement {
        feel::gloss(
            button("peer-stop")
                .label(say!("中止"; "button"))
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.finish(String::new(), cx))),
        )
        .into_any_element()
    }

    fn change_row(
        &self,
        at: usize,
        change: &malakt_core::peer::Change,
        choice: Option<(usize, Option<bool>)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let shown = |value: &str| review_value(&change.field, value);
        let turned = format!("{} → {}", shown(&change.before), shown(&change.after));
        let mut line = row().flex_wrap().gap_x_2().gap_y_1().child(
            col()
                .flex_auto()
                .min_w_0()
                .child(div().text_sm().child(format!(
                    "{} · {}",
                    change.name,
                    field_label(&change.field)
                )))
                .child(
                    div()
                        .id(("peer-change", at))
                        .aria_label(turned.clone())
                        .text_xs()
                        .text_color(muted)
                        .child(turned)
                        .test_support(),
                ),
        );
        if let Some((index, picked)) = choice {
            line = line.child(
                row().gap_1().ml_auto().children(
                    [(false, say!("この PC")), (true, say!("相手"; "device"))]
                        .into_iter()
                        .enumerate()
                        .map(|(side, (remote, label))| {
                            chip(
                                ("peer-choice", index * 2 + side),
                                label,
                                picked == Some(remote),
                                cx,
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                if let Stage::Check(_, values) = &mut this.stage {
                                    values[index] = Some(remote);
                                    cx.notify();
                                }
                            }))
                            .test_support()
                        }),
                ),
            );
        }
        line.into_any_element()
    }
}

impl Render for Devices {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut panel = col().w_full().gap_2().pb_2().child(
            row()
                .flex_wrap()
                .gap_x_2()
                .gap_y_1()
                .child(div().flex_auto().text_sm().child(say!("端末間同期")))
                .child(
                    div()
                        .min_w_0()
                        .max_w_full()
                        .ml_auto()
                        .child(self.scope_menu(cx)),
                ),
        );
        if matches!(self.stage, Stage::Idle) {
            panel = panel.child(
                row()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.address)
                                .id("peer-address")
                                .aria_label(say!("アドレス"))
                                .small(),
                        ),
                    )
                    .child(feel::gloss(
                        button("peer-connect")
                            .label(say!("接続"))
                            .framed(cx)
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.start(None, cx))),
                    ))
                    .children(self.listen_button(cx)),
            );
        }
        if !self.message.is_empty() {
            let address = match &self.stage {
                Stage::Connecting(pair) => Some(pair.address.clone()),
                _ => None,
            };
            let waiting = !matches!(self.stage, Stage::Idle);
            panel = panel.child(
                row()
                    .flex_wrap()
                    .gap_x_2()
                    .gap_y_1()
                    .child(
                        div()
                            .id("peer-message")
                            .text_xs()
                            .text_color(if self.failed {
                                theme.danger
                            } else {
                                theme.muted_foreground
                            })
                            .child(self.message.clone())
                            .test_support(),
                    )
                    .children(address.map(|address| {
                        div()
                            .id("peer-listening")
                            .aria_label(address.clone())
                            .text_sm()
                            .mono_font(cx)
                            .child(address)
                            .test_support()
                    }))
                    .when(waiting, |d| {
                        d.child(div().ml_auto().child(self.stop_button(cx)))
                    }),
            );
        }
        match &self.stage {
            Stage::Compare(_, code) => {
                panel = panel.child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(say!("照合コード")),
                        )
                        .child(
                            div()
                                .id("peer-code")
                                .aria_label(code.clone())
                                .text_sm()
                                .mono_font(cx)
                                .child(code.clone())
                                .test_support(),
                        )
                        .child(
                            row()
                                .ml_auto()
                                .gap_1()
                                .child(self.stop_button(cx))
                                .child(feel::gloss(
                                    button("peer-approve")
                                        .label(say!("一致"))
                                        .primary()
                                        .small()
                                        .on_click(cx.listener(|this, _, _, cx| this.approve(cx))),
                                )),
                        ),
                );
            }
            Stage::Check(review, choices) => {
                let mut conflicts = 0;
                let mut list = col().gap_2();
                for (at, change) in review.changes().iter().enumerate() {
                    let choice = change.conflict.then(|| {
                        conflicts += 1;
                        (conflicts - 1, choices[conflicts - 1])
                    });
                    list = list.child(self.change_row(at, change, choice, cx));
                }
                panel = panel
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(say!("変更 {n} 件", n = review.changes().len())),
                    )
                    .child(list)
                    .child(
                        row()
                            .justify_end()
                            .gap_1()
                            .child(self.stop_button(cx))
                            .child(feel::gloss(
                                button("peer-apply")
                                    .label(say!("反映"))
                                    .primary()
                                    .small()
                                    .disabled(choices.contains(&None))
                                    .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                            )),
                    );
            }
            _ => {}
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_changed_status_is_shown_by_its_name() {
        assert_eq!(super::review_value("status", "needs_action"), "未着手");
    }
}
