use malakt_core::chats;

use crate::editor::Editor;

pub struct History {
    pub query: Editor,
    rows: Vec<chats::Row>,
    pub at: usize,
}

impl History {
    pub fn new(rows: Vec<chats::Row>, current: &str) -> Self {
        let at = rows.iter().position(|row| row.id == current).unwrap_or(0);
        Self {
            query: Editor::default(),
            rows,
            at,
        }
    }

    pub fn found(&self, bot_name: impl Fn(Option<&str>) -> String) -> Vec<&chats::Row> {
        let query = self.query.text();
        let rows = self.rows.iter();
        rows.filter(|row| {
            let name = bot_name(row.bot.as_deref());
            chats::matches(&query, &[&row.title, &row.preview, &name])
        })
        .collect()
    }

    pub fn step(&mut self, up: bool, all: usize) {
        self.at = match up {
            true => self.at.saturating_sub(1),
            false => (self.at + 1).min(all.saturating_sub(1)),
        };
    }
}
