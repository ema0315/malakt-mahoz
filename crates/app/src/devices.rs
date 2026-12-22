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
use malakt_mobile::pair::{self, Event, Pair};
use std::time::Duration;

fn review_value(field: &str, value: &str) -> String {
    match (field, value) {
        (_, "") => "（なし）".into(),
        ("status", _) => malakt_core::Status::parse(value)
            .map_or(value, |s| s.label())
            .into(),
        _ => value.into(),
    }
}

fn field_label(field: &str) -> &str {
    match field {
        "title" => "タイトル",
        "name" => "名前",
        "description" => "説明",
        "instructions" => "指示",
        "memory" => "記憶",
        "design" => "会話の装飾",
        "due" => "期限",
        "workspace" => "ワークスペース",
        "parent" => "親",
        "status" => "状態",
        "start" => "開始日",
        "priority" => "優先度",
        "percent" => "進捗",
        "parent_task" => "親タスク",
        "links" => "副所属",
        "categories" => "ラベル",
        "urls" => "リンク",
        "estimate" => "予想工数",
        "time_basis" => "所要時間の基準",
        "repeat" => "繰り返し",
        "comment" => "コメント",
        "task_ref" => "関連タスク",
        "posted" => "作成時刻",
        "comment_type" => "種類・返信先",
        "pinned" => "ピン留め",
        "resolved" => "解決済み",
        "filename" => "添付名",
        "bytes" => "添付内容",
        "format" => "形式",
        "body" => "本文",
        "assets" => "素材",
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
            address: cx.new(|cx| InputState::new(window, cx).placeholder("アドレス")),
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

    fn start(&mut self, listen: Option<String>, cx: &mut Context<Self>) {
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
            "接続を待っています"
        } else {
            "接続しています"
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
            _ => return self.fail("接続し直してください", cx),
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
        self.message = "相手の承認を待っています".into();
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
            Ok(()) => self.finish("同期しました".into(), cx),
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
            .tooltip("範囲")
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
        let listen = button("peer-listen").label("待機").small().outline();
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
                .label("中止")
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.finish(String::new(), cx))),
        )
        .into_any_element()
    }

    fn change_row(
        &self,
        change: &malakt_core::peer::Change,
        choice: Option<(usize, Option<bool>)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let shown = |value: &str| review_value(&change.field, value);
        let mut line = row().flex_wrap().gap_x_2().gap_y_1().child(
            col()
                .flex_auto()
                .min_w_0()
                .child(div().text_sm().child(format!(
                    "{} · {}",
                    change.name,
                    field_label(&change.field)
                )))
                .child(div().text_xs().text_color(muted).child(format!(
                    "{} → {}",
                    shown(&change.before),
                    shown(&change.after)
                ))),
        );
        if let Some((index, picked)) = choice {
            line = line.child(
                row().gap_1().ml_auto().children(
                    [(false, "この PC"), (true, "相手")]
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
                .child(div().flex_auto().text_sm().child("端末間同期"))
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
                                .aria_label("アドレス")
                                .small(),
                        ),
                    )
                    .child(feel::gloss(
                        button("peer-connect")
                            .label("接続")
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
                                .child("照合コード"),
                        )
                        .child(div().text_sm().mono_font(cx).child(code.clone()))
                        .child(
                            row()
                                .ml_auto()
                                .gap_1()
                                .child(self.stop_button(cx))
                                .child(feel::gloss(
                                    button("peer-approve")
                                        .label("一致")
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
                for change in review.changes() {
                    let choice = change.conflict.then(|| {
                        conflicts += 1;
                        (conflicts - 1, choices[conflicts - 1])
                    });
                    list = list.child(self.change_row(change, choice, cx));
                }
                panel = panel
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("変更 {} 件", review.changes().len())),
                    )
                    .child(list)
                    .child(
                        row()
                            .justify_end()
                            .gap_1()
                            .child(self.stop_button(cx))
                            .child(feel::gloss(
                                button("peer-apply")
                                    .label("反映")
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
    use super::{
        AppContext, Devices, Duration, Event, Pair, Selection, Stage, TestAppContext, WindowOptions,
    };
    use gpui_kit::{
        test::{TestEventExt, TestQueryExt, TestWindowExt},
        MouseButton,
    };
    use malakt_core::Store;

    #[gpui_kit::test]
    fn desktop_compares_codes_and_reviews_before_applying(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(Store::open_in_memory().unwrap(), cx));
        let (_, screen) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Devices::new(window, cx))
            })
            .unwrap()
        });
        assert_eq!(super::review_value("status", "needs_action"), "未着手");
        let mut phone = Store::open_in_memory().unwrap();
        let ws = phone.create_workspace(None, "h5cnp6").unwrap();
        screen.update(cx, |screen, cx| {
            screen.start(Some("127.0.0.1:0".into()), cx)
        });
        let endpoint = cx.update(|cx| match &screen.read(cx).stage {
            Stage::Connecting(p) => p.address.clone(),
            _ => panic!(),
        });
        let other = Pair::start(Selection::Tasks, &endpoint, false).unwrap();
        let mut compared = false;
        for _ in 0..800 {
            std::thread::sleep(Duration::from_millis(10));
            let ready = screen.update(cx, |screen, cx| {
                screen.poll(cx);
                match &screen.stage {
                    Stage::Compare(_, code) if !compared => {
                        if let Some(Event::Code(on_phone)) = other.poll().unwrap() {
                            assert_eq!(code, &on_phone);
                            assert_eq!(code.split_whitespace().count(), 6);
                            compared = true;
                            screen.approve(cx);
                            other
                                .approve(phone.peer_packet(Selection::Tasks).unwrap())
                                .unwrap();
                        }
                        false
                    }
                    Stage::Check(review, _) => {
                        assert!(review.changes().iter().any(|c| c.after == ws.name));
                        assert!(screen.db.read(cx).store.workspace(&ws.id).is_err());
                        screen.apply(cx);
                        assert_eq!(
                            screen.db.read(cx).store.workspace(&ws.id).unwrap().name,
                            ws.name
                        );
                        true
                    }
                    Stage::Idle => panic!("{}", screen.message),
                    _ => false,
                }
            });
            if ready {
                return;
            }
        }
        panic!()
    }

    #[gpui_kit::test]
    fn only_the_chosen_scope_is_marked_to_sync(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(Store::open_in_memory().unwrap(), cx));
        let (window, screen) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Devices::new(window, cx))
            })
            .unwrap()
        });
        let mut marked = |choose: Option<Selection>| {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.click("peer-scope", cx);
            })
            .unwrap();
            cx.run_until_parked();
            let checked = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    let checked = Selection::ALL
                        .map(|scope| window.find_by_label(scope.label()).checked() == Some(true));
                    if let Some(scope) = choose {
                        let center = window.find_by_label(scope.label()).bounds().center();
                        window.pointer_move(center, None, cx);
                        window.pointer_down(center, MouseButton::Left, cx);
                        window.pointer_up(center, MouseButton::Left, cx);
                    }
                    checked
                })
                .unwrap();
            cx.run_until_parked();
            checked
        };
        assert_eq!(
            marked(Some(Selection::Bots)),
            [true, false, false, false, false]
        );
        assert_eq!(marked(None), [false, true, false, false, false]);
        cx.update(|cx| assert!(screen.read(cx).scope == Selection::Bots));
    }

    #[gpui_kit::test]
    fn names_changed_on_both_devices_are_chosen_on_screen_before_applying(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(Store::open_in_memory().unwrap(), cx));
        let (window, screen) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Devices::new(window, cx))
            })
            .unwrap()
        });
        let mut phone = Store::open_in_memory().unwrap();
        let first = phone.create_workspace(None, "h5cnp6").unwrap().id;
        let second = phone.create_workspace(None, "w2rk9d").unwrap().id;
        let db = cx.update(|cx| crate::db::shared(cx));
        db.update(cx, |db, _| {
            let shared = db.store.peer_packet(Selection::Tasks).unwrap();
            shared
                .review(phone.peer_packet(Selection::Tasks).unwrap())
                .unwrap()
                .apply(&mut db.store, &[])
                .unwrap();
            db.store.rename_workspace(&first, "j4tq8m").unwrap();
            db.store.rename_workspace(&second, "n6vb3x").unwrap();
        });
        phone.rename_workspace(&first, "z8fd5s").unwrap();
        phone.rename_workspace(&second, "c3ym7g").unwrap();
        let mine = db.update(cx, |db, _| db.store.peer_packet(Selection::Tasks).unwrap());
        let review = mine
            .review(phone.peer_packet(Selection::Tasks).unwrap())
            .unwrap();
        let changed: Vec<String> = review.changes().iter().map(|c| c.after.clone()).collect();
        screen.update(cx, |screen, cx| {
            screen.stage = Stage::Check(review, vec![None; 2]);
            cx.notify();
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(("peer-choice", 1usize), cx);
            window.render_frame(cx);
            window.click(("peer-choice", 2usize), cx);
            window.render_frame(cx);
            window.click("peer-apply", cx);
        })
        .unwrap();
        let name = |cx: &mut TestAppContext, id: &str| {
            db.update(cx, |db, _| db.store.workspace(id).unwrap().name)
        };
        let (taken, kept) = if changed[0] == "z8fd5s" {
            ((&first, "z8fd5s"), (&second, "n6vb3x"))
        } else {
            ((&second, "c3ym7g"), (&first, "j4tq8m"))
        };
        assert_eq!(name(cx, taken.0), taken.1);
        assert_eq!(name(cx, kept.0), kept.1);
    }
}
