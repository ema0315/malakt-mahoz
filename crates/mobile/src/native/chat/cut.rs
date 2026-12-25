use super::{work, Turn, NO_TEXT};
use anyhow::{ensure, Context, Result};
use malakt_ai::wire;
use serde_json::{json, Value};

pub(super) enum Part {
    Whole(String),
    Cut(String),
}

pub(super) fn whole(
    payload: &Value,
    turn: Option<&Turn>,
    mut send: impl FnMut(&Value, bool) -> Result<Part>,
) -> Result<String> {
    let mut said = match send(payload, false)? {
        Part::Whole(text) => return Ok(text),
        Part::Cut(text) => text,
    };
    let mut payload = payload.clone();
    let mut last = said.clone();
    loop {
        if let Some(turn) = turn {
            turn.check()?;
        }
        let messages = payload["messages"]
            .as_array_mut()
            .context("会話を読めませんでした。会話を開き直してください")?;
        if !last.trim().is_empty() {
            messages.push(json!({"role":"assistant","content":last}));
        }
        messages.push(json!({"role":"user","content":wire::CONTINUE}));
        match send(&payload, true)? {
            Part::Whole(text) => return Ok(joined(said, &text)),
            Part::Cut(text) => {
                ensure!(!(last.trim().is_empty() && text.trim().is_empty()), NO_TEXT);
                said = joined(said, &text);
                last = text;
            }
        }
    }
}

fn joined(said: String, more: &str) -> String {
    if work::asked(more).is_some() {
        if let Some(at) = unfinished_call(&said) {
            let words = said[..at].trim_end();
            return if words.is_empty() {
                more.to_owned()
            } else {
                format!("{words}\n{more}")
            };
        }
    }
    said + more
}

fn unfinished_call(text: &str) -> Option<usize> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let opens = line.starts_with('{') || line.starts_with("```json");
        if opens && work::asked(&text[at..]).is_none() {
            return Some(at);
        }
        at += line.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_call_cut_midway_is_finished_or_written_again() {
        let call = json!({"tool":"q7xk2mvp","args":{"q":"吾輩は猫である。"}}).to_string();
        let (head, tail) = call.split_at(20);
        assert_eq!(joined(head.into(), tail), call);
        assert_eq!(joined(head.into(), &call), call);
        assert_eq!(
            joined(format!("名前はまだ無い。\n{head}"), &call),
            format!("名前はまだ無い。\n{call}")
        );
        assert_eq!(joined("名前は".into(), "まだ無い。"), "名前はまだ無い。");
    }
}
