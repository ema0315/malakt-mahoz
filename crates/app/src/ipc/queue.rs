use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use async_channel::{Receiver, Sender, TrySendError};
use serde_json::{Map, Value};

use super::wire::Msg;

pub const MAX_EVENTS: usize = 64 * 1024 * 1024;
pub const MAX_STATES_OF_A_KEY: usize = 8;
const JOIN_WITHIN: usize = 64;

#[derive(Default)]
struct Waiting {
    msgs: VecDeque<(Msg, usize)>,
    stale: HashSet<String>,
    bytes: usize,
    events: usize,
}

#[derive(Clone)]
pub struct Queue {
    waiting: Arc<Mutex<Waiting>>,
    wake: Sender<()>,
}

pub struct Queued {
    waiting: Arc<Mutex<Waiting>>,
    wake: Receiver<()>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closed;

pub fn queue() -> (Queue, Queued) {
    let waiting = Arc::new(Mutex::new(Waiting::default()));
    let (tx, rx) = async_channel::bounded(1);
    (
        Queue {
            waiting: waiting.clone(),
            wake: tx,
        },
        Queued { waiting, wake: rx },
    )
}

fn lock(waiting: &Mutex<Waiting>) -> MutexGuard<'_, Waiting> {
    waiting.lock().unwrap_or_else(|held| held.into_inner())
}

impl Queue {
    pub fn push(&self, msg: Msg) -> bool {
        if self.wake.is_closed() {
            return false;
        }
        lock(&self.waiting).push(msg);
        !matches!(self.wake.try_send(()), Err(TrySendError::Closed(())))
    }

    pub fn is_closed(&self) -> bool {
        self.wake.is_closed()
    }

    pub fn waiting_bytes(&self) -> usize {
        lock(&self.waiting).bytes
    }
}

impl Queued {
    pub fn try_recv(&self) -> Result<Msg, Closed> {
        lock(&self.waiting).pop().ok_or(Closed)
    }

    pub async fn recv(&self) -> Result<Msg, Closed> {
        loop {
            if let Ok(msg) = self.try_recv() {
                return Ok(msg);
            }
            if self.wake.recv().await.is_err() {
                return self.try_recv();
            }
        }
    }

    pub fn recv_blocking(&self) -> Result<Msg, Closed> {
        loop {
            if let Ok(msg) = self.try_recv() {
                return Ok(msg);
            }
            if self.wake.recv_blocking().is_err() {
                return self.try_recv();
            }
        }
    }
}

impl Waiting {
    fn pop(&mut self) -> Option<Msg> {
        let (msg, weight) = self.msgs.pop_front()?;
        self.bytes -= weight;
        match &msg {
            Msg::Event { .. } if sheddable(&msg).is_some() => self.events -= weight,
            Msg::Stale { key } => {
                self.stale.remove(key);
            }
            _ => {}
        }
        Some(msg)
    }

    fn push(&mut self, mut msg: Msg) {
        if sheddable(&msg).is_some_and(|key| self.stale.contains(key)) {
            return;
        }
        if let Msg::State { key, fields } = &mut msg {
            if self.join(key, fields) {
                return;
            }
        }
        let weight = weigh_msg(&msg);
        let mut over = false;
        match &msg {
            Msg::Event { .. } if sheddable(&msg).is_some() => {
                self.events += weight;
                over = self.events > MAX_EVENTS;
            }
            Msg::State { key, .. } => {
                over = self
                    .msgs
                    .iter()
                    .filter(|(m, _)| matches!(m, Msg::State { key: k, .. } if k == key))
                    .count()
                    >= MAX_STATES_OF_A_KEY;
            }
            _ => {}
        }
        self.bytes += weight;
        self.msgs.push_back((msg, weight));
        if over {
            self.shed();
        }
    }

    fn join(&mut self, key: &str, fields: &mut Map<String, Value>) -> bool {
        for (msg, weight) in self.msgs.iter_mut().rev().take(JOIN_WITHIN) {
            match msg {
                Msg::State {
                    key: k,
                    fields: into,
                } if k == key => {
                    if !fields.iter().all(|(name, new)| fits(into.get(name), new)) {
                        return false;
                    }
                    for (name, new) in std::mem::take(fields) {
                        join_field(into, name, new);
                    }
                    let now = weigh_fields(into);
                    self.bytes = self.bytes - *weight + now;
                    *weight = now;
                    return true;
                }
                Msg::State { .. } => {}
                Msg::Event { key: k, .. } if k != key => {}
                _ => return false,
            }
        }
        false
    }

    fn shed(&mut self) {
        let mut dropped: Vec<String> = Vec::new();
        let mut bytes = 0;
        let stale = &mut self.stale;
        self.msgs.retain(|(msg, weight)| match sheddable(msg) {
            Some(key) => {
                if stale.insert(key.to_owned()) {
                    dropped.push(key.to_owned());
                }
                false
            }
            None => {
                bytes += weight;
                true
            }
        });
        self.bytes = bytes;
        self.events = 0;
        for key in dropped {
            self.msgs.push_back((Msg::Stale { key }, 0));
        }
    }
}

fn sheddable(msg: &Msg) -> Option<&str> {
    match msg {
        Msg::State { key, .. } => Some(key),
        Msg::Event { key, event } => ["shell", "b", "resize", "check", "dump"]
            .iter()
            .any(|name| event.get(name).is_some())
            .then_some(key),
        _ => None,
    }
}

struct Splice<'a> {
    was: u64,
    at: u64,
    tail: &'a Vec<Value>,
}

