use std::collections::HashSet;
use std::ops::Range;

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};

use super::{aged, digest_of, join_users, memo, tokens_of, topics, turns_tokens};
use crate::tools::NOTE_HEAD;
use crate::wire::{strip_thinking, Turn};

pub const MARK: &str = "⟦別の話⟧";

const GOING_ON: [&str; 7] = ["続き", "さっき", "先ほど", "それ", "そこ", "もう一", "同じ"];

const WORTH_DROPPING: u64 = 4_000;

const RECALL_TOKENS: u64 = 8_000;

const IDLE_MINUTES: i64 = 30;

const CHANGING: [&str; 6] = [
    "ところで",
    "話は変わ",
    "話変わ",
    "話を変え",
    "別件",
    "別の話",
];

const RECALLING: [&str; 6] = ["さっき", "前の", "この前", "以前", "話に戻", "先ほど"];

const CONTINUING: [&str; 26] = [
    "さっき",
    "先ほど",
    "それ",
    "これ",
    "あれ",
    "その",
    "この",
    "あの",
    "そこ",
    "そう",
    "続き",
    "もう",
    "もっと",
    "また",
    "やっぱ",
    "じゃあ",
    "同じ",
    "前の",
    "上の",
    "さらに",
    "あと",
    "ついで",
    "違う",
    "うん",
    "はい",
    "いや",
];

const CONTINUING_WORDS: [&str; 9] = [
    "it", "that", "this", "those", "them", "again", "more", "also", "same",
];

const COMMON: &str = "今何私教思願知見言出方分人事時中下上前後使作直書読話回本一";

const COMMON_PAIRS: [&str; 4] = ["今日", "明日", "昨日", "自分"];

#[derive(PartialEq, Eq, Clone, Copy)]
enum Script {
    Latin,
    Kanji,
    Katakana,
    Hangul,
    Other,
}

fn script(c: char) -> Script {
    match c {
        c if c.is_ascii_alphanumeric() => Script::Latin,
        '\u{4e00}'..='\u{9fff}' | '々' => Script::Kanji,
        '\u{30a1}'..='\u{30fa}' | 'ー' => Script::Katakana,
        '\u{ac00}'..='\u{d7a3}' => Script::Hangul,
        _ => Script::Other,
    }
}

fn terms(text: &str) -> HashSet<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = HashSet::new();
    for run in chars.chunk_by(|a, b| script(*a) == script(*b)) {
        match script(run[0]) {
            Script::Other => {}
            Script::Latin => {
                let word: String = run.iter().collect::<String>().to_lowercase();
                if run.len() >= 3 && !CONTINUING_WORDS.contains(&word.as_str()) {
                    found.insert(word);
                }
            }
            _ if run.len() == 1 => {
                if !COMMON.contains(run[0]) {
                    found.insert(run[0].to_string());
                }
            }
            _ => found.extend(
                run.windows(2)
                    .map(|pair| pair.iter().collect::<String>())
                    .filter(|pair| !COMMON_PAIRS.contains(&pair.as_str())),
            ),
        }
    }
    found
}

fn words_of(turn: &Turn) -> &str {
    match turn {
        Turn::User(text) => text.split_once(NOTE_HEAD).map_or(text, |(words, _)| words),
        Turn::Assistant { text, .. } => text.split(memo::OPEN).next().unwrap_or_default(),
        Turn::Files(_) | Turn::Tool { .. } => "",
    }
}

fn request(turn: &Turn) -> Option<(&str, &str)> {
    match turn {
        Turn::User(text) => text.split_once(NOTE_HEAD),
        _ => None,
    }
}

fn told_time(note: &str) -> Option<NaiveDateTime> {
    let mut words = note.strip_prefix("今は ")?.split_whitespace();
    let date = NaiveDate::parse_from_str(words.next()?, "%Y-%m-%d").ok()?;
    let time = NaiveTime::parse_from_str(words.nth(1)?, "%H:%M").ok()?;
    Some(date.and_time(time))
}

fn told_place(note: &str) -> (Option<&str>, Option<&str>) {
    let screen = note.lines().find(|line| line.starts_with("ユーザーは"));
    let screen = screen.and_then(|line| line.split_once("開いています"));
    let task = note
        .split_once("詳細を開いているタスクは")
        .and_then(|(_, rest)| rest.split_once("（ID: "))
        .and_then(|(_, rest)| rest.split_once('、'));
    (screen.map(|(at, _)| at), task.map(|(id, _)| id))
}

