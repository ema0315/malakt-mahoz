use std::cell::RefCell;
use std::rc::Rc;

use malakt_ai::queue::Wait;
use malakt_ai::talk::{self, Asks, Message, Rooms, Scene, ScreenStore, Waits};

use super::wired::{Bridge, Desk};
use super::*;

#[derive(Clone)]
pub struct Talks {
    rooms: Rooms,
    store: Arc<ScreenStore>,
}

impl Global for Talks {}

pub fn serve(session: &Entity<Session>, cx: &mut App) -> Rooms {
    let bridge = Bridge::open(cx);
    let desk = Desk::new(bridge, session, cx);
    let store = Arc::new(ScreenStore::default());
    let shelf = session.read(cx).shelf();
    let rooms = Rooms::new(store.clone(), shelf, Arc::new(desk.clone()));
    desk.serve(&rooms);
    cx.set_global(Talks {
        rooms: rooms.clone(),
        store,
    });
    let changes = desk.changes();
    let root = session.downgrade();
    let held: Rc<RefCell<HashSet<String>>> = Rc::default();
    let late = held.clone();
    session.update(cx, |_, cx| {
        cx.observe_self(move |root, cx| {
            let waiting = std::mem::take(&mut *late.borrow_mut());
            let left = waiting
                .into_iter()
                .filter(|chat| !root.follow_room(chat, cx));
            let left: Vec<String> = left.collect();
            late.borrow_mut().extend(left);
        })
        .detach();
    });
    cx.spawn(async move |cx| {
        while let Ok((chat, _)) = changes.recv().await {
            let mut chats = vec![chat];
            while let Ok((chat, _)) = changes.try_recv() {
                if !chats.contains(&chat) {
                    chats.push(chat);
                }
            }
            let shown = root.update(cx, |root, cx| {
                for chat in chats {
                    if !root.follow_room(&chat, cx) {
                        held.borrow_mut().insert(chat);
                    }
                }
            });
            if shown.is_err() {
                break;
            }
        }
    })
    .detach();
    rooms
}

pub(super) fn carried_in(refs: &[Value]) -> [Vec<(String, SharedString)>; 3] {
    let mut carried: [Vec<(String, SharedString)>; 3] = Default::default();
    for one in refs {
        let list = match RefKind::from_key(one["kind"].as_str()) {
            RefKind::Task => 0,
            RefKind::Workspace => 1,
            RefKind::Comment => 2,
        };
        let text = |key: &str| one[key].as_str().unwrap_or_default().to_owned();
        carried[list].push((text("id"), text("name").into()));
    }
    carried
}

impl Pending {
    fn of_room(asks: Asks) -> Self {
        let (answer, keep) = async_channel::bounded(1);
        Self {
            text: asks.what.text.into(),
            shell: asks.what.tool == tools::RUN_SHELL,
            tool: asks.what.tool,
            answer,
            from_parallel: asks.from_parallel,
            ask: Some(asks.what.id),
            _keep: Some(keep),
        }
    }
}

impl Session {
    pub(super) fn holder(&self, chat: &str, cx: &Context<Self>) -> Option<Entity<Session>> {
        if self.conversation == chat || self.chat_running(chat) {
            return Some(cx.entity());
        }
        let guests = self.guests.iter().map(|guest| &guest.session);
        let parallel = self.parallel.iter().map(|p| &p.session);
        let mut held = guests.chain(parallel);
        held.find(|s| s.read(cx).conversation == chat).cloned()
    }

