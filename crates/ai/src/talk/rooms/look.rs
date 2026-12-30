use malakt_core::chats::ThreadOf;
use serde_json::Value;

use std::sync::atomic::Ordering;

use super::shown::pending;
use super::{open, Message, Pending, Room, Rooms, NOTES};
use crate::queue::{Said, Wait};
use crate::wire::Turn;

#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub rests: bool,
    pub since: Option<i64>,
    pub awaiting: bool,
    pub writing: String,
    pub title: Option<String>,
    pub ask: Option<Asks>,
    pub scene: Option<Scene>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Asks {
    pub what: Pending,
    pub from_parallel: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub drawn: u64,
    pub items: Vec<Value>,
    pub turns: Vec<Turn>,
    pub squeezed: usize,
    pub context: Option<(u64, Vec<u64>)>,
    pub notes: Vec<Value>,
    pub waits: Vec<Waits>,
    pub rewritten: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Waits {
    pub said: Said<Message>,
    pub first: usize,
    pub last: usize,
    pub wait: Wait,
    pub branch: Option<Branch>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Branch {
    pub chat: String,
    pub thread: Option<ThreadOf>,
}

pub(super) fn since(room: &Room) -> Option<i64> {
    let run = room.run.as_ref()?;
    (!run.stopping || !room.next.is_empty()).then_some(run.since)
}

impl Room {
    pub(super) fn rests(&self) -> bool {
        self.run.is_none() && self.next.is_empty() && self.queue.waits() == 0
    }
}

impl Rooms {
    pub fn working(&self, asks: &dyn Fn(&str) -> bool, routes: &dyn Fn(&str) -> usize) -> bool {
        let rooms = open(&self.0.rooms);
        if self.0.telling.load(Ordering::SeqCst) > 0 {
            return true;
        }
        let open_ask = |room: &&Room| room.ask.as_ref().is_some_and(|ask| ask.answer.is_none());
        let asking: Vec<&str> = rooms
            .values()
            .filter(open_ask)
            .filter_map(|room| room.ask.as_ref()?.by.as_deref())
            .collect();
        rooms.iter().any(|(chat, room)| {
            let thinks = room.run.as_ref().is_some_and(|run| {
                let behind = run.behind.as_ref().and_then(|screen| rooms.get(screen));
                let waits = run.awaiting
                    || open_ask(&room)
                    || asking.contains(&chat.as_str())
                    || behind.as_ref().is_some_and(open_ask);
                run.stop.listens() || !waits && !asks(chat)
            });
            let routing = room.queue.waiting();
            let routing = routing.filter(|(_, wait)| *wait == Wait::Routing).count();
            thinks || routing > routes(chat)
        })
    }
    pub fn origin(&self, chat: &str) -> Option<String> {
        let rooms = open(&self.0.rooms);
        let (origin, _) = rooms.get(chat)?.branch.as_ref()?;
        Some(origin.clone())
    }

    pub fn look(&self, chat: &str, drawn: Option<u64>) -> Option<Look> {
        let rooms = open(&self.0.rooms);
        let room = rooms.get(chat)?;
        let ask = pending(room).map(|what| Asks {
            what,
            from_parallel: room.ask.as_ref().is_some_and(|ask| ask.by.is_some()),
        });
        let scene = (drawn != Some(room.drawn)).then(|| {
            let waits = room.queue.waiting().filter_map(|(said, wait)| {
                let (first, last) = *room.shown.get(&said.id)?;
                let branch = room.branches.get(&said.id).map(|own| Branch {
                    chat: own.clone(),
                    thread: rooms.get(own).and_then(|room| room.thread.clone()),
                });
                Some(Waits {
                    said: said.clone(),
                    first,
                    last,
                    wait,
                    branch,
                })
            });
            let notes = room.rest.get(NOTES).and_then(Value::as_array);
            Scene {
                drawn: room.drawn,
                items: room.items.clone(),
                turns: room.turns.clone(),
                squeezed: room.squeezed,
                context: room.context.clone(),
                notes: notes.cloned().unwrap_or_default(),
                waits: waits.collect(),
                rewritten: !room.edits.is_empty(),
            }
        });
        Some(Look {
            rests: room.rests(),
            since: since(room),
            awaiting: room.run.as_ref().is_some_and(|run| run.awaiting),
            writing: room.writing.clone(),
            title: room.title.clone(),
            ask,
            scene,
        })
    }
}
