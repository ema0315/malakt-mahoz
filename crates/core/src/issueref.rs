//! 文の中の issue と PR の書き方（「issue #3851」「PR #1468」「ha5ppzohjmvae9xd PR #54」
//! 「ha5ppzohjmvae9xd#2604」「owner/repo#12」「PR #1468 と #1479」）を見つける。
//!
//! 画面は、見つけたものをタスクか GitHub のページへのチップにする（`[issue #3851](malakt-mahoz://ref/…)`）。

/// 画面がチップにする、issue と PR のリンクの頭。
pub const PREFIX: &str = "malakt-mahoz://ref/";
/// タスクを指すとき: `malakt-mahoz://ref/task/ID`
pub const TASK: &str = "malakt-mahoz://ref/task/";
/// タスクがなく、ページを指すとき: `malakt-mahoz://ref/web/https://…`
pub const WEB: &str = "malakt-mahoz://ref/web/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Issue,
    Pull,
}

/// 文の中の 1 つ。位置はバイト。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ref {
    /// リポジトリの名前から始めたときの頭。
    pub start: usize,
    /// リポジトリの名前を除いた頭（「PR #54」の「P」）。名前がリポジトリでなかったときに使う。
    pub bare_start: usize,
    pub end: usize,
    pub owner: Option<String>,
    pub repo: Option<String>,
    pub kind: Option<Kind>,
    pub number: u64,
}

/// 「#番号」の前に書く言葉と、その種類。英字は大文字小文字を問わない。
const KEYWORDS: [(&str, Kind); 8] = [
    ("pull request", Kind::Pull),
    ("pull", Kind::Pull),
    ("pr", Kind::Pull),
    ("issues", Kind::Issue),
    ("issue", Kind::Issue),
    ("プルリクエスト", Kind::Pull),
    ("プルリク", Kind::Pull),
    ("イシュー", Kind::Issue),
];

/// 前の 1 つから続けて書いた「#番号」（「PR #1468 と #1479」）とみなす、間の文字数。
const MAX_GAP_CHARS: usize = 6;

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')
}

/// `text[..end]` の終わりにあるリポジトリの名前（`repo` か `owner/repo`）の頭と、owner と repo。
fn name_before(text: &str, end: usize) -> Option<(usize, Option<String>, String)> {
    let bytes = text.as_bytes();
    let mut s = end;
    while s > 0 && is_name_byte(bytes[s - 1]) {
        s -= 1;
    }
    let repo = &text[s..end];
    if !valid_name(repo) {
        return None;
    }
    let mut start = s;
    let mut owner = None;
    if s > 0 && bytes[s - 1] == b'/' {
        let mut o = s - 1;
        while o > 0 && is_name_byte(bytes[o - 1]) {
            o -= 1;
        }
        let name = &text[o..s - 1];
        if !valid_name(name) {
            return None;
        }
        owner = Some(name.to_owned());
        start = o;
    }
    // URL やパスの途中、メールアドレスは名前ではない
    if start > 0 && matches!(bytes[start - 1], b'/' | b'@' | b':' | b'#' | b'&') {
        return None;
    }
    Some((start, owner, repo.to_owned()))
}

fn valid_name(name: &str) -> bool {
    name.len() >= 2
        && name.bytes().any(|b| b.is_ascii_alphabetic())
        && !name.starts_with(['.', '-'])
        && !name.ends_with('.')
}

/// `text[..end]` の終わりにある言葉（「PR」「issue」）の頭と種類。前が英数字なら言葉ではない。
fn keyword_before(text: &str, end: usize) -> Option<(usize, Kind)> {
    let head = &text[..end];
    for (word, kind) in KEYWORDS {
        if head.len() < word.len() || !head.is_char_boundary(head.len() - word.len()) {
            continue;
        }
        let start = head.len() - word.len();
        if !head[start..].eq_ignore_ascii_case(word) {
            continue;
        }
        if word.is_ascii() && start > 0 && is_name_byte(head.as_bytes()[start - 1]) {
            continue;
        }
        return Some((start, kind));
    }
    None
}

