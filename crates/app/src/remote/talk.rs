use malakt_core::{chats, roots};
use malakt_words::{mark, say, tell};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use gpui_kit::*;
use malakt_link::host::Line;
use serde_json::{json, Value};

use super::Remote;
use crate::ai::{self, Decision, Glance, Item, Session, TextChanged, ToolState, Waiting};

const EVERY: Duration = Duration::from_millis(120);
const HEARD: Duration = Duration::from_millis(200);
const PHONE: &str = mark!("スマホ");
const TERMINAL: &str = mark!("ターミナル");
const GONE: &str = mark!("確認は終わっています");
const MOVED: &str = mark!("この発言は送信済みです");
const CHANGED: &str = mark!("会話が変更されました。履歴を開き直してください");

pub(super) struct Talking {
    line: Line,
    chat: String,
    session: Entity<Session>,
    guest: bool,
    from: usize,
    opened: bool,
    marks: BTreeMap<usize, String>,
    waits: RefCell<HashMap<usize, u64>>,
    asked: Option<String>,
    asks: u64,
    told: Value,
    telling: bool,
    _watch: [Subscription; 2],
}

pub(super) fn takes(what: &str) -> bool {
    matches!(what, "say" | "follow" | "stop_chat" | "decide" | "waiting")
}

fn step(item: &Item) -> Option<Value> {
    match item {
        Item::Tool {
            summary,
            state: ToolState::Running,
            ..
        } => Some(json!({"k": "tool", "t": summary, "s": "running", "d": null})),
        Item::Tool { .. } => Some(ai::item_json(item)),
        _ => None,
    }
}

fn act(id: &str, icon: &str, name: &str) -> Value {
    json!({"id": id, "icon": icon, "name": name})
}

fn waits(waiting: &Waiting, session: &Session) -> Value {
    let parallel = session.can_parallel();
    let (icon, text, acts) = match waiting {
        Waiting::Routing => ("", say!("振り分け中").to_owned(), vec![]),
        Waiting::Unread => ("circle-alert", say!("未送信").to_owned(), vec![]),
        Waiting::Queued(_) => {
            let mut acts = vec![act("now", "zap", say!("止めて送信"))];
            if parallel {
                acts.push(act("parallel", "split", say!("並列にする")));
            }
            acts.push(act("cancel", "x", say!("キャンセル"; "queue")));
            ("clock", say!("送信待ち").to_owned(), acts)
        }
        Waiting::Parallel { title, movable, .. } => {
            let back = (*movable && parallel).then(|| act("back", "merge", say!("続きにする")));
            let acts = back.into_iter().collect();
            ("messages-square", say!("並列: {title}", title), acts)
        }
    };
    json!({"icon": icon, "text": text, "acts": acts})
}

impl Talking {
    pub(super) fn at(&self, chat: &str) -> bool {
        self.chat == chat
    }

    fn mine(&self, seen: &Glance<'_>, at: usize, text: &str, files: Value, cx: &App) -> Value {
        let shared = ai::shared(cx);
        let parallel = &shared.read(cx).parallel;
        let id = seen.waiting_id(at, parallel, cx);
        if let Some(id) = id {
            self.waits.borrow_mut().insert(at, id);
        }
        let wait = seen.waiting_at(at, parallel, cx).map(|waiting| {
            let mut wait = waits(&waiting, self.session.read(cx));
            wait["said"] = json!(id);
            if let Waiting::Parallel { at: own, .. } = waiting {
                if parallel[own].session.read(cx).thread.is_some() {
                    wait["thread"] = json!(at);
                }
            }
            wait
        });
        json!({
            "kind": "me", "at": at, "text": text, "mark": self.marks.get(&at),
            "files": files, "wait": wait,
        })
    }

