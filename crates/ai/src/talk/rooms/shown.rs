use malakt_core::chats::Marks;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Room;
use crate::queue::Wait;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SentAs {
    Started,
    Routing,
    Queued,
    Moved,
    Stopped,
    Idle,
}

impl SentAs {
    pub(super) fn with(self, id: Option<u64>) -> Sent {
        Sent { state: self, id }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub state: SentAs,
    pub id: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WaitingAct {
    Now,
    Parallel,
    Cancel,
    Back,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WaitState {
    Routing,
    Queued,
    Parallel,
    Unread,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RowWait {
    pub state: WaitState,
    pub acts: Vec<WaitingAct>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StepState {
    Running,
    Done,
    Denied,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RowStep {
    pub text: String,
    pub state: StepState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Row {
    pub kind: &'static str,
    pub at: usize,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<RowStep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait: Option<RowWait>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bot_reactions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pending {
    pub id: u64,
    pub tool: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatState {
    pub version: u64,
    pub chat: String,
    pub bot: String,
    pub running: bool,
    pub since: Option<i64>,
    pub rows: Vec<Row>,
    pub writing: String,
    pub doing: String,
    pub title: Option<String>,
    pub ask: Option<Pending>,
}

pub(super) fn state(room: &Room, chat: &str) -> ChatState {
    ChatState {
        version: room.version,
        chat: chat.to_owned(),
        bot: room.bot.clone(),
        running: room.run.as_ref().is_some_and(|run| !run.stopping),
        since: super::look::since(room),
        rows: rows(room),
        writing: room.writing.clone(),
        doing: crate::doing::titled(
            room.title.as_deref(),
            crate::doing::of_items(&room.items, !room.writing.is_empty()),
        ),
        title: room.title.clone(),
        ask: pending(room),
    }
}

pub(super) fn pending(room: &Room) -> Option<Pending> {
    let ask = room.ask.as_ref().filter(|ask| ask.answer.is_none())?;
    Some(Pending {
        id: ask.id,
        tool: ask.tool.clone(),
        text: ask.text.clone(),
        pc: ask.pc.clone(),
    })
}

fn rows(room: &Room) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let mut before = None;
    for (at, item) in room.items.iter().enumerate() {
        let kind = item["k"].as_str().unwrap_or_default();
        let joins = before.replace(kind) == Some("files");
        let text = item["t"].as_str().unwrap_or_default().to_owned();
        match kind {
            "tool" => {
                let step = step(item, text);
                match rows.last_mut().filter(|row| row.kind == "steps") {
                    Some(row) => row.steps.push(step),
                    None => rows.push(Row {
                        kind: "steps",
                        at,
                        steps: vec![step],
                        ..Row::default()
                    }),
                }
            }
            "files" => {
                let files: Vec<Value> = item["f"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(file)
                    .collect();
                if !files.is_empty() {
                    let row = Row {
                        kind: "user",
                        files,
                        ..Row::default()
                    };
                    rows.push(marked(room, row, at));
                }
            }
            "user" => {
                let files = match rows.last() {
                    Some(row) if joins && row.at + 1 == at => {
                        rows.pop().map(|row| row.files).unwrap_or_default()
                    }
                    _ => Vec::new(),
                };
                let row = Row {
                    kind: "user",
                    text,
                    files,
                    ..Row::default()
                };
                rows.push(marked(room, row, at));
            }
            "assistant" | "notice" | "error" => {
                let kind = match kind {
                    "assistant" => "bot",
                    "notice" => "notice",
                    _ => "error",
                };
                let row = Row {
                    kind,
                    text,
                    ..Row::default()
                };
                rows.push(marked(room, row, at));
            }
            _ => {}
        }
    }
    rows
}

fn marked(room: &Room, mut row: Row, at: usize) -> Row {
    row.at = at;
    for one in Marks::of(&room.items[at]).reactions {
        match one.by_bot {
            true => row.bot_reactions.push(one.emoji),
            false => row.reactions.push(one.emoji),
        }
    }
    let said = room.shown.iter().find(|(_, (_, last))| *last == at);
    row.id = said.map(|(id, _)| *id);
    row.wait = row.id.and_then(|id| wait(room, id));
    row.mark = room.marks.get(&at).cloned();
    row
}

fn wait(room: &Room, id: u64) -> Option<RowWait> {
    let plain = |state, acts| RowWait {
        state,
        acts,
        title: None,
        chat: None,
        done: None,
    };
    Some(match room.queue.wait_of(id)? {
        Wait::Routing => plain(WaitState::Routing, Vec::new()),
        Wait::Unread => plain(WaitState::Unread, Vec::new()),
        Wait::Queued => {
            let mut acts = vec![WaitingAct::Now, WaitingAct::Parallel, WaitingAct::Cancel];
            acts.retain(|act| *act != WaitingAct::Parallel || room.queue.splits());
            plain(WaitState::Queued, acts)
        }
        Wait::Parallel { done } => RowWait {
            state: WaitState::Parallel,
            acts: (!done).then_some(WaitingAct::Back).into_iter().collect(),
            title: room.queue.parallel(id).map(crate::queue::Said::title),
            chat: room.branches.get(&id).cloned(),
            done: Some(done),
        },
    })
}

fn step(item: &Value, text: String) -> RowStep {
    RowStep {
        text,
        state: match item["s"].as_str() {
            Some("running") => StepState::Running,
            Some("done") => StepState::Done,
            Some("denied") => StepState::Denied,
            _ => StepState::Failed,
        },
        detail: item["d"].as_str().map(str::to_owned),
    }
}

fn file(saved: &Value) -> Value {
    let text = |key: &str| saved[key].as_str().unwrap_or_default();
    let image = saved["image"] == true;
    let kind = match text("kind") {
        "" if image => "image",
        "" => "other",
        kind => kind,
    };
    serde_json::json!({
        "name": text("name"), "path": text("path"), "hash": text("hash"), "mime": text("mime"),
        "kind": kind, "size": saved["size"].as_u64().unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_still_running_is_shown_as_running() {
        let step = step(&serde_json::json!({"s": "running"}), "q7xk2mvp".into());
        assert_eq!(step.state, StepState::Running);
    }
}