    fn in_holder<R>(
        &mut self,
        holder: &Entity<Session>,
        chat: &str,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Session, &mut Context<Session>) -> R,
    ) -> Option<R> {
        if *holder == cx.entity() {
            self.in_conv(chat, true, cx, act)
        } else {
            Some(holder.update(cx, act))
        }
    }

    pub(super) fn follow_room(&mut self, chat: &str, cx: &mut Context<Self>) -> bool {
        let Some(talks) = cx.try_global::<Talks>().cloned() else {
            return true;
        };
        self.write_rooms(&talks, cx);
        let mut holder = self.holder(chat, cx);
        if holder.is_none() {
            if let Some(origin) = talks.rooms.origin(chat) {
                let look = talks.rooms.look(&origin, None);
                if let Some(scene) = look.and_then(|look| look.scene) {
                    self.follow_branches(&origin, &scene.waits, cx);
                    holder = self.holder(chat, cx);
                }
            }
        }
        let (drawn, auto) = match &holder {
            Some(holder) if *holder == cx.entity() => {
                let mut behind = self.background.iter();
                let behind = behind.find(|conv| conv.conversation == chat);
                behind.map_or((self.room, self.auto), |conv| (conv.room, conv.auto))
            }
            Some(holder) => (holder.read(cx).room, false),
            None => (None, false),
        };
        if auto {
            return false;
        }
        let Some(mut look) = talks.rooms.look(chat, drawn) else {
            return true;
        };
        if let Some(scene) = &look.scene {
            self.follow_branches(chat, &scene.waits, cx);
        }
        let Some(holder) = holder else {
            return true;
        };
        let text_only = look.scene.is_none();
        let live = self.in_holder(&holder, chat, cx, |s, cx| {
            s.busy = look.since.is_some();
            s.busy_since = look.since;
            s.streaming = Some(look.writing).filter(|text| !text.is_empty());
            s.show_ask(look.ask);
            if let Some(scene) = look.scene.take() {
                s.show_scene(scene);
            }
            let live = s.conv_live();
            if !live {
                s.room = None;
                s.saved_chat = s.chat_mark();
            }
            match text_only {
                true => cx.emit(TextChanged),
                false => cx.notify(),
            }
            live
        });
        if live == Some(false) {
            self.room_rested(&holder, chat, cx);
        }
        self.time_parallel(&holder, live == Some(true), cx);
        true
    }

    fn write_rooms(&mut self, talks: &Talks, cx: &mut Context<Self>) {
        if !talks.store.unwritten() {
            return;
        }
        let written = self.db.update(cx, |db, _| {
            talks.store.write(&mut db.store)?;
            let store = &db.store;
            let index = chats::index(store).map_err(|e| e.to_string())?;
            let threads = chats::threads(store).map_err(|e| e.to_string())?;
            Ok::<_, String>((index, threads))
        });
        match written {
            Ok((index, threads)) => {
                self.chats = index.chats.into_iter().map(ChatInfo::from).collect();
                self.threads = threads;
            }
            Err(why) => {
                self.error = Some(format!("会話を保存できませんでした: {why}").into());
            }
        }
        cx.notify();
    }

    fn room_rested(&mut self, holder: &Entity<Session>, chat: &str, cx: &mut Context<Self>) {
        let own = *holder == cx.entity();
        if own && self.conversation != chat {
            return;
        }
        let read = |s: &Session| (s.own_choice(), s.chat_task.clone(), s.chat_mark());
        let (choice, task, mark) = if own {
            read(self)
        } else {
            read(holder.read(cx))
        };
        if let Some(guest) = self.guests.iter_mut().find(|g| g.session == *holder) {
            guest.saved = mark;
        }
        let ai = choice.map(|choice| choice.json());
        let kept = self.keep(cx, |store| {
            let Some(mut saved) = chats::load(store, chat)? else {
                return Ok(());
            };
            match ai {
                Some(ai) if saved["ai"] != ai => {
                    saved["ai"] = ai;
                    chats::save(store, chat, &saved)
                }
                _ => Ok(()),
            }
        });
        let row = self.chats.iter_mut().find(|row| row.id == chat);
        if let (Some(row), Some((id, title))) = (row, task) {
            (row.task, row.title) = (Some(id), title);
        }
        if kept {
            self.save_index(cx);
        }
    }

    fn show_ask(&mut self, asks: Option<Asks>) {
        let shown = self.pending.as_ref().and_then(|pending| pending.ask);
        match asks {
            Some(asks) if shown == Some(asks.what.id) => {}
            Some(asks) => self.pending = Some(Pending::of_room(asks)),
            None => {
                self.pending.take_if(|pending| pending.ask.is_some());
            }
        }
    }

    fn show_scene(&mut self, scene: Scene) {
        self.room = Some(scene.drawn);
        self.items.clear();
        self.item_times.clear();
        self.tool_spans.clear();
        self.reactions.clear();
        self.edited.clear();
        self.asked.clear();
        self.heard_later.clear();
        self.take_items(&scene.items);
        self.unread.clear();
        for (ix, item) in scene.items.iter().enumerate() {
            if let Some(since) = item["since"].as_i64() {
                self.tool_spans.insert(ix, (since, None));
            }
        }
        self.take_reactions(&scene.notes);
        self.turns = scene.turns;
        self.squeezed = scene.squeezed;
        let (used, parts) = scene.context.unzip();
        self.context_used = used;
        self.context_parts = parts.unwrap_or_default();
        self.queued.clear();
        self.routing.clear();
        self.routing_seq.clear();
        self.routing_items.clear();
        self.rerouted.clear();
        for waits in &scene.waits {
            self.sent_seq = self.sent_seq.max(waits.said.id);
            match waits.wait {
                Wait::Routing => {
                    self.routing.push(waits.said.text.clone().into());
                    self.routing_seq.push(waits.said.id);
                    self.routing_items.push(Some(waits.last));
                }
                Wait::Queued => {
                    let queued = self.queued_in_room(waits);
                    self.queued.push(queued);
                }
                Wait::Unread => {
                    self.unread.insert(waits.last);
                }
                Wait::Parallel { .. } => {}
            }
        }
    }

    fn queued_in_room(&mut self, waits: &Waits) -> Queued {
        let Message {
            files, refs, place, ..
        } = waits.said.body.clone();
        let [attached, attached_workspaces, attached_comments] = carried_in(&refs);
        let files = files.into_iter().map(|part| {
            self.next_file += 1;
            AttachedFile {
                id: self.next_file,
                name: part.name.clone().into(),
                part: Some(part),
            }
        });
        Queued {
            seq: waits.said.id,
            text: waits.said.text.clone(),
            place,
            attached,
            attached_workspaces,
            attached_comments,
            files: files.collect(),
            shown: Some((waits.first, waits.last)),
            phone: false,
        }
    }

    fn follow_branches(&mut self, origin: &str, waits: &[Waits], cx: &mut Context<Self>) {
        let mut going = Vec::new();
        for waits in waits {
            let (Wait::Parallel { done }, Some(branch)) = (waits.wait, &waits.branch) else {
                continue;
            };
            going.push(branch.chat.clone());
            let shown = |p: &Parallel| p.session.read(cx).conversation == branch.chat;
            if done || self.parallel.iter().any(shown) {
                continue;
            }
            let queued = self.queued_in_room(waits);
            let bot = self
                .holder(origin, cx)
                .and_then(|holder| match holder == cx.entity() {
                    true if self.conversation == origin => self.bot.clone(),
                    true => {
                        let mut behind = self.background.iter();
                        let behind = behind.find(|conv| conv.conversation == origin);
                        behind.and_then(|conv| conv.bot.clone())
                    }
                    false => holder.read(cx).bot.clone(),
                });
            let worker = self.new_worker(bot, cx);
            worker.update(cx, |w, _| {
                w.conversation.clone_from(&branch.chat);
                w.thread.clone_from(&branch.thread);
                w.busy = true;
            });
            let watch = cx.observe(&worker, |this, worker, cx| {
                this.parallel_changed(&worker, cx)
            });
            self.parallel.push(Parallel {
                session: worker,
                title: waits.said.title().into(),
                done: false,
                error: None,
                origin: origin.to_owned(),
                delivered: true,
                started: malakt_core::now_ms(),
                ended: None,
                after: None,
                queued: Some(queued),
                in_room: true,
                asking: Vec::new(),
                asking_watch: Vec::new(),
                asked_by: None,
                _watch: watch,
            });
            cx.notify();
        }
        let gone = |p: &Parallel, cx: &App| {
            let chat = &p.session.read(cx).conversation;
            p.in_room && !p.done && p.origin == origin && !going.contains(chat)
        };
        let stopped = self.parallel.iter().filter(|p| gone(p, cx));
        let stopped: Vec<_> = stopped.map(|p| p.session.clone()).collect();
        for session in stopped {
            session.update(cx, |s, _| s.kill_command() | s.kill_agents());
        }
        let shown = self.parallel.len();
        self.parallel.retain(|p| !gone(p, cx));
        if self.parallel.len() != shown {
            cx.notify();
        }
    }

    fn time_parallel(&mut self, holder: &Entity<Session>, live: bool, cx: &mut Context<Self>) {
        let own = |p: &&mut Parallel| p.in_room && p.session == *holder;
        let Some(p) = self.parallel.iter_mut().find(own) else {
            return;
        };
        if live == !p.done {
            return;
        }
        let now = malakt_core::now_ms();
        p.done = !live;
        if live {
            (p.error, p.queued, p.started, p.ended) = (None, None, now, None);
        } else {
            p.ended = Some(now);
            let items = &holder.read(cx).items;
            let last = items
                .iter()
                .rev()
                .find(|item| matches!(item, Item::Error(_) | Item::Assistant(_)));
            p.error = last.and_then(|item| match item {
                Item::Error(why) => Some(why.clone()),
                _ => None,
            });
            self.trim_parallel(cx);
        }
        cx.notify();
    }

    pub(super) fn decide_in_room(&mut self, ask: u64, decision: Decision, cx: &App) {
        let Some(talks) = cx.try_global::<Talks>() else {
            return;
        };
        let answer = match decision {
            Decision::Allow => talk::Decision::Allow,
            Decision::AllowAlways => talk::Decision::Always,
            Decision::Deny => talk::Decision::Deny,
        };
        drop(talks.rooms.decide(&self.conversation, ask, answer));
    }
}

#[cfg(test)]
mod tests;
