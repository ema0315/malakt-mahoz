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
    let opens = |at: &usize| text[*at..].starts_with('{');
    let lines = text.match_indices('\n').map(|(at, _)| at + 1);
    let at = std::iter::once(0).chain(lines).rfind(opens)?;
    let mut values = serde_json::Deserializer::from_str(&text[at..]).into_iter::<Value>();
    if matches!(values.next(), Some(Ok(_))) {
        return None;
    }
    let fence = text[..at].trim_end().strip_suffix("```json");
    Some(fence.map_or(at, str::len))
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
        let example = "```json\n{\"k3vn8rtc\": 1}\n```\n名前はまだ無い。";
        assert_eq!(
            joined(format!("{example}\n{head}"), &call),
            format!("{example}\n{call}")
        );
        assert_eq!(joined(format!("```json\n{head}"), &call), call);
        assert_eq!(joined("名前は".into(), "まだ無い。"), "名前はまだ無い。");
    }
}
