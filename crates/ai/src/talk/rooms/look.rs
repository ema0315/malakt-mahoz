use malakt_core::chats::ThreadOf;
use serde_json::Value;

use super::shown::pending;
use super::{open, Message, Pending, Room, Rooms, NOTES};
use crate::queue::{Said, Wait};
use crate::wire::Turn;

#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub since: Option<i64>,
    pub writing: String,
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

fn since(room: &Room) -> Option<i64> {
    let run = room.run.as_ref()?;
    (!run.stopping || !room.next.is_empty()).then_some(run.since)
}

impl Rooms {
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
            }
        });
        Some(Look {
            since: since(room),
            writing: room.writing.clone(),
            ask,
            scene,
        })
    }
}