    fn rows(&self, cx: &App) -> Vec<Value> {
        self.waits.borrow_mut().clear();
        let session = self.session.read(cx);
        let Some(seen) = session.glance(&self.chat) else {
            return Vec::new();
        };
        let mut opened = self.opened;
        let mut followed = false;
        let mut files = Value::Null;
        let mut rows: Vec<Value> = Vec::new();
        for (at, item) in seen.items.iter().enumerate().skip(self.from) {
            match item {
                Item::Files(_) => {
                    let shown = json!(malakt_core::chats::files_shown(
                        ai::item_json(item)["f"]
                            .as_array()
                            .map_or(&[], Vec::as_slice)
                    ));
                    if !seen.files_alone(at) {
                        files = shown;
                    } else if !opened {
                        opened = true;
                    } else {
                        followed = true;
                        rows.push(self.mine(&seen, at, "", shown, cx));
                    }
                }
                Item::User(_) if !opened => {
                    opened = true;
                    files.take();
                }
                Item::User(text) => {
                    followed = true;
                    rows.push(self.mine(&seen, at, text, files.take(), cx));
                }
                Item::Assistant(text) if !text.trim().is_empty() => {
                    rows.push(json!({"kind": "bot", "text": text}));
                }
                Item::Notice(text) | Item::Error(text) => {
                    rows.push(json!({"kind": "note", "text": text}));
                }
                item => {
                    let Some(step) = step(item) else {
                        continue;
                    };
                    match rows.last_mut().filter(|row| row["kind"] == "steps") {
                        Some(row) => {
                            if let Some(steps) = row["steps"].as_array_mut() {
                                steps.push(step);
                            }
                        }
                        None => rows.push(json!({"kind": "steps", "steps": [step]})),
                    }
                }
            }
        }
        if !followed {
            return Vec::new();
        }
        if let Some(text) = seen.streaming.filter(|text| !text.trim().is_empty()) {
            let waiting = |row: &Value| row["wait"]["acts"].is_array();
            let at = rows.iter().rposition(|row| !waiting(row));
            rows.insert(
                at.map_or(0, |at| at + 1),
                json!({"kind": "bot", "text": text, "writing": true}),
            );
        }
        rows
    }

    pub(super) fn session(&self) -> Entity<Session> {
        self.session.clone()
    }

