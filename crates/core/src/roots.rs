use std::collections::{HashMap, HashSet};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::chats::{self, ThreadInfo, ThreadOf, THREADS};
use crate::handover::{set, setting};
use crate::Result;

const USER: &str = "user";
const ASSISTANT: &str = "assistant";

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
    let carried = carried.take_while(|one| matches!(one.kind, "files" | "refs"));
    said[user]
        .at
        .or_else(|| carried.filter_map(|one| one.at).next())
}

impl Root {
    pub fn find(said: &[Said], at: usize) -> Option<Self> {
        let one = said.get(at)?;
        let user = match one.kind {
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

impl ThreadOf {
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
        let said: Vec<Said> = items.iter().map(Said::of).collect();
        self.seated(&said)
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
    use serde_json::json;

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
}
