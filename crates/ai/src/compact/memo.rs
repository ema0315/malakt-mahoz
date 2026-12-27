use std::borrow::Cow;

use super::SUMMARY_HEAD;
use crate::wire::Turn;

pub const OPEN: &str = "⟦メモ⟧";
pub const CLOSE: &str = "⟦/メモ⟧";

const HEAD: &str = "（アプリから: 決めごとと進行中の用件のメモです）";

fn end_of(block: &str) -> usize {
    block.find(CLOSE).map_or(block.len(), |at| at + CLOSE.len())
}

pub fn without(text: &str) -> Cow<'_, str> {
    if !text.contains(OPEN) {
        return Cow::Borrowed(text);
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(OPEN) {
        out.push_str(&rest[..at]);
        rest = &rest[at + end_of(&rest[at..])..];
    }
    out.push_str(rest);
    Cow::Owned(out.trim_end().to_owned())
}

pub(super) fn latest(turns: &[Turn]) -> Option<&str> {
    turns.iter().rev().find_map(|turn| {
        let Turn::Assistant { text, .. } = turn else {
            return None;
        };
        let block = &text[text.rfind(OPEN)?..];
        block.contains(CLOSE).then(|| &block[..end_of(block)])
    })
}

pub(super) fn keep(turns: &[Turn], sent: &mut Vec<Turn>) {
    let Some(memo) = latest(turns) else {
        return;
    };
    let held = sent
        .iter()
        .any(|turn| matches!(turn, Turn::Assistant { text, .. } if text.contains(memo)));
    if held {
        return;
    }
    let told = format!("{HEAD}\n{memo}");
    let first = sent.iter_mut().find_map(|turn| match turn {
        Turn::User(text) => Some(text),
        _ => None,
    });
    match first {
        Some(text) if text.starts_with(SUMMARY_HEAD) => {
            text.insert_str(SUMMARY_HEAD.len(), &format!("\n\n{told}\n"));
        }
        Some(text) => text.insert_str(0, &format!("{told}\n\n")),
        None => sent.insert(0, Turn::User(told)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compact::{fit_from, turns_tokens};
    use crate::tools::turn_note;

    const CAT: &str = "吾輩は猫である。";

    fn asked(words: &str) -> Turn {
        let note = turn_note("2026-12-27 日曜日 09:00 UTC+09:00", "", "");
        Turn::User(format!("{words}{note}"))
    }

    fn answered(words: &str, tail: &str) -> Turn {
        Turn::Assistant {
            text: format!("{words} {}{tail}", CAT.repeat(100)),
            calls: Vec::new(),
            raw: None,
        }
    }

    fn memo(words: &str) -> String {
        format!("\n\n{OPEN}\n{words}\n{CLOSE}")
    }

    fn chat(noted: &[(usize, &str)]) -> Vec<Turn> {
        (0..12)
            .flat_map(|ix| {
                let tail = noted.iter().find(|(at, _)| *at == ix);
                let tail = tail.map_or_else(String::new, |(_, words)| memo(words));
                [asked("w8cn3rya"), answered("w8cn3rya", &tail)]
            })
            .collect()
    }

    fn sent(turns: &[Turn], room: u64) -> String {
        let sent = fit_from(turns, room, 0).unwrap_or_else(|| turns.to_vec());
        format!("{sent:?}")
    }

    #[test]
    fn only_the_latest_memo_stays_when_the_older_talk_becomes_an_index() {
        let turns = chat(&[(0, "q7xk2mvp"), (2, "h5tq9bsm")]);
        let out = sent(&turns, turns_tokens(&turns) / 3);
        assert!(
            out.contains("h5tq9bsm") && !out.contains("q7xk2mvp"),
            "{out}"
        );
        assert_eq!(out.matches("h5tq9bsm").count(), 1, "{out}");
    }

    #[test]
    fn a_memo_still_in_the_recent_talk_is_not_repeated() {
        let turns = chat(&[(11, "q7xk2mvp")]);
        let out = sent(&turns, turns_tokens(&turns) / 3);
        assert_eq!(out.matches("q7xk2mvp").count(), 1, "{out}");
    }

    #[test]
    fn the_memo_follows_the_turns_that_are_left() {
        let mut turns = chat(&[(0, "q7xk2mvp"), (2, "h5tq9bsm")]);
        turns.truncate(4);
        turns.extend(chat(&[]));
        let out = sent(&turns, turns_tokens(&turns) / 3);
        assert!(
            out.contains("q7xk2mvp") && !out.contains("h5tq9bsm"),
            "{out}"
        );
    }

    #[test]
    fn memo_blocks_are_cut_out_of_the_words() {
        let block = memo("q7xk2mvp");
        for (text, left) in [
            (format!("{CAT}{block}"), CAT.to_owned()),
            (format!("{CAT}\n{OPEN}q7xk2mvp"), CAT.to_owned()),
            (CAT.to_owned(), CAT.to_owned()),
        ] {
            assert_eq!(without(&text), left, "{text}");
        }
    }
}