fn splice(value: &Value) -> Option<Splice<'_>> {
    Some(Splice {
        was: value.get("was")?.as_u64()?,
        at: value.get("at")?.as_u64()?,
        tail: value.get("tail")?.as_array()?,
    })
}

fn fits(before: Option<&Value>, new: &Value) -> bool {
    let (Some(before), Some(new)) = (before, splice(new)) else {
        return true;
    };
    match before {
        Value::Array(all) => all.len() as u64 == new.was && new.at <= new.was,
        _ => splice(before).is_some_and(|old| old.at + old.tail.len() as u64 == new.was),
    }
}

fn join_field(into: &mut Map<String, Value>, name: String, mut new: Value) {
    let Some((at, tail)) = splice(&new).map(|s| (s.at as usize, s.tail.len())) else {
        into.insert(name, new);
        return;
    };
    let Some(before) = into.get_mut(&name) else {
        into.insert(name, new);
        return;
    };
    let Some(Value::Array(mut added)) = new.get_mut("tail").map(Value::take) else {
        return;
    };
    debug_assert_eq!(added.len(), tail);
    if let Value::Array(all) = before {
        all.truncate(at);
        all.append(&mut added);
        return;
    }
    let old_at = before.get("at").and_then(Value::as_u64).unwrap_or(0) as usize;
    if let Some(Value::Array(kept)) = before.get_mut("tail") {
        if at >= old_at {
            kept.truncate(at - old_at);
            kept.append(&mut added);
        } else {
            *kept = added;
            before["at"] = at.into();
        }
    }
}

fn weigh(value: &Value) -> usize {
    match value {
        Value::String(text) => text.len() + 2,
        Value::Array(all) => all.iter().map(weigh).sum::<usize>() + all.len() + 2,
        Value::Object(fields) => weigh_fields(fields),
        _ => 8,
    }
}

fn weigh_fields(fields: &Map<String, Value>) -> usize {
    fields
        .iter()
        .map(|(name, value)| name.len() + 4 + weigh(value))
        .sum::<usize>()
        + 2
}

fn weigh_msg(msg: &Msg) -> usize {
    match msg {
        Msg::State { fields, .. } => weigh_fields(fields),
        Msg::Event { event, .. } => weigh(event),
        Msg::Call { cmd, .. } => weigh(cmd),
        Msg::Window(value) | Msg::Ask(value) => weigh(value),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(key: &str, items: Value) -> Msg {
        let mut fields = Map::new();
        fields.insert("items".into(), items);
        Msg::State {
            key: key.into(),
            fields,
        }
    }

    fn taken(from: &Queued) -> Vec<Msg> {
        std::iter::from_fn(|| from.try_recv().ok()).collect()
    }

    #[test]
    fn changes_waiting_for_one_key_become_one_message() {
        let (to, from) = queue();
        to.push(state("q7xk", json!(["a", "b"])));
        to.push(state("m2vp", json!(["c"])));
        to.push(state(
            "q7xk",
            json!({"was": 2, "at": 1, "tail": ["d", "e"]}),
        ));
        assert_eq!(
            taken(&from),
            [
                state("q7xk", json!(["a", "d", "e"])),
                state("m2vp", json!(["c"]))
            ]
        );
        to.push(state("q7xk", json!({"was": 3, "at": 3, "tail": ["f"]})));
        to.push(state("q7xk", json!({"was": 4, "at": 4, "tail": ["g"]})));
        to.push(state("q7xk", json!({"was": 5, "at": 2, "tail": ["h"]})));
        assert_eq!(
            taken(&from),
            [state("q7xk", json!({"was": 3, "at": 2, "tail": ["h"]}))]
        );
    }

    #[test]
    fn a_reader_that_stands_still_holds_no_more_than_the_limits() {
        let (to, from) = queue();
        let long = "a".repeat(1024 * 1024);
        for n in 0..1000 {
            to.push(state("q7xk", json!({"was": n, "at": n, "tail": [long]})));
            to.push(Msg::Event {
                key: "q7xk".into(),
                event: json!({"shell": long}),
            });
            assert!(to.waiting_bytes() <= MAX_STATES_OF_A_KEY * 3 * 1024 * 1024);
        }
        assert_eq!(taken(&from), [Msg::Stale { key: "q7xk".into() }]);
        assert_eq!(to.waiting_bytes(), 0);
    }

    #[test]
    fn operations_are_kept_when_the_state_is_dropped() {
        let (to, from) = queue();
        let call = Msg::Call {
            key: "q7xk".into(),
            cmd: json!("m2vp"),
        };
        to.push(call.clone());
        to.push(Msg::Event {
            key: "q7xk".into(),
            event: json!({"b": "a".repeat(MAX_EVENTS)}),
        });
        assert_eq!(taken(&from), [call, Msg::Stale { key: "q7xk".into() }]);
    }

    #[test]
    fn a_whole_state_over_the_limit_still_arrives() {
        let (to, from) = queue();
        let whole = state("q7xk", json!(["a".repeat(MAX_EVENTS)]));
        to.push(whole.clone());
        assert_eq!(taken(&from), [whole]);
    }

    #[test]
    fn a_reader_hears_that_every_sender_left_after_the_rest() {
        let (to, from) = queue();
        to.push(Msg::Ready);
        drop(to);
        assert_eq!(from.recv_blocking(), Ok(Msg::Ready));
        assert_eq!(from.recv_blocking(), Err(Closed));
    }
}