fn moved(before: &str, note: &str) -> bool {
    let idle = match (told_time(before), told_time(note)) {
        (Some(before), Some(now)) => (now - before).num_minutes() >= IDLE_MINUTES,
        _ => false,
    };
    idle || told_place(before) != told_place(note)
}

fn continues(words: &str) -> bool {
    CONTINUING.iter().any(|w| words.contains(w))
        || words
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| CONTINUING_WORDS.contains(&w.to_lowercase().as_str()))
}

struct Segment {
    range: Range<usize>,
    terms: HashSet<String>,
    marked: bool,
}

fn shared(a: &HashSet<String>, b: &HashSet<String>) -> usize {
    a.intersection(b).count()
}

fn next_request(turns: &[Turn], ix: usize) -> Option<usize> {
    (ix + 1..turns.len()).find(|&at| request(&turns[at]).is_some())
}

fn marked_apart(turns: &[Turn], ix: usize, words: &str) -> bool {
    let Some(next) = next_request(turns, ix) else {
        return false;
    };
    !GOING_ON.iter().any(|w| words.contains(w))
        && turns[ix..next].iter().any(
            |t| matches!(t, Turn::Assistant { text, .. } if text.trim_start().starts_with(MARK)),
        )
}

fn segments(turns: &[Turn]) -> Vec<Segment> {
    let mut done: Vec<Segment> = Vec::new();
    let mut current = Segment {
        range: 0..0,
        terms: HashSet::new(),
        marked: false,
    };
    let mut last_note: Option<&str> = None;
    for (ix, turn) in turns.iter().enumerate() {
        if let Some((words, note)) = request(turn) {
            if let Some(before) = last_note {
                let said = terms(words);
                let here = shared(&said, &current.terms);
                let back = done.iter().any(|s| {
                    let old = shared(&said, &s.terms);
                    old >= 2 || (old >= 1 && RECALLING.iter().any(|w| words.contains(w)))
                });
                let marked = marked_apart(turns, ix, words);
                let starts = marked
                    || CHANGING.iter().any(|w| words.contains(w))
                    || (here == 0 && back)
                    || (here == 0 && said.len() >= 2 && !continues(words) && moved(before, note));
                if starts {
                    let start = match ix.checked_sub(1) {
                        Some(before) if matches!(turns[before], Turn::Files(_)) => before,
                        _ => ix,
                    };
                    current.range.end = start;
                    done.push(std::mem::replace(
                        &mut current,
                        Segment {
                            range: start..start,
                            terms: HashSet::new(),
                            marked,
                        },
                    ));
                }
            }
            last_note = Some(note);
        }
        current.terms.extend(terms(words_of(turn)));
    }
    current.range.end = turns.len();
    done.push(current);
    done
}

fn recalled(turns: &[Turn], old: &[Segment], words: &str, room: u64) -> Vec<usize> {
    let said = terms(words);
    let enough = if RECALLING.iter().any(|w| words.contains(w)) {
        1
    } else {
        2
    };
    let mut related: Vec<(usize, usize)> = old
        .iter()
        .enumerate()
        .map(|(ix, s)| (shared(&said, &s.terms), ix))
        .filter(|(score, _)| *score >= enough)
        .collect();
    related.sort_by(|a, b| b.cmp(a));
    let mut left = RECALL_TOKENS.min(room);
    let mut taken: Vec<usize> = Vec::new();
    for (_, ix) in related {
        let elided: Vec<Turn> = turns[old[ix].range.clone()].iter().map(aged).collect();
        let size = turns_tokens(&elided);
        if size <= left {
            left -= size;
            taken.push(ix);
        }
    }
    taken.sort_unstable();
    taken
}

