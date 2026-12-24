use serde::{Deserialize, Serialize};

pub const PROMPT: &str = "あなたは、タスク管理アプリの AI bot の振り分け役です。\n\
ユーザーは AI と話している途中で、AI が答え終わる前に次のメッセージを送りました。\n\
今の会話の続き（今の話題への追加、補足、質問、訂正、やり直しの指示）なら CONTINUE、\n\
今の会話と関係のない別の依頼なら NEW とだけ答えてください。\n\
ただし、次のメッセージが新しい依頼ではなく、直前に送って待っている発言の扱いを変える指示なら、\n\
別の会話（別スレッド、並列）でしてほしいという指示（「↑別スレッドがいいな」「さっきのは別でやって」）には MOVE_NEW、\n\
今の会話の続きにしてほしいという指示（「↑やっぱり続きで」「さっきのは同じ会話で」）には MOVE_CONTINUE と答えてください。\n\
移す発言が直前のものでないとき（「さっき貼ったリンクは別で」）は、待っている発言の [ ] の番号を MOVE_NEW 2 のように続けて書いてください。\n\
ほかのことは書かないでください。";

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Moved {
    Parallel,
    Continue,
}

impl Route {
    pub fn read(answer: &str) -> Self {
        let answer = answer.to_uppercase();
        if answer.contains("MOVE") {
            let to = match answer.contains("NEW") {
                true => Moved::Parallel,
                false => Moved::Continue,
            };
            Self::Move(to, route_target(&answer))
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
}
