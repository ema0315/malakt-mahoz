use std::collections::{HashMap, HashSet};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::chats::{self, ThreadInfo, ThreadOf, THREADS};
use crate::handover::{set, setting};
use crate::Result;

const USER: &str = "user";
const ASSISTANT: &str = "assistant";
const FILES: &str = "files";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Root {
    by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Said<'a> {
    pub kind: &'a str,
    pub at: Option<i64>,
    pub text: &'a str,
}

impl<'a> Said<'a> {
    pub fn of(item: &'a Value) -> Self {
        Self {
            kind: item["k"].as_str().unwrap_or_default(),
            at: item["at"].as_i64(),
            text: item["t"].as_str().unwrap_or_default(),
        }
    }
}

fn hash(text: &str) -> String {
    let hash = Sha256::digest(text);
    hash[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sent_at(said: &[Said], user: usize) -> Option<i64> {
    let carried = said[..user].iter().rev();
    let carried = carried.take_while(|one| matches!(one.kind, FILES | "refs"));
    said[user]
        .at
        .or_else(|| carried.filter_map(|one| one.at).next())
}

impl Root {
    pub fn find(said: &[Said], at: usize) -> Option<Self> {
        let one = said.get(at)?;
        let user = match one.kind {
            FILES => {
                return Some(Self {
                    by: FILES.to_owned(),
                    at: Some(one.at?),
                    text: None,
                })
            }
            USER => Some(at),
            ASSISTANT => said[..at].iter().rposition(|one| one.kind == USER),
            _ => return None,
        };
        let sent = user.and_then(|user| sent_at(said, user));
        let known = one.kind == USER && sent.is_some();
        Some(Self {
            by: one.kind.to_owned(),
            at: sent,
            text: (!known).then(|| hash(one.text)),
        })
    }

    fn seat(&self, said: &[Said], at: usize) -> Option<usize> {
        let is = |at: usize| Self::find(said, at).as_ref() == Some(self);
        if is(at) {
            return Some(at);
        }
        let near = |all: Vec<usize>| all.into_iter().min_by_key(|one| one.abs_diff(at));
        let own = (0..said.len()).filter(|one| said[*one].kind == self.by);
        let own: Vec<usize> = own.collect();
        near(own.iter().copied().filter(|one| is(*one)).collect()).or_else(|| {
            let text = self.text.as_ref()?;
            let same = own.into_iter().filter(|one| hash(said[*one].text) == *text);
            near(same.collect())
        })
    }
}

fn all_said(items: &[Value]) -> Vec<Said<'_>> {
    items.iter().map(Said::of).collect()
}

pub fn seat_keys(items: &[Value]) -> Vec<String> {
    let said = all_said(items);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let key = |at: usize| {
        let mut key = json!(Root::find(&said, at)?);
        let same = seen.entry(key.to_string()).or_default();
        if *same > 0 {
            key["n"] = json!(same);
        }
        *same += 1;
        Some(key.to_string())
    };
    (0..said.len())
        .map(key)
        .map(Option::unwrap_or_default)
        .collect()
}

pub fn seat_now(items: &[Value], at: usize, seat: &str) -> Option<usize> {
    if seat.is_empty() {
        return Some(at);
    }
    let same = seat_keys(items).iter().position(|key| key == seat);
    same.or_else(|| {
        let root: Root = serde_json::from_str(seat).ok()?;
        root.seat(&all_said(items), at)
    })
}

impl ThreadOf {
    #[must_use]
    pub fn opened(chat: &str, at: usize, seat: &str, items: &[Value]) -> Self {
        let mut of = Self::new(chat, seat_now(items, at, seat).unwrap_or(at));
        of.root = serde_json::from_str(seat).ok();
        of.seated_in(items)
    }

    pub fn new(chat: &str, at: usize) -> Self {
        Self {
            chat: chat.to_owned(),
            at,
            root: None,
        }
    }

    #[must_use]
    pub fn seated(mut self, said: &[Said]) -> Self {
        match &self.root {
            Some(root) => self.at = root.seat(said, self.at).unwrap_or(self.at),
            None => self.root = Root::find(said, self.at),
        }
        self
    }

    #[must_use]
    pub fn seated_in(self, items: &[Value]) -> Self {
        self.seated(&all_said(items))
    }
}

pub(crate) fn seat(
    conn: &Connection,
    touched: &HashSet<String>,
    before: Option<&str>,
) -> Result<()> {
    let Some(text) = setting(conn, THREADS)? else {
        return Ok(());
    };
    let before: Vec<Value> = serde_json::from_str(before.unwrap_or("[]"))?;
    let mut threads: Vec<Value> = serde_json::from_str(&text)?;
    let mut known: HashMap<String, Option<Value>> = HashMap::new();
    let mut moved = false;
    for thread in &mut threads {
        let Ok(info) = serde_json::from_value::<ThreadInfo>(thread.clone()) else {
            continue;
        };
        let chat = info.of.chat.clone();
        if !touched.contains(&chat) && before.contains(thread) {
            continue;
        }
        if !known.contains_key(&chat) {
            let saved = setting(conn, &chats::key(&chat))?;
            let saved = saved.map(|text| serde_json::from_str(&text)).transpose()?;
            known.insert(chat.clone(), saved);
        }
        let Some(items) = known[&chat]
            .as_ref()
            .and_then(|saved| saved["items"].as_array())
        else {
            continue;
        };
        let of = serde_json::to_value(info.of.seated_in(items))?;
        if thread["of"] != of {
            thread["of"] = of;
            moved = true;
        }
    }
    if moved {
        set(conn, THREADS, &serde_json::to_string(&threads)?)?;
    }
    Ok(())
}

pub(crate) fn mark(conn: &Connection, touched: &HashSet<String>) -> Result<Option<String>> {
    if !touched.is_empty() {
        let now = setting(conn, THREADS)?;
        seat(conn, touched, now.as_deref())?;
    }
    Ok(setting(conn, THREADS)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(asked: &[(i64, &str)]) -> Vec<Value> {
        let both = |(at, reply): &(i64, &str)| {
            [
                json!({"k": "user", "t": "q7xk2mvp", "at": at}),
                json!({"k": "assistant", "t": reply}),
            ]
        };
        asked.iter().flat_map(both).collect()
    }

    fn moved(at: usize, was: &[Value], now: &[Value]) -> usize {
        ThreadOf::new("k92cvb", at).seated_in(was).seated_in(now).at
    }

    #[test]
    fn a_thread_finds_its_message_after_others_were_put_before_it() {
        let was = rows(&[(1, "h3nd8w"), (3, "m5zx82")]);
        let now = rows(&[(1, "h3nd8w"), (2, "m5zx82"), (3, "m5zx82")]);
        assert_eq!(moved(2, &was, &now), 4);
        assert_eq!(moved(3, &was, &now), 5);
        assert_eq!(moved(1, &was, &now), 1);
    }

    fn now_at(was: &[Value], at: usize, now: &[Value]) -> Option<usize> {
        seat_now(now, at, &seat_keys(was)[at])
    }

    #[test]
    fn a_message_on_the_screen_is_found_after_others_were_put_before_it() {
        let was = rows(&[(1, "h3nd8w"), (3, "m5zx82")]);
        let now = rows(&[(1, "h3nd8w"), (2, "m5zx82"), (3, "m5zx82")]);
        assert_eq!(now_at(&was, 1, &now), Some(1));
        assert_eq!(now_at(&was, 2, &now), Some(4));
        assert_eq!(now_at(&was, 3, &now), Some(5));
        assert_eq!(now_at(&now, 2, &was), None);
        assert_eq!(seat_now(&now, 2, ""), Some(2));
    }

    #[test]
    fn equal_replies_to_one_message_are_told_apart() {
        let reply = || json!({"k": "assistant", "t": "h3nd8w"});
        let mut was = rows(&[(3, "h3nd8w")]);
        was.push(reply());
        let mut now = rows(&[(1, "m5zx82"), (3, "h3nd8w")]);
        now.push(reply());
        assert_eq!(now_at(&was, 1, &now), Some(3));
        assert_eq!(now_at(&was, 2, &now), Some(4));
    }

    #[test]
    fn a_sent_file_is_found_after_others_were_put_before_it() {
        let files = |at: i64| json!({"k": "files", "f": [], "at": at});
        assert_eq!(now_at(&[files(5)], 0, &[files(2), files(5)]), Some(1));
    }

    #[test]
    fn a_rewritten_message_sent_with_a_file_is_still_found() {
        let sent = |text: &str| {
            [
                json!({"k": "files", "f": [], "at": 5}),
                json!({"k": "user", "t": text}),
            ]
        };
        let mut now = rows(&[(2, "h3nd8w")]);
        now.extend(sent("n4rj9w"));
        assert_eq!(moved(1, &sent("b3xv7t"), &now), 3);
    }

    #[test]
    fn a_thread_stays_where_it_was_until_its_message_arrives() {
        let was = rows(&[(1, "h3nd8w"), (3, "m5zx82")]);
        let of = ThreadOf::new("k92cvb", 2).seated_in(&was);
        let of = of.seated_in(&rows(&[(1, "h3nd8w")]));
        assert_eq!(of.at, 2);
        let of = of.seated_in(&rows(&[(1, "h3nd8w"), (2, "b3xv7t"), (3, "m5zx82")]));
        assert_eq!(of.at, 4);
    }

    #[test]
    fn a_reply_is_found_after_a_message_was_put_before_it() {
        let was = rows(&[(1, "h3nd8w")]);
        let now = rows(&[(1, "m5zx82"), (2, "h3nd8w")]);
        assert_eq!(moved(1, &was, &now), 3);
    }
}
