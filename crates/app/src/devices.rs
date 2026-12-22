use crate::db::{self, Db};
use crate::feel;
use crate::press::button;
use crate::render::{col, row};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable, Selectable, Sizable};
use gpui_kit::*;
use malakt_core::peer::{Packet, Review, Selection};
use malakt_mobile::pair::{self, Event, Pair};
use std::time::Duration;

const SCOPES: [(Selection, &str); 5] = [
    (Selection::Tasks, "ワークスペースとタスク"),
    (Selection::Bots, "bot のみ"),
    (Selection::Profile, "両方（このプロファイル）"),
    (Selection::BotDetails, "bot・記憶・会話の装飾"),
    (Selection::Work, "仕事一式（添付を含む）"),
];

fn review_value(field: &str, value: &str) -> String {
    match (field, value) {
        (_, "") => "（なし）".into(),
        ("status", _) => malakt_core::Status::parse(value)
            .map_or(value, |s| s.label())
            .into(),
        _ => value.into(),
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
            address: cx
                .new(|cx| InputState::new(window, cx).placeholder("相手の IPv4 アドレスとポート")),
            scope: Selection::Tasks,
            stage: Stage::Idle,
            message: String::new(),
            generation: 0,
            _lock: lock,
        }
    }

    fn finish(&mut self, message: String, cx: &mut Context<Self>) {
        self.generation += 1;
        self.stage = Stage::Idle;
        self.message = message;
        cx.notify();
    }

    fn start(&mut self, listen: Option<String>, cx: &mut Context<Self>) {
        if !self.db.read(cx).unlocked || !matches!(self.stage, Stage::Idle) {
            return;
        }
        let local = listen.is_some();
        let address = listen.unwrap_or_else(|| self.address.read(cx).value().trim().to_string());
        let connection = match Pair::start(self.scope, &address, local) {
            Ok(pair) => pair,
            Err(e) => return self.finish(e.to_string(), cx),
        };
        self.message = if local {
            format!(
                "接続を待っています。相手の端末に {} を入力してください。",
                connection.address
            )
        } else {
            format!("{} に接続しています", connection.address)
        };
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
            Err(e) => return self.finish(e.to_string(), cx),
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
                Err(e) => return self.finish(e.to_string(), cx),
            },
            _ => return self.finish("接続し直してください".into(), cx),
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
            Err(e) => return self.finish(e.to_string(), cx),
        };
        if let Err(e) = pair.approve(packet.clone()) {
            return self.finish(e.to_string(), cx);
        }
        self.stage = Stage::Sending(pair, packet);
        self.message = "相手の承認とデータの受信を待っています".into();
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
        self.finish(
            match result {
                Ok(()) => "このプロファイルに反映しました。相手の端末でも反映してください。".into(),
                Err(e) => e.to_string(),
            },
            cx,
        );
    }
}

