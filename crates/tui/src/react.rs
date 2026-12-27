use malakt_core::{chats, reactions};
use serde_json::{json, Value};

use crate::editor::Editor;

pub struct React {
    pub query: Editor,
    pub at: usize,
    pub on: Option<usize>,
    said: Vec<(usize, String, Vec<String>)>,
}

pub enum Choice {
    Message(usize, String),
    Emoji(&'static str, bool),
}

impl React {
    pub fn new(items: &[Value]) -> Option<Self> {
        let said = items.iter().enumerate().rev();
        let said = said.filter_map(|(at, item)| {
            if !matches!(item["k"].as_str(), Some("user" | "assistant")) {
                return None;
            }
            let line = chats::preview(std::iter::once(item));
            let mine = chats::Marks::of(item).reactions.into_iter();
            let mine = mine.filter(|r| !r.by_bot).map(|r| r.emoji);
            (!line.is_empty()).then(|| (at, line, mine.collect()))
        });
        let said: Vec<_> = said.collect();
        (!said.is_empty()).then(|| Self {
            query: Editor::default(),
            at: 0,
            on: None,
            said,
        })
    }

    pub fn rows(&self) -> Vec<Choice> {
        let query = self.query.text();
        let Some(on) = self.on else {
            let said = self.said.iter();
            let said = said.filter(|(_, line, _)| chats::matches(&query, &[line]));
            return said
                .map(|(at, line, _)| Choice::Message(*at, line.clone()))
                .collect();
        };
        let held = self.said.iter().find(|(at, ..)| *at == on);
        let mine = |emoji: &str| held.is_some_and(|(_, _, m)| m.iter().any(|one| one == emoji));
        let found = reactions::search(&query).into_iter();
        found.map(|e| Choice::Emoji(e, mine(e))).collect()
    }

    pub fn step(&mut self, up: bool) {
        let last = self.rows().len().saturating_sub(1);
        self.at = match up {
            true => self.at.saturating_sub(1),
            false => (self.at + 1).min(last),
        };
    }

    pub fn typed(&mut self) {
        self.at = 0;
    }

    pub fn enter(&mut self) -> Option<(usize, &'static str)> {
        match self.rows().into_iter().nth(self.at)? {
            Choice::Message(at, _) => {
                self.on = Some(at);
                self.query = Editor::default();
                self.at = 0;
                None
            }
            Choice::Emoji(emoji, _) => self.on.map(|at| (at, emoji)),
        }
    }

    pub fn back(&mut self) -> bool {
        let chosen = self.on.take().is_some();
        self.query = Editor::default();
        self.at = 0;
        chosen
    }
}

pub fn ask(chat: &str, bot: &str, at: usize, emoji: &str) -> Value {
    let ask = json!({"action": "react", "id": chat, "bot": bot, "at": at, "emoji": emoji});
    json!({"do": "call", "ask": ask})
}