    fn shown(&mut self, cx: &App) -> Value {
        let rows = self.rows(cx);
        let session = self.session.read(cx);
        let Some(seen) = session.glance(&self.chat) else {
            let mut last = self.told.clone();
            if !last.is_object() {
                last = json!({"event": "chat", "chat": self.chat, "steps": [], "text": ""});
            }
            last["running"] = json!(false);
            last["asks"] = Value::Null;
            return last;
        };
        let asked = seen.pending.map(|p| p.text.to_string());
        if asked.is_some() && asked != self.asked {
            self.asks += 1;
        }
        let asks = seen.pending.map(
            |p| json!({"id": self.asks, "tool": p.tool, "text": p.text, "pc": super::pc_name()}),
        );
        self.asked = asked;
        let items = seen.items.get(self.from..).unwrap_or_default();
        let spoken = items.iter().rev().find_map(|item| match item {
            Item::Assistant(text) => Some(text.to_string()),
            _ => None,
        });
        let ended = items
            .iter()
            .rev()
            .find(|item| matches!(item, Item::Error(_) | Item::Assistant(_)));
        let failed = match ended {
            Some(Item::Error(why)) => Some(why.to_string()),
            _ => None,
        };
        json!({
            "event": "chat", "chat": self.chat, "running": seen.running(), "since": seen.since,
            "steps": items.iter().filter_map(step).collect::<Vec<_>>(),
            "asks": asks, "text": seen.streaming.cloned().or(spoken).unwrap_or_default(),
            "doing": seen.doing(),
            "rows": rows,
            "failed": failed,
            "reacted": self.from.checked_sub(1).map(|at| seen.bot_reactions(at)),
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
        if what == "follow" {
            return Ok(self.follow(line, chat, ask["peek"] == true, cx));
        }
        let mut talks = self.talks.iter().filter(|talk| talk.chat == chat);
        let first = talks.clone().next();
        let own = talks.find(|talk| talk.line.id == line.id);
        let talking = own.or(first).ok_or(tell(GONE))?;
        let session = talking.session.clone();
        if what == "stop_chat" {
            session.update(cx, |session, cx| {
                session.reached_afar(chat, cx, |session, cx| session.stop(cx))
            });
            return Ok(Value::Null);
        }
        if what == "waiting" {
            let at = ask["at"].as_u64().unwrap_or(u64::MAX) as usize;
            let said = ask["said"]
                .as_u64()
                .or_else(|| talking.waits.borrow().get(&at).copied());
            let parallel = &ai::shared(cx).read(cx).parallel;
            let glance = session.read(cx).glance(chat);
            let at = said
                .zip(glance.as_ref())
                .and_then(|(id, seen)| seen.waiting_row(id, parallel, cx))
                .unwrap_or(at);
            let id = said.or_else(|| glance.as_ref()?.waiting_id(at, parallel, cx));
            let seen = glance.map(|seen| match seen.items.get(at) {
                Some(Item::User(text)) => ask["text"] == text.as_ref(),
                Some(Item::Files(_)) => ask["text"] == "" && seen.files_alone(at),
                _ => false,
            });
            (seen == Some(true)).then_some(()).ok_or(tell(MOVED))?;
            let id = id.ok_or(tell(MOVED))?;
            let act = ask["act"].as_str().unwrap_or_default();
            session.update(cx, |session, cx| {
                session.reached_afar(chat, cx, |session, cx| match act {
                    "now" => session.waiting_now(id, cx),
                    "parallel" => session.waiting_to_parallel(id, cx),
                    "back" => session.waiting_back(id, cx),
                    _ => session.unqueue(id, cx),
                })
            });
            return Ok(Value::Null);
        }
        let same = talking.asked.is_some() && ask["ask"] == talking.asks;
        same.then_some(()).ok_or(tell(GONE))?;
        let decision = match ask["answer"].as_str() {
            Some("allow") => Decision::Allow,
            Some("always") => Decision::AllowAlways,
            _ => Decision::Deny,
        };
        session.update(cx, |session, cx| {
            session.reached_afar(chat, cx, |session, cx| session.answer(decision, cx))
        });
        Ok(Value::Null)
    }

    fn follow(&mut self, line: &Line, chat: &str, peek: bool, cx: &mut Context<Self>) -> Value {
        let idle = json!({"running": false});
        let shared = ai::shared(cx);
        let held = self.talks.iter().find(|talk| talk.chat == chat);
        let held = held.map(|talk| talk.session.clone());
        let session = held.or_else(|| {
            let shared = shared.read(cx);
            match shared.chat_id() == chat || shared.chat_running(chat) {
                true => Some(ai::shared(cx)),
                false => shared.holding(chat, cx),
            }
        });
        let shared = ai::shared(cx);
        let Some(session) = session else {
            return idle;
        };
        let parallel = &shared.read(cx).parallel;
        let Some(seen) = session.read(cx).glance(chat).filter(Glance::running) else {
            return idle;
        };
        let asked = seen.items.iter().enumerate().rev().find(|(at, item)| {
            let sent = match item {
                Item::User(_) => true,
                Item::Files(_) => seen.files_alone(*at),
                _ => false,
            };
            sent && seen.waiting_at(*at, parallel, cx).is_none()
        });
        let Some((at, _)) = asked else {
            return idle;
        };
        let from = at + 1;
        let own = |talk: &Talking| talk.chat == chat && talk.line.id == line.id;
        if !peek && !self.talks.iter().any(own) {
            self.attach(line, chat, session, false, from, true, cx);
        }
        json!({"running": true, "until": from})
    }

    #[allow(clippy::too_many_arguments)]
    fn attach(
        &mut self,
        line: &Line,
        chat: &str,
        session: Entity<Session>,
        guest: bool,
        from: usize,
        opened: bool,
        cx: &mut Context<Self>,
    ) {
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
            guest,
            from,
            opened,
            marks: BTreeMap::new(),
            waits: RefCell::default(),
            asked: None,
            asks: 0,
            told: Value::Null,
            telling: false,
            _watch: watch,
        });
        self.tell_chat_later(chat, cx);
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
        let rewrites = ask["edit"].as_u64().map(|at| at as usize);
        let said = ask["said"].as_u64();
        let bot = ask["bot"].as_str().unwrap_or_default();
        let own = |talk: &Talking| talk.chat == chat && talk.line.id == line.id;
        let known = self.talks.iter().position(own);
        if ask["steer"] == true && known.is_none() {
            return Ok(json!({"taken": false}));
        }
        let seat = ask["seat"].as_str().filter(|seat| !seat.is_empty());
        let rewrites = match rewrites.zip(seat) {
            Some((at, seat)) => {
                let saved =
                    chats::load(&self.db.read(cx).store, chat).map_err(|e| e.to_string())?;
                match saved.as_ref().and_then(|saved| saved["items"].as_array()) {
                    Some(items) => Some(roots::seat_now(items, at, seat).ok_or(tell(MOVED))?),
                    None => Some(at),
                }
            }
            None => rewrites,
        };
        let shared = ai::shared(cx);
        let running = self
            .talks
            .iter()
            .find(|talk| talk.chat == chat)
            .map(|talk| talk.session.clone())
            .or_else(|| {
                let shared = shared.read(cx);
                let here = shared.chat_id() == chat || shared.chat_running(chat);
                (!here).then(|| shared.running_session(chat, cx)).flatten()
            });
        let (session, guest) = match running {
            Some(session) => (session, false),
            None if shared.read(cx).chat_id() == chat || shared.read(cx).chat_running(chat) => {
                (shared.clone(), false)
            }
            None => {
                let of = serde_json::from_value::<ai::ThreadOf>(ask["thread"].clone()).ok();
                let guest = shared.update(cx, |shared, cx| match of {
                    Some(of) => shared.thread_from_phone(of, bot, chat, cx),
                    None if shared.chat_known(chat, cx) => shared.guest_chat(chat, cx),
                    None => {
                        let guest = shared.new_guest(bot, cx);
                        guest.update(cx, |guest, _| guest.name_chat(chat));
                        Ok(guest)
                    }
                })?;
                (guest, true)
            }
        };
        let workspace = ask["workspace"]
            .as_str()
            .filter(|id| !id.is_empty() && *id != "unfiled")
            .map(str::to_owned);
        let place = if line.from.is_some() {
            tell(PHONE)
        } else {
            tell(TERMINAL)
        };
        let counts = |session: &Entity<Session>, cx: &App| {
            let session = session.read(cx);
            let seen = session.glance(chat);
            seen.map_or((0, 0), |seen| (seen.items.len(), seen.waits()))
        };
        let before = counts(&session, cx);
        let files = ask["files"].as_array().map_or(&[][..], Vec::as_slice);
        let again = ask["again"] == true;
        let said = said.or_else(|| {
            if seat.is_some() {
                return None;
            }
            let talk = &self.talks[known?];
            talk.waits.borrow().get(&rewrites?).copied()
        });
        let send = |session: &mut Session, cx: &mut Context<Session>| match rewrites {
            None if again => session.again_from_phone(workspace, cx),
            Some(at) => session.edit_from_phone(said, at, text, place.into(), workspace, cx),
            None => session.with_files_from_phone(files, cx, |session, cx| {
                session.send_from_phone(text, place.into(), workspace, cx)
            })?,
        };
        let sent = session.update(cx, |session, cx| match session.chat_id() == chat {
            true => send(session, cx),
            false => session
                .reached_afar(chat, cx, send)
                .unwrap_or_else(|| Err(tell(GONE).into())),
        });
        if let Err(why) = sent {
            if guest {
                shared.update(cx, |shared, cx| shared.release_guest(&session, cx));
            }
            return Err(why);
        }
        let said = {
            let session = session.read(cx);
            let items = session.glance(chat).map_or(&[][..], |seen| seen.items);
            let new = items.iter().enumerate().skip(before.0);
            let of = |kind: fn(&Item) -> bool| new.clone().find(|(_, item)| kind(item));
            of(|item| matches!(item, Item::User(_)))
                .or_else(|| of(|item| matches!(item, Item::Files(_))))
                .map(|(at, _)| at)
        };
        if let Some(talk) = known.and_then(|at| self.talks.get_mut(at)) {
            if let (Some(at), Some(mark)) = (said, ask["mark"].as_str()) {
                talk.marks.insert(at, mark.to_owned());
            }
            let shown = said.is_some() || counts(&session, cx).1 > before.1;
            self.tell_chat_later(chat, cx);
            return Ok(json!({"taken": true, "shown": shown}));
        }
        let from = said.map_or(before.0, |at| at + 1);
        let opened = said.is_some() || rewrites.is_some() || again;
        self.attach(line, chat, session, guest, from, opened, cx);
        Ok(said.map_or(Value::Null, |_| json!({"until": from})))
    }

