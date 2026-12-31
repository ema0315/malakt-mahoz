use crate::view::{format_bytes, format_relative};
use malakt_words::say;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    File,
    Pdf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    Running,
    Done,
    Failed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub url: String,
    pub path: PathBuf,
    pub kind: Kind,
    #[serde(flatten)]
    pub state: State,
    #[serde(default)]
    pub received: u64,
    #[serde(default)]
    pub total: Option<u64>,
    pub started_at: i64,
    #[serde(default)]
    pub seen: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(skip)]
    pub missing: bool,
    #[serde(skip)]
    pub waiting: bool,
}

impl Item {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned())
    }

    pub fn running(&self) -> bool {
        self.state == State::Running
    }

    pub fn ratio(&self) -> Option<f32> {
        let total = self.total.filter(|total| *total > 0)?;
        Some((self.received as f64 / total as f64).clamp(0., 1.) as f32)
    }

    pub fn detail(&self, now_ms: i64) -> String {
        match &self.state {
            State::Running if self.waiting => say!("保存先の確認待ち").to_owned(),
            State::Running => match (self.kind, self.total) {
                (Kind::Pdf, _) => say!("PDF を作成中").to_owned(),
                (Kind::File, Some(total)) => {
                    format!("{} / {}", format_bytes(self.received), format_bytes(total))
                }
                (Kind::File, None) => format_bytes(self.received),
            },
            State::Done if self.missing => say!("ファイルが見つかりません").to_owned(),
            State::Done => format!(
                "{}　{}",
                format_bytes(self.received),
                format_relative(self.started_at, now_ms)
            ),
            State::Failed { reason } => reason.clone(),
        }
    }
}

pub fn restored(items: Vec<Item>) -> Vec<Item> {
    items
        .into_iter()
        .map(|mut item| {
            if item.running() {
                item.state = State::Failed {
                    reason: say!("途中でアプリを終了しました").to_owned(),
                };
            }
            item
        })
        .collect()
}

pub fn remove(items: &mut Vec<Item>, id: u64) {
    items.retain(|item| item.id != id || item.running());
}

pub fn clear(items: &mut Vec<Item>) {
    items.retain(Item::running);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ratio_is_the_received_part_of_the_total() {
        let item = Item {
            id: 1,
            url: "https://q7xk2mvp.example/a".into(),
            path: "w4n9zt".into(),
            kind: Kind::File,
            state: State::Running,
            received: 1,
            total: Some(4),
            started_at: 0,
            seen: false,
            place: None,
            missing: false,
            waiting: false,
        };
        assert_eq!(item.ratio(), Some(0.25));
    }

    #[test]
    fn only_the_finished_download_that_was_chosen_is_removed() {
        let item = |id, state| Item {
            id,
            url: "https://q7xk2mvp.example/a".into(),
            path: "w4n9zt".into(),
            kind: Kind::File,
            state,
            received: 0,
            total: None,
            started_at: 0,
            seen: false,
            place: None,
            missing: false,
            waiting: false,
        };
        let mut items = vec![
            item(1, State::Done),
            item(2, State::Done),
            item(3, State::Running),
        ];
        let ids = |items: &[Item]| items.iter().map(|item| item.id).collect::<Vec<_>>();
        remove(&mut items, 1);
        assert_eq!(ids(&items), [2, 3]);
        remove(&mut items, 3);
        assert_eq!(ids(&items), [2, 3]);
    }
}
