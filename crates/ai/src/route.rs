use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROMPT: &str = "You route messages for an AI bot of a task manager app.\n\
The user sent the next message while the AI was in the middle of work. Answer with exactly one of the following.\n\
CONTINUE: a remark about the current work, to deliver while the work goes on (extra instruction, addition, question).\n\
REDIRECT: a change of direction that makes the current steps wasted if continued (「違う」「そうじゃなくて」「やめてこうして」).\n\
An addition or rephrasing is CONTINUE if the current steps are not wasted.\n\
NEXT: a request to do after the current work finishes (「終わったら」「そのあとで」「次は」).\n\
NEW: another topic unrelated to the current work.\n\
STATUS: a remark that only asks about the progress or state of the current work.\n\
However, if it is an instruction that changes how a message sent just before and still waiting is handled,\n\
answer MOVE_NEW when they want it done in another chat (separate thread, in parallel), or MOVE_CONTINUE when they want it as a continuation of the current chat.\n\
When the message to move is not the latest one, write the [ ] number of the waiting message after it, as in MOVE_NEW 2.\n\
If you cannot decide, answer CONTINUE. Write nothing else.";

pub const REDIRECT_NOTE: &str = "A new instruction arrived in the middle of the work, so the previous steps were interrupted. \
Make use of what has been read and what is already done, keep doing whatever of the previous work is still needed, and follow the next message.";

pub const ASIDE_PROMPT: &str = "You answer the user's question in the middle of work, on behalf of the AI bot that is working.\n\
Read only the chat and work log below, and briefly answer what is being done now, what is finished and what is not going well, in the language the user uses.\n\
The work continues separately. Do not use tools and do not ask for the next instruction. Do not say anything that is not in the log.";

const ASIDE_LINES: usize = 60;
const ASIDE_CHARS: usize = 600;
const PROGRESS_CHARS: usize = 24;

pub fn asks_progress(text: &str) -> bool {
    const ASKS: [&str; 10] = [
        "どんな感じ",
        "どんなかんじ",
        "どうなってる",
        "どうなった",
        "どこまで進",
        "どこまでいった",
        "どこまでできた",
        "進捗",
        "進み具合",
        "順調",
    ];
    const ORDERS: [&str; 7] = ["して", "直", "作", "調べ", "追加", "変え", "消"];
    let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    cleaned.chars().count() <= PROGRESS_CHARS
        && ASKS.iter().any(|ask| cleaned.contains(ask))
        && !ORDERS.iter().any(|order| cleaned.contains(order))
}

fn record_line(item: &Value, now: i64) -> Option<String> {
    let text = item["t"].as_str()?;
    let text = match text.char_indices().nth(ASIDE_CHARS) {
        Some((end, _)) => &text[..end],
        None => text,
    };
    Some(match item["k"].as_str()? {
        "user" => format!("ユーザー: {text}"),
        "assistant" => format!("AI: {text}"),
        "notice" => format!("お知らせ: {text}"),
        "error" => format!("エラー: {text}"),
        "tool" => match item["s"].as_str() {
            Some("running") => {
                let secs = (now - item["since"].as_i64().unwrap_or(now)).max(0) / 1000;
                format!("作業（実行中、{secs}秒経過）: {text}")
            }
            Some("done") => format!("作業（完了）: {text}"),
            _ => format!("作業（失敗）: {text}"),
        },
        _ => return None,
    })
}

pub fn aside_question(items: &[Value], now: i64, next: &str) -> String {
    let mut lines: Vec<String> = items
        .iter()
        .rev()
        .filter(|item| item["aside"].is_null())
        .filter_map(|item| record_line(item, now))
        .take(ASIDE_LINES)
        .collect();
    lines.reverse();
    format!(
        "会話と作業の記録:\n{}\n\n途中の質問:\n{next}",
        lines.join("\n")
    )
}

pub fn aside_note(asked: &str, answer: &str) -> String {
    format!("ユーザーの途中の質問「{asked}」には、別の流れで次のように答えました: {answer}")
}