    pub(super) fn react(&mut self, ask: &Value, cx: &mut Context<Self>) -> Result<Value, String> {
        let chat = ask["id"].as_str().unwrap_or_default();
        let at = ask["at"].as_u64().ok_or(tell(CHANGED))? as usize;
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
            same.then_some(()).ok_or(tell(CHANGED))?;
            shared.delete_chat(id, cx);
            match shared.chats.iter().any(|chat| chat.id == id) {
                true => Err(say!("会話を削除できませんでした").into()),
                false => Ok(json!({})),
            }
        })
    }

    pub(super) fn choose_bot(
        &mut self,
        ask: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let text = |key: &str| ask[key].as_str().unwrap_or_default();
        ai::shared(cx).update(cx, |shared, cx| {
            shared.choose_bot_from_phone(text("id"), text("bot"), cx)
        })?;
        Ok(json!({}))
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
        let mut later = false;
        for talk in self.talks.iter_mut().filter(|talk| talk.chat == chat) {
            later |= !std::mem::replace(&mut talk.telling, true);
        }
        if !later {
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
        let mut done = Vec::new();
        for (at, talk) in self.talks.iter_mut().enumerate() {
            if talk.chat != chat {
                continue;
            }
            talk.telling = false;
            let shown = talk.shown(cx);
            if shown != talk.told {
                let mut told = shown.clone();
                told["now"] = json!(malakt_core::now_ms());
                talk.line.say(&told);
            }
            if shown["running"] == false {
                done.push(at);
            }
            talk.told = shown;
        }
        for at in done.into_iter().rev() {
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
