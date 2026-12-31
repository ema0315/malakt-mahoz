use malakt_words::say;
use std::cell::RefCell;
use std::rc::Rc;

use malakt_ai::queue::Wait;
use malakt_ai::talk::{self, Asks, Message, Rooms, Scene, ScreenStore, SentAs, WaitingAct, Waits};

use super::wired::{Bridge, Desk};
use super::*;

#[derive(Clone)]
pub struct Talks {
    pub rooms: Rooms,
    pub store: Arc<ScreenStore>,
    desk: Desk,
    seen: Rc<RefCell<HashMap<String, u64>>>,
}

impl Global for Talks {}

pub(super) struct Apart {
    talks: Talks,
    chat: String,
    from: usize,
}

impl Drop for Apart {
    fn drop(&mut self) {
        self.talks.desk.give_back(&self.chat);
        self.talks.rooms.leave(&self.chat);
    }
}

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
        desk: desk.clone(),
        seen: Rc::default(),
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
    let watched = rooms.clone();
    cx.spawn(async move |cx| {
        let mut running = Vec::new();
        while let Ok((chat, _)) = changes.recv().await {
            let mut chats = vec![chat];
            while let Ok((chat, _)) = changes.try_recv() {
                if !chats.contains(&chat) {
                    chats.push(chat);
                }
            }
            let mut now = watched.running();
            now.sort();
            let turned = running != now;
            running = now;
            let shown = root.update(cx, |root, cx| {
                if turned {
                    cx.notify();
                }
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

pub fn works(cx: &App) -> impl Fn() -> bool + Send + Sync + use<> {
    let talks = cx.try_global::<Talks>();
    let talks = talks.map(|talks| (talks.desk.clone(), talks.rooms.clone()));
    move || {
        talks
            .as_ref()
            .is_some_and(|(desk, rooms)| desk.works(rooms))
    }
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

pub(crate) fn running(cx: &App) -> Vec<String> {
    let running = talks(cx).map(|talks| talks.rooms.running());
    let mut running = running.unwrap_or_default();
    running.sort();
    running
}

pub(super) fn talks(cx: &App) -> Option<Talks> {
    cx.try_global::<Talks>().cloned()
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
    pub(crate) fn holding(&self, chat: &str, cx: &App) -> Option<Entity<Session>> {
        let guests = self.guests.iter().map(|guest| &guest.session);
        let parallel = self.parallel.iter().map(|p| &p.session);
        let mut held = guests.chain(parallel);
        held.find(|s| s.read(cx).conversation == chat).cloned()
    }

    pub(super) fn holder(&self, chat: &str, cx: &Context<Self>) -> Option<Entity<Session>> {
        if self.conversation == chat || self.chat_running(chat) {
            return Some(cx.entity());
        }
        self.holding(chat, cx)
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

    fn follow_apart(&mut self, talks: &Talks, chat: &str, cx: &mut Context<Self>) -> bool {
        let borrows = |apart: &Option<Apart>| apart.as_ref().is_some_and(|one| one.chat == chat);
        let conv = match borrows(&self.apart) {
            true => Some(self.conversation.clone()),
            false => {
                let mut behind = self.background.iter();
                let behind = behind.find(|conv| borrows(&conv.apart));
                behind.map(|conv| conv.conversation.clone())
            }
        };
        let Some(conv) = conv else {
            return false;
        };
        let ask = talks.rooms.look(chat, None).and_then(|look| look.ask);
        self.in_conv(&conv, false, cx, |s, cx| {
            s.show_ask(ask);
            cx.notify();
        });
        true
    }

    pub(super) fn follow_room(&mut self, chat: &str, cx: &mut Context<Self>) -> bool {
        let Some(talks) = talks(cx) else {
            return true;
        };
        self.write_rooms(&talks, cx);
        if self.follow_apart(&talks, chat, cx) {
            return true;
        }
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
        let auto = match &holder {
            Some(holder) if *holder == cx.entity() => {
                let mut behind = self.background.iter();
                let behind = behind.find(|conv| conv.conversation == chat);
                behind.map_or(self.auto || self.own_command, |conv| {
                    conv.auto || conv.own_command
                })
            }
            Some(holder) => {
                let holder = holder.read(cx);
                holder.auto || holder.own_command
            }
            None => false,
        };
        if auto {
            return false;
        }
        let seen = talks.seen.borrow().get(chat).copied();
        let Some(look) = talks.rooms.look(chat, seen) else {
            return true;
        };
        self.write_rooms(&talks, cx);
        let changed = look.scene.is_some();
        if let Some(scene) = look.scene {
            talks.seen.borrow_mut().insert(chat.to_owned(), scene.drawn);
            self.follow_branches(chat, &scene.waits, cx);
        }
        let Some(holder) = holder else {
            return true;
        };
        let rested = look.rests && changed;
        let own = holder == cx.entity();
        let settled = self.in_holder(&holder, chat, cx, |s, cx| {
            let settled = s.follow_own(&talks, cx);
            if own && (rested || settled) {
                s.write_rooms(&talks, cx);
                s.room_rested(&cx.entity(), chat, cx);
            }
            settled
        });
        if !own && (rested || settled == Some(true)) {
            self.write_rooms(&talks, cx);
            self.room_rested(&holder, chat, cx);
        }
        self.time_parallel(&holder, !look.rests, cx);
        true
    }

    fn follow_own(&mut self, talks: &Talks, cx: &mut Context<Self>) -> bool {
        let Some(look) = talks.rooms.look(&self.conversation, self.room) else {
            return false;
        };
        let settled = look.rests && self.room.is_some();
        let changed = look.scene.is_some();
        self.busy = look.since.is_some();
        self.busy_since = look.since;
        self.agent_wait.waiting = look.awaiting;
        self.streaming = Some(look.writing).filter(|text| !text.is_empty());
        self.job_title = look.title;
        self.show_ask(look.ask);
        if let Some(scene) = look.scene {
            self.show_scene(scene);
        }
        if look.rests {
            self.room = None;
            self.saved_chat = self.chat_mark();
        }
        match changed {
            true => cx.notify(),
            false => cx.emit(TextChanged),
        }
        settled
    }

    fn room_talks(&self, cx: &App) -> Option<Talks> {
        let own = !self.auto && !self.own_command;
        talks(cx).filter(|_| own && !self.is_mirror())
    }

    pub(super) fn uses_room(&self, cx: &App) -> bool {
        self.room_talks(cx).is_some()
    }

    pub(super) fn in_room<T>(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Self, &Talks, &str) -> Result<T, String>,
    ) -> Option<T> {
        let talks = talks(cx)?;
        let chat = self.conversation.clone();
        let written = !self.items.is_empty() || self.saved_chat.0 > 0;
        if self.room.is_none() && written && self.chat_mark() != self.saved_chat {
            let json = self.chat_json();
            if !self.save_talk(&chat, &json, cx) {
                return None;
            }
        }
        let origin = self.thread.as_ref().map(|of| of.chat.clone());
        let mut ids = vec![chat.as_str()];
        ids.extend(origin.as_deref());
        let read = self
            .db
            .update(cx, |db, _| talks.store.read(&mut db.store, &ids));
        let done = read.and_then(|()| act(self, &talks, &chat));
        if done.is_ok() || self.room.is_some() {
            self.follow_own(&talks, cx);
        }
        match done {
            Ok(done) => {
                self.error = None;
                if !self.worker {
                    self.write_rooms(&talks, cx);
                }
                Some(done)
            }
            Err(why) => {
                self.error = Some(why.into());
                cx.notify();
                None
            }
        }
    }

    pub(super) fn say_hooked(
        &mut self,
        bot: &str,
        message: Message,
        choice: Option<Choice>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let choice = choice
            .or_else(|| self.chat_ai.clone())
            .or_else(|| (self.front.is_some() || self.worker).then(|| self.bot_choice(bot)));
        let sent = self.in_room(cx, |_, talks, chat| {
            talks.desk.ask_with(chat, choice);
            talks.rooms.say(chat, bot, message, None)
        });
        let failed = || self.error.clone().map(|why| why.to_string());
        sent.map(drop)
            .ok_or_else(|| failed().unwrap_or_else(|| say!("会話を始められませんでした").into()))
    }

    fn message(
        &mut self,
        text: &str,
        place: String,
        cx: &mut Context<Self>,
    ) -> Result<Message, String> {
        let (_, refs) = self.read_attached(
            &self.attached.clone(),
            &self.attached_workspaces.clone(),
            &self.attached_comments.clone(),
            cx,
        )?;
        let refs = match refs.is_empty() {
            true => Vec::new(),
            false => item_json(&Item::Refs(refs))["refs"]
                .as_array()
                .cloned()
                .unwrap_or_default(),
        };
        let files = self.files.iter().filter_map(|file| file.part.clone());
        Ok(Message {
            text: text.to_owned(),
            files: files.collect(),
            refs,
            place,
            workspace: self.workspace.clone(),
            mark: None,
            row: None,
            errand: self.errand.take(),
            unwatched: std::mem::take(&mut self.unwatched),
        })
    }

    pub(super) fn say_in_room(
        &mut self,
        text: &str,
        place: String,
        now: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        self.reread_chat_task(cx);
        let message = self.message(text, place, cx);
        let bot = self.current_bot(cx).map(|bot| bot.id);
        if let (Some(own), Ok(now)) = (&mut self.bot, &bot) {
            own.clone_from(now);
        }
        let thread = self.thread.clone();
        let alone = self.alone;
        let sent = self.in_room(cx, |_, talks, chat| {
            let message = message?;
            talks.desk.keep_whole(chat, alone);
            if now {
                let sent = talks.rooms.steer(chat, message.clone(), true)?;
                if sent.state != SentAs::Idle {
                    return Ok(sent);
                }
            }
            talks.rooms.say(chat, &bot?, message, thread)
        });
        if sent.is_none() {
            return false;
        }
        self.attached.clear();
        self.attached_workspaces.clear();
        self.attached_comments.clear();
        self.files.clear();
        true
    }

    pub(super) fn carry_into_room(&mut self, cx: &mut Context<Self>) -> bool {
        let unlocked = self.db.read(cx).unlocked;
        let edits = std::mem::take(&mut self.edits);
        let (edits, locked): (Vec<_>, Vec<_>) =
            edits.into_iter().partition(|e| unlocked || e.phone);
        self.edits = locked;
        let queued = std::mem::take(&mut self.queued);
        if edits.is_empty() && queued.is_empty() {
            return false;
        }
        for edit in &edits {
            self.items[edit.ix] = Item::User(edit.old.clone().into());
        }
        let shown: HashSet<usize> = queued
            .iter()
            .filter_map(|one| one.shown)
            .flat_map(|(first, last)| first..=last)
            .collect();
        let mut rows = self.saved_rows();
        if !shown.is_empty() {
            self.leave_rows(&rows, &shown);
        }
        self.saved_chat.0 = usize::MAX;
        for edit in edits {
            self.edit_in_room(edit.ix, &edit.new, cx);
        }
        let composer = (
            std::mem::take(&mut self.attached),
            std::mem::take(&mut self.attached_workspaces),
            std::mem::take(&mut self.attached_comments),
            std::mem::take(&mut self.files),
        );
        let by_phone = self.from_phone;
        let behind = self.front.is_some();
        for one in queued {
            self.attached = one.attached;
            self.attached_workspaces = one.attached_workspaces;
            self.attached_comments = one.attached_comments;
            self.files = one.files;
            self.from_phone = one.phone;
            if !self.send_shown(&one.text, one.place, None, cx) {
                let what = clip_chars(&one.text, 20);
                let why = self.error.take();
                let why = why.map(|why| format!(": {why}")).unwrap_or_default();
                let (first, last) = one.shown.unwrap_or((1, 0));
                let unsent = (first..=last).filter_map(|ix| rows.get_mut(ix).map(Value::take));
                self.show_unsent(&unsent.collect::<Vec<_>>(), cx);
                self.error = Some(match behind {
                    true => say!(
                        "裏で動いている会話の「{what}」を送れませんでした{why}",
                        what,
                        why
                    )
                    .into(),
                    false => say!("「{what}」を送れませんでした{why}", what, why).into(),
                });
                cx.notify();
            }
        }
        self.from_phone = by_phone;
        (
            self.attached,
            self.attached_workspaces,
            self.attached_comments,
            self.files,
        ) = composer;
        true
    }

    fn saved_rows(&self) -> Vec<Value> {
        let mut chat: Value = serde_json::from_str(&self.chat_json()).unwrap_or_default();
        match chat["items"].take() {
            Value::Array(rows) => rows,
            _ => Vec::new(),
        }
    }

    fn show_unsent(&mut self, rows: &[Value], cx: &mut Context<Self>) {
        if self.room.is_none() {
            self.take_items(rows);
            return;
        }
        for row in rows {
            self.add_row(item_from(row), cx);
        }
    }

    fn leave_rows(&mut self, items: &[Value], gone: &HashSet<usize>) {
        let kept = items.iter().enumerate();
        let kept = kept.filter(|(ix, _)| !gone.contains(ix));
        let kept: Vec<Value> = kept.map(|(_, item)| item.clone()).collect();
        self.items.clear();
        self.item_times.clear();
        self.tool_spans.clear();
        self.reactions.clear();
        self.edited.clear();
        self.asked.clear();
        self.unread.clear();
        self.take_items(&kept);
    }

    pub(super) fn reread_room(&mut self, chat: &str, cx: &mut Context<Self>) {
        let Some(talks) = talks(cx) else {
            return;
        };
        let read = self.db.update(cx, |db, _| {
            talks.store.read(&mut db.store, &[chat])?;
            talks.rooms.reread(chat)
        });
        if let Err(why) = read {
            self.error = Some(why.into());
        }
    }

    pub(super) fn add_row(&mut self, item: Item, cx: &mut Context<Self>) {
        if let Some(talks) = talks(cx).filter(|_| self.room.is_some()) {
            let row = malakt_core::new_id();
            talks.desk.show(&self.conversation, &row, item_json(&item));
        }
        self.items.push(item);
        cx.notify();
    }

    pub(super) fn stop_room(&mut self, cx: &mut Context<Self>) {
        self.in_room(cx, |_, talks, chat| {
            talks.rooms.stop(chat);
            Ok(())
        });
    }

    pub(super) fn wait_in_room(&mut self, id: u64, act: WaitingAct, cx: &mut Context<Self>) {
        self.in_room(cx, |_, talks, chat| talks.rooms.waiting(chat, id, act));
        if !self.worker {
            let chat = self.conversation.clone();
            self.follow_room(&chat, cx);
        }
    }

    pub(super) fn branch_back(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.parallel.get(ix).filter(|p| p.movable()) else {
            return;
        };
        let origin = p.origin.clone();
        let (Some(queued), Some(talks)) = (&p.queued, talks(cx)) else {
            return;
        };
        if let Err(why) = talks.rooms.waiting(&origin, queued.seq, WaitingAct::Back) {
            self.error = Some(why.into());
        }
        cx.notify();
    }

    pub(super) fn edit_in_room(&mut self, ix: usize, text: &str, cx: &mut Context<Self>) -> bool {
        let edited = self.in_room(cx, |_, talks, chat| talks.rooms.edit(chat, ix, text));
        edited.is_some()
    }

    pub(super) fn edit_said_in_room(
        &mut self,
        id: u64,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let edited = self.in_room(cx, |_, talks, chat| talks.rooms.edit_said(chat, id, text));
        edited.is_some()
    }

    pub(crate) fn again_from_phone(
        &mut self,
        workspace: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.take_back(cx);
        let idle = !self.busy;
        if idle {
            self.phone_workspace = Some(workspace);
        }
        self.from_phone = true;
        let done = self.in_room(cx, |_, talks, chat| talks.rooms.again(chat));
        self.from_phone = false;
        if done.is_some() {
            return Ok(());
        }
        if idle {
            self.leave_phone();
        }
        Err(say!("送り直せませんでした").into())
    }

    pub(super) fn react_in_room(&mut self, ix: usize, emoji: &str, cx: &mut Context<Self>) {
        self.in_room(cx, |_, talks, chat| talks.rooms.react(chat, ix, emoji));
    }

    pub(super) fn tell_reactions(&mut self, place: &str, cx: &mut Context<Self>) {
        self.in_room(cx, |_, talks, chat| {
            talks.rooms.answer_reactions(chat, place)
        });
    }

    pub(super) fn delete_room(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Result<Vec<String>, String> {
        let threads = self.threads.iter().filter(|thread| thread.of.chat == id);
        let gone: Vec<String> = threads.map(|thread| thread.id.clone()).collect();
        let Some(talks) = talks(cx) else {
            let gone = self.db.update(cx, |db, _| chats::delete(&mut db.store, id));
            let gone = gone.map_err(|e| e.to_string())?;
            return Ok(gone.into_iter().map(|thread| thread.id).collect());
        };
        self.db.update(cx, |db, _| {
            talks.store.read(&mut db.store, &[id])?;
            talks.rooms.delete_chat_only(id)?;
            talks.store.write(&mut db.store)
        })?;
        for p in &mut self.parallel {
            if p.branched && !p.done && (p.origin == id || gone.contains(&p.origin)) {
                (p.delivered, p.queued) = (false, None);
            }
        }
        Ok(gone)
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
                self.know_lists(cx);
            }
            Err(why) => {
                self.error = Some(say!("会話を保存できませんでした: {why}", why).into());
            }
        }
        cx.notify();
    }

    fn room_rested(&mut self, holder: &Entity<Session>, chat: &str, cx: &mut Context<Self>) {
        let own = *holder == cx.entity();
        match own {
            true => self.read_again(cx),
            false => holder.update(cx, |holder, cx| holder.read_again(cx)),
        };
        let read = |s: &Session| {
            let choice = match s.front.is_some() {
                true => s.chat_ai.clone(),
                false => s.own_choice(),
            };
            (choice, s.chat_task.clone(), s.chat_mark())
        };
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
            Some(_) if shown.is_none() && self.pending.as_ref().is_some_and(Pending::waited) => {}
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
        self.agent_wait.called = scene.rewritten;
        self.poke_if_waiting();
    }

    fn queued_in_room(&mut self, waits: &Waits) -> Queued {
        let Message {
            files, refs, place, ..
        } = waits.said.body.clone();
        let [attached, attached_workspaces, attached_comments] = carried_in(&refs);
        let files = files.into_iter().map(|part| AttachedFile {
            id: next_file(),
            name: part.name.clone().into(),
            part: Some(part),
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
        let Some(talks) = talks(cx) else {
            return;
        };
        let mut going = Vec::new();
        for waits in waits {
            let (Wait::Parallel { done }, Some(branch)) = (waits.wait, &waits.branch) else {
                continue;
            };
            going.push(branch.chat.clone());
            if done
                || self.dismissed.contains(&branch.chat)
                || self.holder(&branch.chat, cx).is_some()
            {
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
            worker.update(cx, |w, cx| {
                w.conversation.clone_from(&branch.chat);
                w.thread.clone_from(&branch.thread);
                w.busy = true;
                w.follow_own(&talks, cx);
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
                branched: true,
                asking: Vec::new(),
                asking_watch: Vec::new(),
                asked_by: None,
                _watch: watch,
            });
            cx.notify();
        }
        let gone = |p: &Parallel, cx: &App| {
            let chat = &p.session.read(cx).conversation;
            p.branched && p.origin == origin && !p.done && !going.contains(chat)
        };
        let stopped = self.parallel.iter().filter(|p| gone(p, cx));
        let stopped: Vec<_> = stopped.map(|p| p.session.clone()).collect();
        for session in stopped {
            session.update(cx, |s, cx| {
                s.kill_command();
                s.kill_agents();
                s.busy = false;
                cx.notify();
            });
        }
        let shown = self.parallel.len();
        self.parallel.retain(|p| !gone(p, cx));
        if self.parallel.len() != shown {
            cx.notify();
        }
    }

    fn time_parallel(&mut self, holder: &Entity<Session>, live: bool, cx: &mut Context<Self>) {
        let own = |p: &&mut Parallel| p.session == *holder;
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
            p.delivered &= p.branched;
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
            match p.after.clone().filter(|_| p.asking.is_empty()) {
                Some(after) => self.end_errand(holder, &after, cx),
                None if !p.branched => self.end_talk(holder, cx),
                None => {}
            }
            self.trim_parallel(cx);
        }
        cx.notify();
    }

    pub(super) fn room_chat(&self) -> &str {
        let apart = self.apart.as_ref();
        apart.map_or(&self.conversation, |apart| &apart.chat)
    }

    pub(super) async fn talk_apart(
        this: &Live,
        message: String,
        place: String,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        Self::talk_expecting(this, message, place, None, cx).await
    }

    pub(super) async fn talk_expecting(
        this: &Live,
        message: String,
        place: String,
        expecting: Option<(Trigger, String)>,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let ended = this
            .update(cx, |s, cx| s.begin_apart(message, place, expecting, cx))
            .map_err(gone)??;
        let done = ended.recv().await;
        let done = done.unwrap_or_else(|_| Err(say!("チャットが閉じられました").into()));
        this.update(cx, |s, _| s.end_apart(done.is_err()))
            .map_err(gone)?;
        done
    }

    fn begin_apart(
        &mut self,
        text: String,
        place: String,
        expecting: Option<(Trigger, String)>,
        cx: &mut Context<Self>,
    ) -> Result<async_channel::Receiver<Result<(), String>>, String> {
        let talks = talks(cx).ok_or(say!("会話を始められませんでした"))?;
        let bot = self.speaking_bot(cx)?.id;
        let (tell, ended) = async_channel::bounded(1);
        let chat = malakt_core::new_id();
        self.db
            .update(cx, |db, _| talks.store.read(&mut db.store, &[&chat]))?;
        if let Some((trigger, instruction)) = expecting {
            self.db
                .update(cx, |db, _| {
                    db.store.start_expecting(&chat, trigger, &instruction)
                })
                .map_err(|why| why.to_string())?;
        }
        talks.desk.lend(&chat, &self.conversation, tell);
        self.apart = Some(Apart {
            talks: talks.clone(),
            chat: chat.clone(),
            from: self.items.len(),
        });
        let errand = talk::Errand {
            shown: Some(String::new()),
            unlisted: true,
            ..Default::default()
        };
        let message = Message {
            text,
            place,
            errand: Some(errand),
            unwatched: std::mem::take(&mut self.unwatched),
            ..Message::default()
        };
        talks.rooms.say(&chat, &bot, message, None)?;
        Ok(ended)
    }

    pub(super) fn end_apart(&mut self, failed: bool) {
        let Some(apart) = self.apart.take() else {
            return;
        };
        self.show_ask(None);
        let rows = apart.talks.rooms.items(&apart.chat).unwrap_or_default();
        self.items.truncate(apart.from);
        self.items.extend(rows.iter().skip(1).map(item_from));
        if failed {
            self.items.pop_if(|item| matches!(item, Item::Error(_)));
        }
    }

    pub(super) fn asks_on(&self, origin: &str, cx: &App) -> Option<String> {
        let talks = talks(cx)?;
        let mut behind = self.background.iter();
        let apart = match self.conversation == origin {
            true => self.apart.as_ref(),
            false => behind
                .find(|conv| conv.conversation == origin)
                .and_then(|conv| conv.apart.as_ref()),
        };
        if let Some(apart) = apart {
            return Some(apart.chat.clone());
        }
        let runs = talks.rooms.running().iter().any(|chat| chat == origin);
        let mut parallel = self.parallel.iter();
        let errand =
            parallel.any(|p| p.after.is_some() && p.session.read(cx).conversation == origin);
        (runs && !errand).then(|| origin.to_owned())
    }

    fn end_talk(&mut self, worker: &Entity<Session>, cx: &mut Context<Self>) {
        let Some(p) = self.parallel.iter_mut().find(|p| p.session == *worker) else {
            return;
        };
        let w = worker.read(cx);
        let said = w
            .items
            .iter()
            .rposition(|item| matches!(item, Item::User(_)));
        let made = &w.items[said.map_or(0, |at| at + 1)..];
        let reply = made.iter().rev().find_map(|item| match item {
            Item::Assistant(text) => Some(text.clone()),
            _ => None,
        });
        let stopped =
            matches!(made.last(), Some(Item::Notice(text)) if stopped_parts(text).is_some());
        let (chat, title) = (w.conversation.clone(), p.title.clone());
        let ms = p.elapsed(malakt_core::now_ms());
        let result = ThreadResult::of(chat.clone(), title.clone(), p.error.as_ref(), reply, ms);
        let asking = std::mem::take(&mut p.asking);
        p.asking_watch.clear();
        p.delivered = stopped || !asking.is_empty();
        if !p.delivered {
            self.results.push((p.origin.clone(), result.clone()));
        }
        for tx in asking {
            drop(tx.try_send(match stopped {
                true => Err(malakt_words::tell(ASKED_STOPPED).to_owned()),
                false => Ok(ThreadResult {
                    told: true,
                    ..result.clone()
                }),
            }));
        }
        self.name_row(&chat, title, None, cx);
        self.deliver_results(cx);
    }

    fn name_row(
        &mut self,
        chat: &str,
        title: SharedString,
        comment: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(row) = self.chats.iter_mut().find(|row| row.id == chat) {
            row.title = title;
            row.comment = comment.or(row.comment.take());
            self.save_index(cx);
        }
    }

    fn end_errand(&mut self, worker: &Entity<Session>, after: &After, cx: &mut Context<Self>) {
        let Some(ix) = self.parallel.iter().position(|p| p.session == *worker) else {
            return;
        };
        let w = worker.read(cx);
        let chat = w.conversation.clone();
        let last = w.items.iter().rev().find_map(|item| match item {
            Item::Assistant(text) => Some(not_for_me(text)),
            _ => None,
        });
        let error = self.parallel[ix].error.clone();
        let may_pass = matches!(after, After::Comment(call) if !call.named);
        if may_pass && error.is_none() && last == Some(true) {
            let p = self.parallel.remove(ix);
            self.leave_errand(&p.session, cx);
            return;
        }
        let title = self.parallel[ix].title.clone();
        let comment = match after {
            After::Comment(call) => Some(call.task.clone()),
            _ => None,
        };
        self.name_row(&chat, title, comment, cx);
        self.after_notice(after, worker, error.as_ref(), cx);
        self.parallel[ix].delivered = matches!(after, After::Comment(_));
    }

    pub(super) fn leave_errand(&mut self, worker: &Entity<Session>, cx: &mut Context<Self>) {
        let chat = worker.read(cx).conversation.clone();
        if let Some(talks) = talks(cx) {
            talks.rooms.leave(&chat);
        }
        worker.update(cx, |w, cx| {
            w.kill_command();
            w.kill_agents();
            (w.busy, w.room) = (false, None);
            cx.notify();
        });
    }

    pub(super) fn decide_in_room(&mut self, ask: u64, decision: Decision, cx: &App) {
        let Some(talks) = talks(cx) else {
            return;
        };
        let answer = match decision {
            Decision::Allow => talk::Decision::Allow,
            Decision::AllowAlways => talk::Decision::Always,
            Decision::Deny => talk::Decision::Deny,
        };
        drop(talks.rooms.decide(self.room_chat(), ask, answer));
    }
}

#[cfg(test)]
mod tests;
