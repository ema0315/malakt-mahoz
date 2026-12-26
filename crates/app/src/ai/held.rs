use malakt_core::{talks, Store};
use malakt_words::say;

use super::*;

impl Session {
    pub(super) fn only_views(&mut self, cx: &mut Context<Self>) -> bool {
        let views = self.db.read(cx).only_views();
        if views {
            self.error = Some(malakt_words::tell(malakt_core::held::REFUSED).into());
            cx.notify();
        }
        views
    }

    pub(super) fn know_lists(&mut self, cx: &mut Context<Self>) {
        let rows = self.chats.iter().map(chats::Row::from).collect();
        let threads = &self.threads;
        let known = self
            .db
            .update(cx, |db, _| db.talks.know_lists(&db.store, rows, threads));
        if let Err(why) = known {
            self.error = Some(say!("会話の一覧を読めませんでした: {why}", why).into());
        }
    }

    pub(super) fn know_talks(&mut self, cx: &mut Context<Self>) {
        self.know_lists(cx);
        let id = self.conversation.clone();
        if let Err(e) = self.read_talk(&id, cx) {
            self.error = Some(say!("会話を読めませんでした: {e}", e).into());
        }
    }

    pub(super) fn read_talk(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> malakt_core::Result<Option<String>> {
        self.db.update(cx, |db, _| db.talks.read(&db.store, id))
    }

    fn keep_talk<T>(
        &mut self,
        cx: &mut Context<Self>,
        save: impl FnOnce(&mut talks::Known, &mut Store) -> malakt_core::Result<T>,
    ) -> Option<T> {
        let saved = self
            .db
            .update(cx, |db, _| save(&mut db.talks, &mut db.store));
        let mut kept = None;
        self.keep(cx, |_| {
            kept = Some(saved?);
            Ok(())
        });
        kept
    }

    pub(super) fn save_talk(&mut self, id: &str, json: &str, cx: &mut Context<Self>) -> bool {
        self.keep_talk(cx, |known, store| known.save(store, id, json))
            .is_some()
    }

    pub(super) fn save_index_at_phone(
        &mut self,
        index: &chats::Index,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(all) = self.keep_talk(cx, |known, store| known.save_index(store, index)) else {
            return false;
        };
        self.chats = all.into_iter().map(ChatInfo::from).collect();
        self.know_lists(cx);
        true
    }

    pub(super) fn save_threads_at_phone(
        &mut self,
        threads: &[ThreadInfo],
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(all) = self.keep_talk(cx, |known, store| known.save_threads(store, threads))
        else {
            return false;
        };
        self.threads = all;
        self.know_lists(cx);
        true
    }

    fn seat_open_threads(&mut self, cx: &mut Context<Self>) {
        let guests = self.guests.iter().map(|guest| &guest.session);
        let parallel = self.parallel.iter().map(|one| &one.session);
        let open: Vec<Entity<Session>> = guests.chain(parallel).cloned().collect();
        for session in open {
            let one = session.read(cx);
            let Some(shown) = &one.thread else {
                continue;
            };
            let listed = self.threads.iter().find(|t| t.id == one.conversation);
            let of = match listed.filter(|t| t.of.root.is_some()) {
                Some(listed) => listed.of.clone(),
                None => self.seated(shown, cx),
            };
            if *shown != of || shown.root != of.root {
                session.update(cx, |one, cx| {
                    one.thread = Some(of);
                    cx.notify();
                });
            }
        }
    }

    pub(super) fn follow_phone_talks(&mut self, cx: &mut Context<Self>) {
        let outside = self.db.read(cx).outside;
        let seen = std::mem::replace(&mut self.outside_seen, outside);
        if seen == outside || self.is_mirror() || !self.db.read(cx).at_phone() {
            return;
        }
        let store = &self.db.read(cx).store;
        let lists = chats::index(store).and_then(|index| Ok((index, chats::threads(store)?)));
        match lists {
            Ok((index, threads)) => {
                self.chats = index.chats.into_iter().map(ChatInfo::from).collect();
                self.threads = threads;
                self.know_lists(cx);
            }
            Err(why) => {
                self.error = Some(say!("会話の一覧を読めませんでした: {why}", why).into());
            }
        }
        self.seat_open_threads(cx);
        self.read_again(cx);
        let guests: Vec<Entity<Session>> = self.guests.iter().map(|g| g.session.clone()).collect();
        for guest in guests {
            let mark = guest.update(cx, |g, cx| g.read_again(cx).then(|| g.chat_mark()));
            let at = self.guests.iter().position(|g| g.session == guest);
            if let Some((mark, at)) = mark.zip(at) {
                self.guests[at].saved = mark;
            }
        }
        let parallel: Vec<Entity<Session>> = self
            .parallel
            .iter()
            .filter(|p| p.done)
            .map(|p| p.session.clone())
            .collect();
        for session in parallel {
            session.update(cx, |s, cx| s.read_again(cx));
        }
        cx.notify();
    }

    pub(super) fn read_again(&mut self, cx: &mut Context<Self>) -> bool {
        if self.conv_live()
            || self.pending.is_some()
            || self.unsaved
            || !self.db.read(cx).at_phone()
        {
            return false;
        }
        let id = self.conversation.clone();
        let read = self
            .db
            .update(cx, |db, _| db.talks.read_changed(&db.store, &id));
        let chat = match read {
            Ok(Some(chat)) => chat,
            Ok(None) => return false,
            Err(why) => {
                self.error = Some(say!("会話を読めませんでした: {why}", why).into());
                return false;
            }
        };
        let task = self.chat_task.clone();
        let composer = (
            std::mem::take(&mut self.attached),
            std::mem::take(&mut self.attached_workspaces),
            std::mem::take(&mut self.attached_comments),
            std::mem::take(&mut self.files),
        );
        let error = self.error.take();
        let allowed = std::mem::take(&mut self.allowed);
        let reaction_wait = self.reaction_wait.take();
        self.reset_chat();
        if let Some(chat) = chat {
            self.load_chat(&chat);
            self.settle();
            self.conversation = id;
            self.chat_task = task;
            self.allowed = allowed;
            self.reaction_wait = reaction_wait;
        }
        (
            self.attached,
            self.attached_workspaces,
            self.attached_comments,
            self.files,
        ) = composer;
        self.error = error;
        self.saved_chat = self.chat_mark();
        cx.notify();
        true
    }
}