impl Render for Devices {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let idle = matches!(self.stage, Stage::Idle);
        let mut panel = col().w_full().gap_2().py_2().child("端末間同期");
        if idle {
            panel = panel.child(div().text_xs().child("同じ LAN でスマホの「同期」を開き、両方で同じ範囲を選びます。スマホで「接続を待つ」を押し、表示されたアドレスを入力してください。"));
        }
        if self.scope == Selection::BotDetails {
            panel=panel.child(div().text_xs().child("全 bot の名前・指示に加え、記憶、アイコン、吹き出し、背景と使用画像を送ります。記憶に秘密情報がないか確認してください。会話履歴・自動実行・キーは含みません。"));
        }
        if self.scope == Selection::Work {
            panel=panel.child(div().text_xs().child("「仕事一式」はワークスペース、タスクの詳細と親子・副所属、繰り返し条件、コメント、添付、アーティファクトと素材を送ります。ファイルの内容も共有されます。bot・キー・削除は対象外です。"));
        }
        panel = panel.child(row().flex_wrap().gap_1().children(
            SCOPES.into_iter().enumerate().map(|(i, (scope, label))| {
                feel::gloss(
                    button(("peer-scope", i))
                        .label(label)
                        .small()
                        .outline()
                        .selected(self.scope == scope)
                        .map_button(|b| b.toggled(self.scope == scope))
                        .disabled(!idle)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.scope = scope;
                            cx.notify();
                        })),
                )
            }),
        ));
        if idle {
            panel = panel.child(
                row()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.address)
                                .id("peer-address")
                                .aria_label("相手の IPv4 アドレスとポート"),
                        ),
                    )
                    .child(feel::gloss(
                        button("peer-connect")
                            .label("接続する")
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.start(None, cx))),
                    )),
            );
            if let Ok(ips) = pair::addresses() {
                for (i, ip) in ips.into_iter().enumerate() {
                    panel = panel.child(
                        row().child(feel::gloss(
                            button(("peer-listen", i))
                                .small()
                                .outline()
                                .label(format!("この PC で接続を待つ（{ip}）"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.start(Some(format!("{ip}:0")), cx)
                                })),
                        )),
                    );
                }
            }
        } else {
            panel = panel.child(
                row().child(feel::gloss(
                    button("peer-stop")
                        .label("中止")
                        .small()
                        .outline()
                        .on_click(cx.listener(|this, _, _, cx| this.finish(String::new(), cx))),
                )),
            );
        }
        if !self.message.is_empty() {
            panel = panel.child(self.message.clone());
        }
        match &self.stage {
            Stage::Compare(_, code) => {
                panel = panel.child(format!("照合コード　{code}"))
                    .child(div().text_xs().child("自分の端末同士で、範囲とコード全 6 組を照合してください。タスクの説明や bot の指示に含まれる秘密情報も送られます。"))
                    .child(row().child(feel::gloss(button("peer-approve").label("一致したので送信を承認").small()
                        .on_click(cx.listener(|this,_,_,cx|this.approve(cx))))));
            }
            Stage::Check(review, choices) => {
                panel = panel.child(format!("受信した変更 {} 件", review.changes().len()));
                let mut i = 0;
                for change in review.changes() {
                    let field = match change.field.as_str() {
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
                        "categories" => "カテゴリ",
                        "urls" => "リンク",
                        "estimate" => "見積もり",
                        "time_basis" => "時間の基準",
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
                    };
                    panel = panel.child(
                        col()
                            .text_sm()
                            .child(format!("{} · {field}", change.name))
                            .child(format!(
                                "手元　{}",
                                review_value(&change.field, &change.before)
                            ))
                            .child(format!(
                                "相手　{}",
                                review_value(&change.field, &change.after)
                            )),
                    );
                    if change.conflict {
                        let index = i;
                        let mut options = row().gap_1();
                        for (remote, label) in [(false, "手元を残す"), (true, "相手を採用")]
                        {
                            options = options.child(feel::gloss(
                                button(("peer-choice", index * 2 + usize::from(remote)))
                                    .label(label)
                                    .small()
                                    .outline()
                                    .selected(choices[index] == Some(remote))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Stage::Check(_, values) = &mut this.stage {
                                            values[index] = Some(remote);
                                            cx.notify();
                                        }
                                    })),
                            ));
                        }
                        panel = panel.child(options);
                        i += 1;
                    }
                }
                panel = panel.child(
                    row().child(feel::gloss(
                        button("peer-apply")
                            .label("この PC に反映")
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
    use gpui_kit::test::TestWindowExt;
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
        let (window, _screen) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| Devices::new(window, cx))
            })
            .unwrap()
        });
        let checked = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.click(("peer-scope", 1usize), cx);
                window.render_frame(cx);
                (0..super::SCOPES.len())
                    .map(|i| window.find(("peer-scope", i)).checked())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(
            checked,
            [false, true, false, false, false].map(Some).to_vec()
        );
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
