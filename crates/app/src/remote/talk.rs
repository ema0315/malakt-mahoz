use std::time::Duration;

use gpui_kit::*;
use malakt_mobile::link::host::Line;
use serde_json::{json, Value};

use super::Remote;
use crate::ai::{self, Decision, Item, Session, TextChanged, ToolState};

const EVERY: Duration = Duration::from_millis(120);
const HEARD: Duration = Duration::from_millis(200);
const PHONE: &str = "スマホ";
const TERMINAL: &str = "ターミナル";
const GONE: &str = "確認は終わっています";
const CHANGED: &str = "会話が変更されました。履歴を開き直してください";

pub(super) struct Talking {
    line: Line,
    chat: String,
    session: Entity<Session>,
    guest: bool,
    from: usize,
    asked: Option<String>,
    asks: u64,
    told: Value,
    telling: bool,
    _watch: [Subscription; 2],
}

pub(super) fn takes(what: &str) -> bool {
    matches!(what, "say" | "stop_chat" | "decide")
}

fn step(item: &Item) -> Option<Value> {
    match item {
        Item::Tool {
            summary,
            state: ToolState::Running,
        } => Some(json!({"k": "tool", "t": summary, "s": "running", "d": null})),
        Item::Tool { .. } => Some(ai::item_json(item)),
        _ => None,
    }
}

impl Talking {
    pub(super) fn at(&self, chat: &str) -> bool {
        self.chat == chat
    }

    pub(super) fn session(&self) -> Entity<Session> {
        self.session.clone()
    }

    fn shown(&mut self, cx: &App) -> Value {
        let session = self.session.read(cx);
        let asked = session.pending.as_ref().map(|p| p.text.to_string());
        if asked.is_some() && asked != self.asked {
            self.asks += 1;
        }
        let asks = session.pending.as_ref().map(
            |p| json!({"id": self.asks, "tool": p.tool, "text": p.text, "pc": super::pc_name()}),
        );
        self.asked = asked;
        let items = session.items.get(self.from..).unwrap_or_default();
        let spoken = items.iter().rev().find_map(|item| match item {
            Item::Assistant(text) => Some(text.to_string()),
            _ => None,
        });
        json!({
            "event": "chat", "chat": self.chat, "running": session.busy,
            "steps": items.iter().filter_map(step).collect::<Vec<_>>(),
            "reacted": self.from.checked_sub(1).map(|at| session.bot_reactions(at)),
            "asks": asks, "text": session.streaming.clone().or(spoken).unwrap_or_default(),
        })
    }
}

impl Remote {
    pub(super) fn talk(
        &mut self,
        line: &Line,
        what: &str,
        ask: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let chat = ask["chat"].as_str().unwrap_or_default();
        if what == "say" {
            return self.say(line, chat, ask, cx);
        }
        let talking = self
            .talks
            .iter()
            .find(|talk| talk.chat == chat)
            .ok_or(GONE)?;
        let session = talking.session.clone();
        if what == "stop_chat" {
            session.update(cx, |session, cx| session.stop(cx));
            return Ok(Value::Null);
        }
        let same = talking.asked.is_some() && ask["ask"] == talking.asks;
        same.then_some(()).ok_or(GONE)?;
        let decision = match ask["answer"].as_str() {
            Some("allow") => Decision::Allow,
            Some("always") => Decision::AllowAlways,
            _ => Decision::Deny,
        };
        session.update(cx, |session, cx| session.answer(decision, cx));
        Ok(Value::Null)
    }

