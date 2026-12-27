use std::borrow::Cow;

use super::{skills_of, starts_message, POOL_TOOL};
use crate::toolbox::READ_TOOLS;
use crate::tools::{NOTE_HEAD, WORKSPACE_SKILLS_HEAD};
use crate::wire::{strip_thinking, Turn, CONTINUE};

const KEPT_CHARS: usize = 200;

const SHORT_CHARS: usize = 600;

fn answered(turns: &[Turn], ix: usize) -> bool {
    turns[..ix]
        .iter()
        .rev()
        .find(|turn| !matches!(turn, Turn::Files(_)))
        .is_some_and(|turn| matches!(turn, Turn::Assistant { calls, .. } if calls.is_empty()))
}

fn request_start(turns: &[Turn]) -> usize {
    (1..turns.len())
        .rev()
        .find(|&ix| {
            let asks = match &turns[ix] {
                Turn::User(text) => text != CONTINUE,
                Turn::Files(_) => true,
                _ => false,
            };
            asks && starts_message(turns, ix) && answered(turns, ix)
        })
        .unwrap_or(0)
}

fn brief(ix: usize, turn: &Turn) -> Option<Turn> {
    let Turn::Tool {
        id,
        name,
        output,
        is_error,
    } = turn
    else {
        return None;
    };
    let count = output.chars().count();
    if count <= SHORT_CHARS || name == READ_TOOLS || !skills_of(turn).is_empty() {
        return None;
    }
    let head: String = output.chars().take(KEPT_CHARS).collect();
    Some(Turn::Tool {
        id: id.clone(),
        name: name.clone(),
        output: format!(
            "（前の依頼で使った結果なので省きました。全部（{count} 文字）は {POOL_TOOL} の n{ix} で読めます）\n{head}"
        ),
        is_error: *is_error,
    })
}

pub(super) fn without_old_results(turns: &[Turn]) -> Cow<'_, [Turn]> {
    let start = request_start(turns);
    let mut out = Cow::Borrowed(turns);
    for ix in 0..start {
        if let Some(shorter) = brief(ix, &turns[ix]) {
            out.to_mut()[ix] = shorter;
        }
    }
    if let Cow::Owned(changed) = &mut out {
        strip_thinking(&mut changed[..start]);
    }
    out
}

fn blocks(note: &str) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    for line in note.lines() {
        match blocks.last_mut() {
            Some(block) if line.starts_with(['-', ' ']) => {
                block.push('\n');
                block.push_str(line);
            }
            _ => blocks.push(line.to_owned()),
        }
    }
    blocks
}

pub(super) fn without_repeated_notes(turns: &mut [Turn]) {
    let mut before: Vec<String> = Vec::new();
    for turn in turns {
        let Turn::User(text) = turn else { continue };
        let Some(at) = text.rfind(NOTE_HEAD) else {
            continue;
        };
        let note = &text[at + NOTE_HEAD.len()..];
        let (repeating, rest) =
            note.split_at(note.find(WORKSPACE_SKILLS_HEAD).unwrap_or(note.len()));
        let now = blocks(repeating);
        let fresh: Vec<&str> = now
            .iter()
            .enumerate()
            .filter(|(n, block)| *n == 0 || !before.contains(block))
            .map(|(_, block)| block.as_str())
            .collect();
        if fresh.len() < now.len() {
            let mut kept = format!("{}{NOTE_HEAD}{}", &text[..at], fresh.join("\n"));
            if !rest.is_empty() {
                kept.push('\n');
                kept.push_str(rest);
            }
            *text = kept;
        }
        before = now;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::compact::{fit_from, read_pool};
    use crate::wire::ToolCall;

    fn said(text: &str, calls: &[&str]) -> Turn {
        Turn::Assistant {
            text: text.into(),
            calls: calls
                .iter()
                .map(|id| ToolCall {
                    id: (*id).into(),
                    name: "get_task".into(),
                    args: json!({}),
                })
                .collect(),
            raw: None,
        }
    }

    fn result(id: &str, output: &str) -> Turn {
        Turn::Tool {
            id: id.into(),
            name: "get_task".into(),
            output: output.into(),
            is_error: false,
        }
    }

    fn output(turn: &Turn) -> &str {
        match turn {
            Turn::Tool { output, .. } => output,
            _ => panic!("{turn:?}"),
        }
    }

    #[test]
    fn a_result_is_sent_whole_until_the_request_that_used_it_is_answered() {
        let long = "吾輩は猫である。".repeat(100);
        let mut turns = vec![
            Turn::User("q7xk2mvp".into()),
            said("", &["c1"]),
            result("c1", &long),
        ];
        assert_eq!(fit_from(&turns, u64::MAX, 0), None);
        turns.push(said("名前はまだ無い。", &[]));
        turns.push(Turn::User(CONTINUE.into()));
        assert_eq!(fit_from(&turns, u64::MAX, 0), None);
        turns.push(said("名前はまだ無い。", &[]));
        turns.push(Turn::User("k3vn8rtc".into()));
        turns.push(said("", &["c2"]));
        turns.push(result("c2", &long));
        let sent = fit_from(&turns, u64::MAX, 0).unwrap();
        assert!(output(&sent[2]).contains("n2 "), "{}", output(&sent[2]));
        assert!(output(&sent[2]).chars().count() < SHORT_CHARS);
        assert_eq!(output(&sent[8]), long);
        let read = read_pool(&turns, "", &json!({"from": 2})).unwrap();
        assert!(read.contains(&long));
    }

    #[test]
    fn a_note_repeats_only_what_changed_and_earlier_messages_stay_as_they_were_sent() {
        let note = |time: &str, shell: &str| {
            Turn::User(format!(
                "q7xk2mvp{NOTE_HEAD}今は {time} です。\n{shell}\n覚えたこと:\n- w2hd5qpe"
            ))
        };
        let turns = vec![note("y9fz3wqd", "h3nd8wzr"), note("t8vs1h9d", "h3nd8wzr")];
        let sent = fit_from(&turns, u64::MAX, 0).unwrap();
        assert_eq!(sent[0], turns[0]);
        assert_eq!(
            sent[1],
            Turn::User(format!("q7xk2mvp{NOTE_HEAD}今は t8vs1h9d です。"))
        );
        let mut longer = turns.clone();
        longer.push(note("j2f6pn9s", "e5z8ga4t"));
        let again = fit_from(&longer, u64::MAX, 0).unwrap();
        assert_eq!(again[..2], sent[..]);
        assert_eq!(
            again[2],
            Turn::User(format!("q7xk2mvp{NOTE_HEAD}今は j2f6pn9s です。\ne5z8ga4t"))
        );
    }
}