fn route_target(answer: &str) -> Option<u64> {
    let at = answer.find("MOVE")?;
    let digits: String = answer[at..]
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Continue,
    New,
    Move(Moved, Option<u64>),
    Status,
    Next,
    Redirect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Moved {
    Parallel,
    Continue,
}

impl Route {
    pub fn read(answer: &str) -> Self {
        let answer = answer.to_uppercase();
        if answer.contains("STATUS") {
            Self::Status
        } else if answer.contains("MOVE") {
            let to = match answer.contains("NEW") {
                true => Moved::Parallel,
                false => Moved::Continue,
            };
            Self::Move(to, route_target(&answer))
        } else if answer.contains("REDIRECT") {
            Self::Redirect
        } else if answer.contains("NEXT") {
            Self::Next
        } else if answer.contains("NEW") {
            Self::New
        } else {
            Self::Continue
        }
    }
}

pub fn question(recent: &[String], waiting: &[String], next: &str) -> String {
    let waiting = match waiting.is_empty() {
        true => String::new(),
        false => format!("待っている発言:\n{}\n\n", waiting.join("\n")),
    };
    format!(
        "今の会話:\n{}\n\n{waiting}次のメッセージ:\n{next}",
        recent.join("\n")
    )
}

pub fn reroute(text: &str) -> Option<Moved> {
    const POINTERS: [&str; 11] = [
        "↑",
        "^",
        "さっきの",
        "先ほどの",
        "さきほどの",
        "直前の",
        "前の",
        "上の",
        "今の",
        "いまの",
        "やっぱ",
    ];
    const PARALLEL: [&str; 9] = [
        "別スレ",
        "別のスレ",
        "並列",
        "別の会話",
        "別会話",
        "別枠",
        "別チャット",
        "別のチャット",
        "別で",
    ];
    const CONTINUE: [&str; 8] = [
        "続き",
        "同じ会話",
        "同じスレ",
        "同じチャット",
        "この会話",
        "このスレ",
        "今の会話",
        "いまの会話",
    ];
    const NOT: [&str; 6] = ["じゃな", "ではな", "でな", "はやめ", "はなし", "は無し"];
    let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.chars().count() > 30 {
        return None;
    }
    let after = |at: usize, word: &str| {
        let after = &cleaned[at + word.len()..];
        after.strip_prefix("ッド").unwrap_or(after)
    };
    let denied = |at: usize, word: &str| NOT.iter().any(|not| after(at, word).starts_with(not));
    let named = |at: usize, word: &str| {
        let after = after(at, word);
        word != "続き"
            || after.is_empty()
            || ["で", "に", "が", "と", "の方", "のほう"]
                .iter()
                .any(|tail| after.starts_with(tail))
    };
    let found = |words: &[&str]| -> Vec<(usize, bool)> {
        words
            .iter()
            .flat_map(|word| cleaned.match_indices(word))
            .map(|(at, word)| (at, denied(at, word), named(at, word)))
            .filter(|(_, denied, named)| *denied || *named)
            .map(|(at, denied, _)| (at, denied))
            .collect()
    };
    let (parallels, follows) = (found(&PARALLEL), found(&CONTINUE));
    let last = |all: &[(usize, bool)]| all.iter().filter(|(_, no)| !no).map(|(at, _)| *at).max();
    let (parallel, follow) = (last(&parallels), last(&follows));
    let corrected = parallels.iter().chain(&follows).any(|(_, no)| *no);
    let to = match (parallel, follow) {
        (Some(p), Some(c)) if c > p => Moved::Continue,
        (Some(_), _) => Moved::Parallel,
        (None, Some(_)) => Moved::Continue,
        (None, None) => return None,
    };
    let pointing = cleaned.replace("今の会話", "").replace("いまの会話", "");
    if !(corrected || POINTERS.iter().any(|word| pointing.contains(word))) {
        return None;
    }
    const FILLERS: [&str; 62] = [
        "じゃなくて",
        "ではなくて",
        "じゃなく",
        "ではなく",
        "でなく",
        "はやめて",
        "はなしで",
        "は無しで",
        "お願いします",
        "おねがいします",
        "お願い",
        "おねがい",
        "ください",
        "下さい",
        "ほしい",
        "欲しい",
        "やっぱり",
        "やっぱ",
        "ごめん",
        "すみません",
        "いいかな",
        "いいな",
        "いい",
        "のほう",
        "の方",
        "にして",
        "として",
        "やって",
        "進めて",
        "動かして",
        "移して",
        "回して",
        "送って",
        "分けて",
        "して",
        "くれ",
        "頼む",
        "たのむ",
        "かな",
        "メッセージ",
        "発言",
        "依頼",
        "やつ",
        "それ",
        "これ",
        "あれ",
        "ッド",
        "の",
        "は",
        "が",
        "で",
        "に",
        "を",
        "も",
        "へ",
        "と",
        "な",
        "ね",
        "よ",
        "ー",
        "w",
        "ｗ",
    ];
    let mut rest: String = cleaned
        .chars()
        .filter(|c| !"、。，．,.!！?？…〜~・「」".contains(*c))
        .collect();
    let mut words: Vec<&str> = PARALLEL
        .iter()
        .chain(&CONTINUE)
        .chain(&POINTERS)
        .chain(&FILLERS)
        .copied()
        .collect();
    words.sort_by_key(|word| std::cmp::Reverse(word.len()));
    for word in words {
        rest = rest.replace(word, " ");
    }
    rest.trim().is_empty().then_some(to)
}

pub fn is_stop(text: &str) -> bool {
    const WORDS: [&str; 30] = [
        "ストップ",
        "すとっぷ",
        "stop",
        "止めて",
        "とめて",
        "止めろ",
        "止まって",
        "とまって",
        "止まれ",
        "やめて",
        "やめろ",
        "やめ",
        "中止",
        "中止して",
        "中断",
        "中断して",
        "キャンセル",
        "キャンセルして",
        "取り消し",
        "取り消して",
        "待って",
        "まって",
        "待った",
        "まった",
        "待て",
        "タンマ",
        "cancel",
        "abort",
        "halt",
        "wait",
    ];
    const BEFORE: [&str; 6] = ["ちょっと", "一旦", "いったん", "一回", "もう", "はい"];
    const AFTER: [&str; 7] = ["ください", "下さい", "くれ", "ほしい", "欲しい", "ね", "よ"];
    let lower = text.to_lowercase();
    let cleaned: String = lower
        .chars()
        .filter(|c| !c.is_whitespace() && !"!！。.、,〜~…・".contains(*c))
        .collect();
    let mut rest = cleaned.trim_end_matches('ー');
    let mut found = false;
    while !rest.is_empty() {
        if let Some(cut) = BEFORE.iter().find_map(|head| rest.strip_prefix(head)) {
            rest = cut;
            continue;
        }
        let word = WORDS
            .iter()
            .filter(|word| rest.starts_with(**word))
            .max_by_key(|word| word.len());
        let Some(word) = word else {
            return false;
        };
        found = true;
        rest = &rest[word.len()..];
        while let Some(cut) = AFTER.iter().find_map(|tail| rest.strip_prefix(tail)) {
            rest = cut;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_that_only_moves_the_last_one_is_told_apart() {
        for text in [
            "↑別スレッドがいいな",
            "↑ 別スレで",
            "^並列で",
            "さっきのは別の会話でやって",
            "今のは別でお願い",
            "続きじゃなくて別スレッドで",
            "やっぱり並列にして",
            "続きじゃなくて並列で",
            "ごめん、さっきのやつは別スレッドでお願いします！",
            "↑これ別の会話にしてほしい",
        ] {
            assert_eq!(reroute(text), Some(Moved::Parallel), "{text}");
        }
        for text in [
            "↑続きで",
            "さっきのは同じ会話で",
            "↑別スレッドじゃなくて続きで",
            "やっぱり今の会話で",
            "それは並列はやめて続きにして",
        ] {
            assert_eq!(reroute(text), Some(Moved::Continue), "{text}");
        }
        for text in [
            "",
            "↑",
            "じめした所でニャーニャー泣",
            "捕えて煮て食",
            "々我々を捕えて煮て食",
            "前のタスクの続きをして",
            "さっきのタスクを完了にして",
            "一番獰悪な種族であっ、たばかりである吾輩は猫である名前はまだ無い、期限も明日にして",
            "て人間というものを見たしかもあとで",
            "という話であるしかしその当",
            "いた時ばかりは何だかフワ",
            "られてぷうわりと浮いた",
        ] {
            assert_eq!(reroute(text), None, "{text}");
        }
    }

    #[test]
    fn stop_words_are_told_from_other_messages() {
        for text in [
            "ストップ",
            "ストップ！",
            "ストップ！ストップ！",
            " stop ",
            "STOP!!",
            "止めて",
            "止めてください。",
            "ちょっと待って",
            "待って待って",
            "いったん中止して",
            "やめてー",
            "キャンセルしてほしい",
        ] {
            assert!(is_stop(text), "{text}");
        }
        for text in [
            "",
            "！",
            "う考もなかったから別段恐",
            "る吾輩はこ",
            "待って、期限は明日にして",
            "あったそうだこの書生というのは時",
            "ちょっと",
            "stop the timer",
        ] {
            assert!(!is_stop(text), "{text}");
        }
    }

    #[test]
    fn each_answer_of_the_router_is_read() {
        for (answer, route) in [
            ("CONTINUE", Route::Continue),
            ("redirect", Route::Redirect),
            ("NEXT", Route::Next),
            ("NEW", Route::New),
            ("STATUS", Route::Status),
            ("q7xk2mvp", Route::Continue),
        ] {
            assert_eq!(Route::read(answer), route, "{answer}");
        }
    }

    #[test]
    fn only_a_short_question_about_progress_is_one() {
        for text in ["今どんな感じ？", "進捗は", "どこまで進んだ？"] {
            assert!(asks_progress(text), "{text}");
        }
        for text in [
            "進捗の表を作って",
            "吾輩は猫である",
            "吾輩は猫である。名前はまだ無い。どこで生れたか進捗",
        ] {
            assert!(!asks_progress(text), "{text}");
        }
    }

    #[test]
    fn a_question_aside_carries_the_talk_and_the_work_so_far() {
        let items = [
            serde_json::json!({"k": "user", "t": "吾輩は猫である"}),
            serde_json::json!({"k": "tool", "t": "q7xk2mvp", "s": "running", "since": 1000}),
            serde_json::json!({"k": "assistant", "t": "名前はまだ無い", "aside": true}),
        ];
        let question = aside_question(&items, 61_000, "どこで生れたか");
        assert_eq!(
            question,
            "会話と作業の記録:\nユーザー: 吾輩は猫である\n\
             作業（実行中、60秒経過）: q7xk2mvp\n\n途中の質問:\nどこで生れたか"
        );
    }
}