    fn say(
        &mut self,
        line: &Line,
        chat: &str,
        ask: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        if let Some(routine) = ask["routine"].as_str().filter(|id| !id.is_empty()) {
            let ran = self.db.update(cx, |db, cx| {
                cx.notify();
                db.store.run_routine_now(routine)
            });
            ran.map_err(|e| e.to_string())?;
            line.say(&json!({"event": "chat", "chat": chat, "running": false}));
            return Ok(Value::Null);
        }
        let text = ask["text"].as_str().unwrap_or_default();
        let bot = ask["bot"].as_str().unwrap_or_default();
        if self.talks.iter().any(|talk| talk.chat == chat) {
            return Err("bot が返答しています".into());
        }
        let shared = ai::shared(cx);
        let front = shared.read(cx).chat_id() == chat;
        let session = match front {
            true => shared.clone(),
            false => shared.update(cx, |shared, cx| match shared.chat_known(chat, cx) {
                true => shared.guest_chat(chat, cx),
                false => {
                    let guest = shared.new_guest(bot, cx);
                    guest.update(cx, |guest, _| guest.name_chat(chat));
                    Ok(guest)
                }
            })?,
        };
        let workspace = ask["workspace"]
            .as_str()
            .filter(|id| !id.is_empty() && *id != "unfiled")
            .map(str::to_owned);
        let place = if line.from.is_some() { PHONE } else { TERMINAL };
        let sent = session.update(cx, |session, cx| {
            session.send_from_phone(text, place.into(), workspace, cx)
        });
        if let Err(why) = sent {
            if !front {
                shared.update(cx, |shared, cx| shared.release_guest(&session, cx));
            }
            return Err(why);
        }
        let items = &session.read(cx).items;
        let from = items
            .iter()
            .rposition(|item| matches!(item, Item::User { .. }))
            .map_or(items.len(), |at| at + 1);
        let at = chat.to_owned();
        let watch = [
            cx.observe(&session, {
                let at = at.clone();
                move |this, _, cx| this.tell_chat_later(&at, cx)
            }),
            cx.subscribe(&session, move |this, _, _: &TextChanged, cx| {
                this.tell_chat_later(&at, cx)
            }),
        ];
        self.talks.push(Talking {
            line: line.clone(),
            chat: chat.to_owned(),
            session,
            guest: !front,
            from,
            asked: None,
            asks: 0,
            told: Value::Null,
            telling: false,
            _watch: watch,
        });
        self.tell_chat_later(chat, cx);
        Ok(Value::Null)
    }

    pub(super) fn react(&mut self, ask: &Value, cx: &mut Context<Self>) -> Result<Value, String> {
        let chat = ask["id"].as_str().unwrap_or_default();
        let at = ask["at"].as_u64().ok_or(CHANGED)? as usize;
        let emoji = ask["emoji"].as_str().unwrap_or_default();
        let seat = self.seat(&json!({"chat": chat, "bot": ask["bot"]}), cx)?;
        let session = seat.session.clone();
        if let Err(why) = session.update(cx, |s, cx| s.react_from_phone(at, emoji, cx)) {
            seat.leave(cx);
            return Err(why);
        }
        cx.spawn(async move |_, cx| {
            while cx.update(|cx| session.read(cx).hears_reactions()) {
                cx.background_executor().timer(HEARD).await;
            }
            cx.update(|cx| {
                seat.leave(cx);
                if crate::db::locked(cx) {
                    ai::follow_lock(false, cx);
                }
            });
        })
        .detach();
        Ok(json!({}))
    }

    pub(super) fn delete_chat(
        &mut self,
        ask: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let id = ask["id"].as_str().unwrap_or_default();
        self.db.update(cx, |_, cx| cx.notify());
        ai::shared(cx).update(cx, |shared, cx| {
            let same = shared
                .chats
                .iter()
                .any(|chat| chat.id == id && ask["updated"] == chat.updated);
            same.then_some(()).ok_or(CHANGED)?;
            shared.delete_chat(id, cx);
            match shared.chats.iter().any(|chat| chat.id == id) {
                true => Err("会話を削除できませんでした".into()),
                false => Ok(json!({})),
            }
        })
    }

    pub(super) fn leave_talks(&mut self, line: u64, cx: &mut Context<Self>) {
        let (gone, kept) = std::mem::take(&mut self.talks)
            .into_iter()
            .partition(|talk| talk.line.id == line);
        self.talks = kept;
        for talk in gone {
            if talk.guest {
                ai::shared(cx).update(cx, |shared, cx| shared.release_guest(&talk.session, cx));
            }
        }
    }

    fn tell_chat_later(&mut self, chat: &str, cx: &mut Context<Self>) {
        let Some(talk) = self.talks.iter_mut().find(|talk| talk.chat == chat) else {
            return;
        };
        if std::mem::replace(&mut talk.telling, true) {
            return;
        }
        let chat = chat.to_owned();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(EVERY).await;
            let _ = this.update(cx, |this, cx| this.tell_chat(&chat, cx));
        })
        .detach();
    }

    fn tell_chat(&mut self, chat: &str, cx: &mut Context<Self>) {
        let Some(at) = self.talks.iter().position(|talk| talk.chat == chat) else {
            return;
        };
        let talk = &mut self.talks[at];
        talk.telling = false;
        let shown = talk.shown(cx);
        if shown != talk.told {
            talk.line.say(&shown);
        }
        let done = shown["running"] == false;
        talk.told = shown;
        if done {
            let talk = self.talks.remove(at);
            talk.session.update(cx, |session, _| session.leave_phone());
            if talk.guest {
                ai::shared(cx).update(cx, |shared, cx| shared.release_guest(&talk.session, cx));
            }
            if crate::db::locked(cx) {
                ai::follow_lock(false, cx);
            }
        }
    }
}