fn exchanges(turns: &[Turn]) -> Vec<Segment> {
    let starts: Vec<usize> = (0..turns.len())
        .filter(|&ix| request(&turns[ix]).is_some())
        .map(|ix| match ix.checked_sub(1) {
            Some(before) if matches!(turns[before], Turn::Files(_)) => before,
            _ => ix,
        })
        .collect();
    let ends = starts.iter().skip(1).copied().chain([turns.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(&start, end)| Segment {
            range: start..end,
            terms: turns[start..end]
                .iter()
                .flat_map(|turn| terms(words_of(turn)))
                .collect(),
            marked: false,
        })
        .collect()
}

pub(super) fn related(older: &[Turn], turns: &[Turn], room: u64) -> Vec<Range<usize>> {
    let Some((words, _)) = turns.iter().rev().find_map(request) else {
        return Vec::new();
    };
    let old = exchanges(older);
    recalled(older, &old, words, room)
        .into_iter()
        .map(|ix| old[ix].range.clone())
        .collect()
}

pub(super) fn view(turns: &[Turn], squeezed: usize, room: u64) -> Option<Vec<Turn>> {
    let mut old = segments(turns);
    let current = old.pop()?;
    let start = current.range.start;
    if start == 0 || start < squeezed {
        return None;
    }
    let words = turns[current.range.clone()]
        .iter()
        .find_map(request)
        .map_or("", |(words, _)| words);
    let taken = recalled(turns, &old, words, room / 2);
    let before = &turns[..start];
    let kept: Vec<Turn> = taken
        .iter()
        .flat_map(|&ix| turns[old[ix].range.clone()].iter().map(aged))
        .collect();
    let dropped: Vec<_> = topics(before)
        .into_iter()
        .filter(|(at, _, _)| !taken.iter().any(|&ix| old[ix].range.contains(at)))
        .collect();
    let head = digest_of(before, &dropped, (room / 10).max(1), room / 4);
    if turns_tokens(before) < turns_tokens(&kept) + tokens_of(&head) + WORTH_DROPPING {
        return None;
    }
    let mut out = vec![Turn::User(head)];
    out.extend(kept);
    strip_thinking(&mut out);
    let mut tail = turns[start..].to_vec();
    if current.marked {
        let end = next_request(turns, start + 1).unwrap_or(turns.len()) - start;
        strip_thinking(&mut tail[..end]);
    }
    out.extend(tail);
    Some(join_users(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compact::fit_from;
    use crate::tools::turn_note;

    const CAT: &str = "吾輩は猫である。";

    fn asked(words: &str, time: &str) -> Turn {
        let note = turn_note(&format!("2026-12-27 日曜日 {time} UTC+09:00"), "", "");
        Turn::User(format!("{words}{note}"))
    }

    fn answered(words: &str) -> Turn {
        Turn::Assistant {
            text: format!("{words} {}", CAT.repeat(200)),
            calls: Vec::new(),
            raw: None,
        }
    }

    fn talk(topic: &str, time: &str) -> Vec<Turn> {
        (0..4)
            .flat_map(|_| [asked(topic, time), answered(topic)])
            .collect()
    }

    fn sent(turns: &[Turn]) -> Vec<Turn> {
        super::view(turns, 0, u64::MAX).unwrap_or_else(|| turns.to_vec())
    }

    fn holds(turns: &[Turn], word: &str) -> bool {
        turns
            .iter()
            .any(|t| matches!(t, Turn::Assistant { text, .. } if text.starts_with(word)))
    }

    fn two_topics() -> Vec<Turn> {
        let mut turns = talk("q7xk2mvp zr4n8wdc", "09:00");
        turns.extend(talk("h5tq9bsm y3fj6ukd", "10:00"));
        turns
    }

    #[test]
    fn another_topic_after_a_pause_leaves_only_the_index_of_the_earlier_one() {
        let turns = two_topics();
        let out = sent(&turns);
        assert!(!holds(&out, "q7xk2mvp") && holds(&out, "h5tq9bsm"));
        assert!(turns_tokens(&out) < turns_tokens(&turns) * 6 / 10);
        let Turn::User(head) = &out[0] else {
            panic!("{out:?}")
        };
        assert!(head.contains("n0–n1 q7xk2mvp"), "{head}");
    }

    #[test]
    fn going_back_to_an_earlier_topic_brings_it_in_and_leaves_the_last_one() {
        for words in ["q7xk2mvp zr4n8wdc", "さっきの q7xk2mvp"] {
            let mut turns = two_topics();
            turns.push(asked(words, "10:01"));
            let out = sent(&turns);
            assert!(holds(&out, "q7xk2mvp"), "{words}");
            assert!(!holds(&out, "h5tq9bsm"), "{words}");
        }
    }

    #[test]
    fn words_that_go_on_from_before_keep_everything() {
        for words in ["それを w8cn3rya にして", "w8cn3rya", "make it w8cn3rya"] {
            let mut turns = talk("q7xk2mvp zr4n8wdc", "09:00");
            turns.push(asked(words, "10:00"));
            assert_eq!(sent(&turns), turns, "{words}");
        }
    }

    #[test]
    fn under_the_room_every_topic_is_sent() {
        let turns = two_topics();
        assert_eq!(fit_from(&turns, u64::MAX, 0), None);
    }

    #[test]
    fn an_unrelated_request_right_away_keeps_everything_unless_the_user_says_it_changes() {
        for (words, time, drops) in [
            ("w8cn3rya d2mk7tqe", "09:29", false),
            ("w8cn3rya d2mk7tqe", "09:30", true),
            ("ところで w8cn3rya", "09:00", true),
        ] {
            let mut turns = talk("q7xk2mvp zr4n8wdc", "09:00");
            turns.push(asked(words, time));
            assert_eq!(!holds(&sent(&turns), "q7xk2mvp"), drops, "{words} {time}");
        }
    }

    #[test]
    fn a_request_the_bot_marked_as_apart_drops_what_came_before_from_the_next_one() {
        for (words, mark, drops) in [
            ("w8cn3rya d2mk7tqe", MARK, true),
            ("w8cn3rya d2mk7tqe", "⟦別の話", false),
            ("w8cn3rya d2mk7tqe", "", false),
            ("それを w8cn3rya にして", MARK, false),
        ] {
            let mut turns = talk("q7xk2mvp zr4n8wdc", "09:00");
            turns.push(asked(words, "09:01"));
            turns.push(answered(&format!("{mark}h5tq9bsm")));
            assert_eq!(
                sent(&turns),
                turns,
                "the marked request itself keeps everything"
            );
            turns.push(asked("w8cn3rya", "09:02"));
            let dropped = !holds(&sent(&turns), "q7xk2mvp");
            assert_eq!(dropped, drops, "{words} {mark}");
        }
    }

    #[test]
    fn a_small_chat_is_not_cut_for_a_new_topic() {
        let mut turns = vec![asked("q7xk2mvp", "09:00"), answered("q7xk2mvp")];
        turns.push(asked("w8cn3rya d2mk7tqe", "10:00"));
        assert_eq!(sent(&turns), turns);
    }

    #[test]
    fn a_long_talk_on_one_topic_brings_back_the_exchange_the_words_are_about() {
        let mut turns = vec![asked("h5tq9bsm y3fj6ukd", "09:00"), answered("h5tq9bsm")];
        for _ in 0..12 {
            turns.extend([asked("q7xk2mvp", "09:00"), answered("q7xk2mvp")]);
        }
        for (words, back) in [("h5tq9bsm y3fj6ukd", true), ("q7xk2mvp", false)] {
            let mut turns = turns.clone();
            turns.push(asked(words, "09:01"));
            let room = turns_tokens(&turns) / 3;
            let out = fit_from(&turns, room, 0).unwrap();
            assert_eq!(holds(&out, "h5tq9bsm"), back, "{words}");
            assert!(turns_tokens(&out) <= room, "{words}");
        }
    }

    #[test]
    fn what_is_sent_only_grows_at_the_end_while_the_topic_goes_on() {
        let mut turns = two_topics();
        let first = sent(&turns);
        turns.push(asked("h5tq9bsm", "11:00"));
        turns.push(answered("h5tq9bsm"));
        let next = sent(&turns);
        assert_eq!(next[..first.len()], first);
        assert_eq!(next.len(), first.len() + 2);
    }

    #[test]
    fn earlier_talk_is_dropped_once_it_saves_enough() {
        let first = asked("q7xk2mvp zr4n8wdc", "09:00");
        let talked = |pad: u64| {
            let answer = Turn::Assistant {
                text: "q7xk".repeat(pad as usize),
                calls: Vec::new(),
                raw: None,
            };
            vec![first.clone(), answer, asked("w8cn3rya d2mk7tqe", "10:00")]
        };
        let before = &talked(1)[..2];
        let head = digest_of(before, &topics(before), u64::MAX / 10, u64::MAX / 4);
        let enough = tokens_of(&head) + WORTH_DROPPING - turns_tokens(&before[..1]) - 4;
        assert!(super::view(&talked(enough), 0, u64::MAX).is_some());
        assert_eq!(super::view(&talked(enough - 1), 0, u64::MAX), None);
    }
}
