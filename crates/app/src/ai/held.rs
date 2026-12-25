use malakt_core::talks;

use super::*;

impl Session {
    pub(super) fn only_views(&mut self, cx: &mut Context<Self>) -> bool {
        let views = self.db.read(cx).only_views();
        if views {
            self.error = Some(malakt_core::held::REFUSED.into());
            cx.notify();
        }
        views
    }

    fn know(&self, key: &str, text: Option<String>, cx: &mut Context<Self>) {
        self.db.update(cx, |db, _| {
            match text.filter(|_| db.at_phone()) {
                Some(text) => db.talks.insert(key.to_owned(), text),
                None => db.talks.remove(key),
            };
        });
    }

    fn index_text(&self) -> Result<String, String> {
        let index = chats::Index {
            current: None,
            chats: self.chats.iter().map(chats::Row::from).collect(),
        };
        serde_json::to_string(&index).map_err(|e| e.to_string())
    }

    pub(super) fn know_lists(&mut self, cx: &mut Context<Self>) {
        if !self.db.read(cx).at_phone() {
            return;
        }
        let threads = serde_json::to_string(&self.threads).map_err(|e| e.to_string());
        for (key, text) in [(chats::INDEX, self.index_text()), (chats::THREADS, threads)] {
            match text {
                Ok(text) => self.know(key, Some(text), cx),
                Err(why) => {
                    self.error = Some(format!("会話の一覧を読めませんでした: {why}").into())
                }
            }
        }
    }

    pub(super) fn know_talks(&mut self, cx: &mut Context<Self>) {
        self.know_lists(cx);
        let id = self.conversation.clone();
        if let Err(e) = self.read_talk(&id, cx) {
            self.error = Some(format!("会話を読めませんでした: {e}").into());
        }
    }

    pub(super) fn read_talk(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> malakt_core::Result<Option<String>> {
        let key = chat_key(id);
        let text = self.db.read(cx).store.setting(&key)?;
        if self.db.read(cx).at_phone() {
            self.know(&key, text.clone(), cx);
        }
        Ok(text)
    }

    fn keep_talk(&mut self, key: &str, mine: &str, cx: &mut Context<Self>) -> Option<String> {
        let known = self.db.read(cx).talks.get(key).cloned();
        let mut kept = None;
        self.keep(cx, |store| {
            let was = match known {
                Some(known) => Some(known),
                None => store.setting(key)?,
            };
            kept = Some(talks::keep(store, key, was.as_deref(), mine)?);
            Ok(())
        });
        kept
    }

    pub(super) fn save_talk(&mut self, id: &str, json: &str, cx: &mut Context<Self>) -> bool {
        let key = chat_key(id);
        if !self.db.read(cx).at_phone() {
            return self.save_setting(&key, json, cx);
        }
        let kept = self.keep_talk(&key, json, cx).is_some();
        if kept {
            self.know(&key, Some(json.to_owned()), cx);
        }
        kept
    }

    pub(super) fn save_index_at_phone(
        &mut self,
        index: &chats::Index,
        cx: &mut Context<Self>,
    ) -> bool {
        let saved = serde_json::to_string(index).map_err(|e| e.to_string());
        let Some(kept) = saved
            .ok()
            .and_then(|mine| self.keep_talk(chats::INDEX, &mine, cx))
        else {
            return false;
        };
        let current = index.current.clone();
        if let Ok(all) = serde_json::from_str::<chats::Index>(&kept) {
            if all.current != current {
                let open = chats::Index {
                    current,
                    chats: all.chats.clone(),
                };
                if !self.keep(cx, |store| chats::save_index(store, &open)) {
                    return false;
                }
            }
            self.chats = all.chats.into_iter().map(ChatInfo::from).collect();
        }
        self.know_lists(cx);
        true
    }

    pub(super) fn save_threads_at_phone(
        &mut self,
        threads: &[ThreadInfo],
        cx: &mut Context<Self>,
    ) -> bool {
        let mine = serde_json::to_string(threads).map_err(|e| e.to_string());
        let Some(kept) = mine
            .ok()
            .and_then(|mine| self.keep_talk(chats::THREADS, &mine, cx))
        else {
            return false;
        };
        self.threads = serde_json::from_str(&kept).unwrap_or_else(|_| threads.to_vec());
        self.know_lists(cx);
        true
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
                self.error = Some(format!("会話の一覧を読めませんでした: {why}").into());
            }
        }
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
        let known = self.db.read(cx).talks.get(&chat_key(&id)).cloned();
        let now = match self.read_talk(&id, cx) {
            Ok(now) => now,
            Err(why) => {
                self.error = Some(format!("会話を読めませんでした: {why}").into());
                return false;
            }
        };
        if now == known {
            return false;
        }
        let chat = match now.as_deref().map(serde_json::from_str::<Value>) {
            Some(Ok(chat)) => Some(chat),
            Some(Err(why)) => {
                self.error = Some(format!("会話を読めませんでした: {why}").into());
                return false;
            }
            None => None,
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
