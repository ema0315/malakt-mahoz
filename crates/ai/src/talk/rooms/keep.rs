use malakt_words::{mark, tell};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use malakt_core::chats::{self, Row, ThreadInfo};
use malakt_core::{talks, Store};
use serde_json::Value;

use super::open;

const NOT_READ: &str = mark!("会話を読み込んでいません");

#[derive(Debug, Clone, PartialEq)]
pub enum Listed {
    Row(Row),
    Thread(ThreadInfo),
}

pub trait Keep: Send + Sync + 'static {
    fn chat(&self, id: &str) -> Result<Option<String>, String>;

    fn threads(&self) -> Result<Vec<ThreadInfo>, String>;

    fn save(
        &self,
        id: &str,
        was: Option<&str>,
        chat: &Value,
        listed: Listed,
    ) -> Result<String, String>;

    fn delete(&self, id: &str) -> Result<Vec<ThreadInfo>, String>;
}

impl Listed {
    pub fn put(self, store: &mut Store) -> malakt_core::Result<()> {
        match self {
            Listed::Row(row) => chats::touch(store, row),
            Listed::Thread(thread) => chats::put_thread(store, thread),
        }
    }
}

impl Keep for Mutex<Store> {
    fn chat(&self, id: &str) -> Result<Option<String>, String> {
        let saved = open(self).setting(&chats::key(id));
        saved.map_err(|e| e.to_string())
    }

    fn threads(&self) -> Result<Vec<ThreadInfo>, String> {
        chats::threads(&open(self)).map_err(|e| e.to_string())
    }

    fn save(
        &self,
        id: &str,
        was: Option<&str>,
        chat: &Value,
        listed: Listed,
    ) -> Result<String, String> {
        let mut store = open(self);
        let chat = chat.to_string();
        talks::keep(&mut store, &chats::key(id), was, &chat).map_err(|e| e.to_string())?;
        listed.put(&mut store).map_err(|e| e.to_string())?;
        Ok(chat)
    }

    fn delete(&self, id: &str) -> Result<Vec<ThreadInfo>, String> {
        chats::delete(&mut open(self), id).map_err(|e| e.to_string())
    }
}

enum Write {
    Save(String, Option<String>, String, Box<Listed>),
    Delete(String),
}

#[derive(Default)]
struct Held {
    chats: HashMap<String, Option<String>>,
    threads: Vec<ThreadInfo>,
    writes: VecDeque<Write>,
}

impl Held {
    fn queue(&mut self, id: &str, was: Option<String>, chat: String, listed: Listed) {
        let unwritten = self
            .writes
            .iter()
            .enumerate()
            .rev()
            .take_while(|(_, write)| matches!(write, Write::Save(..)))
            .find(|(_, write)| matches!(write, Write::Save(of, ..) if of == id))
            .filter(|(_, write)| matches!(write, Write::Save(_, _, held, _) if was.as_ref() == Some(held)))
            .map(|(at, _)| at);
        let was = match unwritten.and_then(|at| self.writes.remove(at)) {
            Some(Write::Save(_, before, ..)) => before,
            _ => was,
        };
        let write = Write::Save(id.to_owned(), was, chat, Box::new(listed));
        self.writes.push_back(write);
    }

