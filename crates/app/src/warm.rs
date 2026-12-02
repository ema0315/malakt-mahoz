use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

pub const WAIT: Duration = Duration::from_secs(10);

pub const FRESH: Duration = Duration::from_secs(50 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    Ready,
    Late,
}

enum Slot {
    Writing(Vec<async_channel::Sender<Wake>>),
    Written(Instant),
}

#[derive(Default)]
pub struct Warming {
    slots: Mutex<HashMap<u64, Slot>>,
}

pub enum Entry {
    Go,
    Write(Ticket),
    Wait(async_channel::Receiver<Wake>, async_channel::Sender<Wake>),
}

pub struct Ticket {
    warming: Arc<Warming>,
    key: u64,
    started: AtomicBool,
}

pub fn key(url: &str, body: &Value) -> Option<u64> {
    let cached = |part: &str| {
        body.get(part)
            .is_some_and(|v| v.to_string().contains("cache_control"))
    };
    if !cached("tools") && !cached("system") {
        return None;
    }
    let mut hasher = DefaultHasher::new();
    url.hash(&mut hasher);
    for part in ["model", "tools", "system", "output_config"] {
        body.get(part).map(Value::to_string).hash(&mut hasher);
    }
    Some(hasher.finish())
}

impl Warming {
    pub fn enter(self: &Arc<Self>, key: u64) -> Entry {
        self.enter_at(key, Instant::now())
    }

    pub fn enter_at(self: &Arc<Self>, key: u64, now: Instant) -> Entry {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        match slots.get_mut(&key) {
            Some(Slot::Written(at)) if now.saturating_duration_since(*at) < FRESH => {
                *at = now;
                Entry::Go
            }
            Some(Slot::Writing(waiters)) => {
                let (sender, receiver) = async_channel::unbounded();
                waiters.push(sender.clone());
                Entry::Wait(receiver, sender)
            }
            _ => {
                slots.insert(key, Slot::Writing(Vec::new()));
                Entry::Write(Ticket {
                    warming: self.clone(),
                    key,
                    started: AtomicBool::new(false),
                })
            }
        }
    }

    fn settle(&self, key: u64, written: Option<Instant>) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        let before = match written {
            Some(at) => slots.insert(key, Slot::Written(at)),
            None => slots.remove(&key),
        };
        if let Some(Slot::Writing(waiters)) = before {
            for waiter in waiters {
                let _ = waiter.try_send(Wake::Ready);
            }
        }
    }
}

impl Ticket {
    pub fn started(&self) {
        if !self.started.swap(true, Ordering::SeqCst) {
            self.warming.settle(self.key, Some(Instant::now()));
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if !self.started.load(Ordering::SeqCst) {
            self.warming.settle(self.key, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn body(system: &str) -> Value {
        json!({
            "model": "q7xk2mvp",
            "tools": [{"name": "list_tasks", "cache_control": {"type": "ephemeral", "ttl": "1h"}}],
            "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral", "ttl": "1h"}}],
            "messages": [{"role": "user", "content": "日本国民は"}],
        })
    }

    #[test]
    fn the_key_follows_the_cached_prefix_and_not_the_messages() {
        let url = "https://q7xk2mvp.example/v1/messages";
        let first = body("正当に選挙された");
        let mut other_messages = first.clone();
        other_messages["messages"] = json!([{"role": "user", "content": "国会における"}]);
        assert_eq!(key(url, &first), key(url, &other_messages));
        assert_ne!(key(url, &first), key(url, &body("代表者を通じて")));
        assert!(key(url, &first).is_some());
        assert_eq!(
            key(url, &json!({"model": "q7xk2mvp", "messages": []})),
            None
        );
    }

    #[test]
    fn the_first_request_writes_and_the_rest_wait_until_it_starts() {
        let warming = Arc::new(Warming::default());
        let Entry::Write(ticket) = warming.enter(1) else {
            unreachable!()
        };
        let Entry::Wait(receiver, _) = warming.enter(1) else {
            unreachable!()
        };
        assert!(matches!(warming.enter(2), Entry::Write(_)));
        assert!(receiver.try_recv().is_err());
        ticket.started();
        assert_eq!(receiver.try_recv(), Ok(Wake::Ready));
        assert!(matches!(warming.enter(1), Entry::Go));
        drop(ticket);
        assert!(matches!(warming.enter(1), Entry::Go));
    }

    #[test]
    fn a_request_that_ends_before_starting_hands_the_write_to_the_next() {
        let warming = Arc::new(Warming::default());
        let Entry::Write(ticket) = warming.enter(1) else {
            unreachable!()
        };
        let Entry::Wait(receiver, _) = warming.enter(1) else {
            unreachable!()
        };
        drop(ticket);
        assert_eq!(receiver.try_recv(), Ok(Wake::Ready));
        assert!(matches!(warming.enter(1), Entry::Write(_)));
    }

    #[test]
    fn a_prefix_written_long_ago_is_written_again() {
        let warming = Arc::new(Warming::default());
        let Entry::Write(ticket) = warming.enter(1) else {
            unreachable!()
        };
        ticket.started();
        let now = Instant::now();
        assert!(matches!(warming.enter_at(1, now + FRESH / 2), Entry::Go));
        assert!(matches!(warming.enter_at(1, now + FRESH), Entry::Go));
        assert!(matches!(
            warming.enter_at(1, now + FRESH * 2 + Duration::from_secs(1)),
            Entry::Write(_)
        ));
    }
}