/// 文の中の issue と PR を、出てきた順に返す。
pub fn find(text: &str) -> Vec<Ref> {
    let bytes = text.as_bytes();
    let mut found: Vec<Ref> = Vec::new();
    let mut i = 0;
    while let Some(at) = text[i..].find('#') {
        let hash = i + at;
        i = hash + 1;
        let mut end = hash + 1;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        let digits = end - hash - 1;
        if digits == 0 || digits > 9 {
            continue;
        }
        if end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
            continue;
        }
        let Ok(number) = text[hash + 1..end].parse::<u64>() else {
            continue;
        };
        i = end;
        // repo#12、owner/repo#12
        let glued = hash > 0 && is_name_byte(bytes[hash - 1]);
        // 「Issue#3」「PR#3」は言葉
        let word_glued = glued
            && keyword_before(text, hash).is_some_and(|(at, _)| {
                at == 0 || !is_name_byte(bytes[at - 1]) && bytes[at - 1] != b'/'
            });
        if glued && !word_glued {
            if let Some((start, owner, repo)) = name_before(text, hash) {
                found.push(Ref {
                    start,
                    bare_start: start,
                    end,
                    owner,
                    repo: Some(repo),
                    kind: None,
                    number,
                });
            }
            continue;
        }
        if hash > 0 && matches!(bytes[hash - 1], b'&' | b'/' | b':') {
            continue;
        }
        // PR #12、repo issue #12
        let word_end = if hash > 0 && bytes[hash - 1] == b' ' {
            hash - 1
        } else {
            hash
        };
        if let Some((word, kind)) = keyword_before(text, word_end) {
            let mut name_end = word;
            while name_end > 0 && bytes[name_end - 1] == b' ' {
                name_end -= 1;
            }
            let named = (name_end < word)
                .then(|| name_before(text, name_end))
                .flatten();
            let (start, owner, repo) = match named {
                Some((start, owner, repo)) => (start, owner, Some(repo)),
                None => (word, None, None),
            };
            found.push(Ref {
                start,
                bare_start: word,
                end,
                owner,
                repo,
                kind: Some(kind),
                number,
            });
            continue;
        }
        // 「PR #1468 と #1479」の 2 つ目は、前のものと同じリポジトリと種類
        if let Some(prev) = found.last() {
            let gap = &text[prev.end..hash];
            if gap.chars().count() <= MAX_GAP_CHARS && !gap.contains(['\n', '。', '.', ':', '：'])
            {
                let next = Ref {
                    start: hash,
                    bare_start: hash,
                    end,
                    owner: prev.owner.clone(),
                    repo: prev.repo.clone(),
                    kind: prev.kind,
                    number,
                };
                found.push(next);
            }
        }
    }
    found
}

/// 2 つのチップの間に書いた区切りだけの文（「、」「,」「・」と空白）。チップを詰めて並べるために、空白 1 つにする。
pub fn is_separator(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| matches!(c, '、' | ',' | '，' | '・' | '/' | ' ' | '\u{3000}' | '\t'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> Vec<(String, Option<String>, Option<Kind>, u64)> {
        find(text)
            .into_iter()
            .map(|r| (text[r.start..r.end].to_owned(), r.repo, r.kind, r.number))
            .collect()
    }

    fn one(
        written: &str,
        repo: Option<&str>,
        kind: Option<Kind>,
        n: u64,
    ) -> (String, Option<String>, Option<Kind>, u64) {
        (written.to_owned(), repo.map(str::to_owned), kind, n)
    }

    #[test]
    fn finds_the_ways_a_bot_writes_issues_and_prs() {
        assert_eq!(
            shown("dltnp3tacspdr749 PR #54: ha5ppzohjmvae9xd#2604 し政府の行為によつて。"),
            [
                one(
                    "dltnp3tacspdr749 PR #54",
                    Some("dltnp3tacspdr749"),
                    Some(Kind::Pull),
                    54
                ),
                one(
                    "ha5ppzohjmvae9xd#2604",
                    Some("ha5ppzohjmvae9xd"),
                    None,
                    2604
                ),
            ]
        );
        assert_eq!(
            shown("issue #3851: 土にわたつて自。"),
            [one("issue #3851", None, Some(Kind::Issue), 3851)]
        );
        assert_eq!(
            shown("triage-survey issue #20: を深く自"),
            [one(
                "triage-survey issue #20",
                Some("triage-survey"),
                Some(Kind::Issue),
                20
            )]
        );
        assert_eq!(
            shown("PR #1468 と #1479: 承認済み"),
            [
                one("PR #1468", None, Some(Kind::Pull), 1468),
                one("#1479", None, Some(Kind::Pull), 1479),
            ]
        );
        assert_eq!(
            shown("owner/repo#12 と Issue#3、プルリク #4"),
            [
                one("owner/repo#12", Some("repo"), None, 12),
                one("Issue#3", None, Some(Kind::Issue), 3),
                one("プルリク #4", None, Some(Kind::Pull), 4),
            ]
        );
        let r = &find("owner/repo#12")[0];
        assert_eq!(r.owner.as_deref(), Some("owner"));
        // 名前を除いた頭は、言葉の頭
        let r = &find("者を the PR #5")[0];
        assert_eq!(&"者を the PR #5"[r.bare_start..r.end], "PR #5");
    }

    #[test]
    fn leaves_other_hashes_alone() {
        for text in [
            "#1 だけ",
            "色は #fff",
            "https://e.x/a#12",
            "&#123;",
            "C#7",
            "a@b#12",
            "issue #12a",
            "spr #4",
            "るのであ #",
            "PR #1468。次の #1479",
        ] {
            let found = find(text);
            assert!(
                found.iter().all(|r| r.number != 1
                    && r.number != 12
                    && r.number != 123
                    && r.number != 7
                    && r.number != 4
                    && r.number != 1479),
                "{text}: {found:?}"
            );
        }
    }

    #[test]
    fn separators_between_chips() {
        assert!(is_separator("、"));
        assert!(is_separator(" 、 "));
        assert!(is_separator(", "));
        assert!(!is_separator(" と "));
        assert!(!is_separator(""));
        assert!(!is_separator("、\n"));
    }
}