    fn write(&mut self, store: &mut Store) -> Result<(), String> {
        while let Some(write) = self.writes.front() {
            let done = match write {
                Write::Save(id, was, chat, listed) => {
                    talks::keep(store, &chats::key(id), was.as_deref(), chat)
                        .and_then(|_| listed.clone().put(store))
                }
                Write::Delete(id) => chats::delete(store, id).map(drop),
            };
            done.map_err(|e| e.to_string())?;
            self.writes.pop_front();
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct ScreenStore(Mutex<Held>);

impl ScreenStore {
    pub fn unwritten(&self) -> bool {
        !open(&self.0).writes.is_empty()
    }

    pub fn write(&self, store: &mut Store) -> Result<(), String> {
        open(&self.0).write(store)
    }

    pub fn read(&self, store: &mut Store, ids: &[&str]) -> Result<(), String> {
        let mut held = open(&self.0);
        held.write(store)?;
        let threads = chats::threads(store).map_err(|e| e.to_string())?;
        held.threads = threads;
        for id in ids {
            let saved = store.setting(&chats::key(id)).map_err(|e| e.to_string())?;
            held.chats.insert((*id).to_owned(), saved);
        }
        Ok(())
    }
}

impl Keep for ScreenStore {
    fn chat(&self, id: &str) -> Result<Option<String>, String> {
        let held = open(&self.0);
        held.chats
            .get(id)
            .cloned()
            .ok_or_else(|| tell(NOT_READ).into())
    }

    fn threads(&self) -> Result<Vec<ThreadInfo>, String> {
        Ok(open(&self.0).threads.clone())
    }

    fn save(
        &self,
        id: &str,
        was: Option<&str>,
        chat: &Value,
        listed: Listed,
    ) -> Result<String, String> {
        let mut held = open(&self.0);
        let chat = chat.to_string();
        if let Listed::Thread(thread) = &listed {
            held.threads.retain(|one| one.id != thread.id);
            held.threads.push(thread.clone());
        }
        held.chats.insert(id.to_owned(), Some(chat.clone()));
        held.queue(id, was.map(str::to_owned), chat.clone(), listed);
        Ok(chat)
    }

    fn delete(&self, id: &str) -> Result<Vec<ThreadInfo>, String> {
        let mut held = open(&self.0);
        let threads = std::mem::take(&mut held.threads);
        let (gone, kept) = threads.into_iter().partition(|one| one.of.chat == id);
        held.threads = kept;
        let gone: Vec<ThreadInfo> = gone;
        for one in gone.iter().map(|one| one.id.as_str()).chain([id]) {
            held.chats.insert(one.to_owned(), None);
        }
        held.writes.push_back(Write::Delete(id.to_owned()));
        Ok(gone)
    }
}

#[cfg(test)]
mod tests {
    use malakt_core::chats::ThreadOf;
    use serde_json::json;

    use super::*;

    const CHAT: &str = "q7xk2mvp";
    const THREAD: &str = "t4hz9w";

    fn row() -> Listed {
        Listed::Row(Row {
            id: CHAT.into(),
            title: "吾輩は猫である。".into(),
            ..Row::default()
        })
    }

    fn thread() -> ThreadInfo {
        ThreadInfo {
            id: THREAD.into(),
            of: ThreadOf {
                chat: CHAT.into(),
                at: 0,
                root: None,
            },
            bot: None,
            replies: 1,
            updated: 1,
            failed: false,
        }
    }

    fn saved(store: &Store, id: &str) -> Option<String> {
        store.setting(&chats::key(id)).unwrap()
    }

    #[test]
    fn a_save_is_seen_at_once_and_reaches_the_store_when_the_screen_writes() {
        let mut store = Store::open_in_memory().unwrap();
        let keep = ScreenStore::default();
        keep.read(&mut store, &[CHAT]).unwrap();
        assert_eq!(keep.chat(CHAT), Ok(None));
        let text = keep.save(CHAT, None, &json!({"id": CHAT}), row()).unwrap();
        keep.save(
            THREAD,
            None,
            &json!({"id": THREAD}),
            Listed::Thread(thread()),
        )
        .unwrap();
        assert_eq!(keep.chat(CHAT), Ok(Some(text.clone())));
        assert_eq!(keep.threads(), Ok(vec![thread()]));
        assert_eq!(saved(&store, CHAT), None);
        assert!(keep.unwritten());
        keep.write(&mut store).unwrap();
        assert!(!keep.unwritten());
        assert_eq!(saved(&store, CHAT), Some(text));
        assert_eq!(chats::index(&store).unwrap().chats[0].id, CHAT);
        assert_eq!(chats::threads(&store).unwrap(), [thread()]);
    }

    #[test]
    fn saves_of_a_chat_the_screen_has_not_written_yet_wait_as_one() {
        let mut store = Store::open_in_memory().unwrap();
        let keep = ScreenStore::default();
        let mut was = None;
        for round in 0..3 {
            let chat = json!({"id": CHAT, "sq": round});
            was = Some(keep.save(CHAT, was.as_deref(), &chat, row()).unwrap());
            let thread = Listed::Thread(thread());
            keep.save(THREAD, None, &json!({"id": THREAD}), thread)
                .unwrap();
        }
        let waiting = || open(&keep.0).writes.len();
        assert_eq!(waiting(), 4);
        keep.write(&mut store).unwrap();
        assert_eq!(waiting(), 0);
        assert_eq!(saved(&store, CHAT), was);
    }

    #[test]
    fn reading_brings_what_the_screen_changed_after_the_waiting_saves() {
        let mut store = Store::open_in_memory().unwrap();
        let keep = ScreenStore::default();
        keep.save(CHAT, None, &json!({"id": CHAT}), row()).unwrap();
        keep.write(&mut store).unwrap();
        chats::save(&mut store, CHAT, &json!({"id": CHAT, "sq": 2})).unwrap();
        keep.read(&mut store, &[CHAT]).unwrap();
        assert_eq!(keep.chat(CHAT), Ok(saved(&store, CHAT)));
    }

    #[test]
    fn a_chat_that_was_not_read_is_not_taken_for_a_new_one() {
        assert!(ScreenStore::default().chat(CHAT).is_err());
    }

    #[test]
    fn deleting_a_chat_takes_its_threads_with_it() {
        let mut store = Store::open_in_memory().unwrap();
        let keep = ScreenStore::default();
        keep.save(CHAT, None, &json!({"id": CHAT}), row()).unwrap();
        keep.save(
            THREAD,
            None,
            &json!({"id": THREAD}),
            Listed::Thread(thread()),
        )
        .unwrap();
        assert_eq!(keep.delete(CHAT), Ok(vec![thread()]));
        assert_eq!(keep.chat(THREAD), Ok(None));
        keep.write(&mut store).unwrap();
        assert_eq!((saved(&store, CHAT), saved(&store, THREAD)), (None, None));
        assert!(chats::index(&store).unwrap().chats.is_empty());
    }
}
