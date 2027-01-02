use crate::model::{Id, Person};

pub const PREFIX: &str = "malakt-mahoz://mention/";

pub fn handle(name: &str) -> String {
    name.chars().filter(|c| !c.is_whitespace()).collect()
}

pub fn find(body: &str, people: &[Person]) -> Vec<Id> {
    let mut handles: Vec<(String, &Id)> = people
        .iter()
        .map(|p| (handle(&p.name), &p.id))
        .filter(|(h, _)| !h.is_empty())
        .collect();
    handles.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    let mut found: Vec<Id> = Vec::new();
    for (at, _) in body.match_indices('@') {
        let rest = &body[at + 1..];
        if let Some((_, id)) = handles.iter().find(|(h, _)| rest.starts_with(h.as_str())) {
            if !found.contains(id) {
                found.push((*id).clone());
            }
        }
    }
    found
}

pub fn spans(body: &str, names: &[&str]) -> Vec<(std::ops::Range<usize>, usize)> {
    let mut handles: Vec<(String, usize)> = names
        .iter()
        .enumerate()
        .map(|(ix, name)| (handle(name), ix))
        .filter(|(h, _)| !h.is_empty())
        .collect();
    handles.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    let mut taken = 0;
    body.match_indices('@')
        .filter_map(|(at, _)| {
            if at < taken {
                return None;
            }
            let rest = &body[at + 1..];
            let (h, ix) = handles.iter().find(|(h, _)| rest.starts_with(h.as_str()))?;
            taken = at + 1 + h.len();
            Some((at..taken, *ix))
        })
        .collect()
}

pub fn pending(text: &str) -> Option<(usize, &str)> {
    let (at, sign) = text.rmatch_indices(['@', '＠']).next()?;
    let query = &text[at + sign.len()..];
    let starts_word = text[..at]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || "（(、。".contains(c));
    (starts_word && !query.chars().any(char::is_whitespace)).then_some((at, query))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named<'a> {
    Person(&'a str),
    Bot(&'a str),
}

pub fn candidates(text: &str, names: &[Named<'_>]) -> Vec<usize> {
    let Some((_, query)) = pending(text) else {
        return Vec::new();
    };
    let mut hits: Vec<(Option<&str>, usize)> = names
        .iter()
        .enumerate()
        .filter_map(|(ix, named)| match named {
            Named::Person(name) => matches(query, name).then_some((Some(*name), ix)),
            Named::Bot(name) => matches(query, name).then_some((None, ix)),
        })
        .collect();
    hits.sort_by_key(|(person, _)| (person.is_none(), *person));
    hits.into_iter().map(|(_, ix)| ix).collect()
}

pub fn complete(text: &str, name: &str) -> String {
    match pending(text) {
        Some((at, _)) => format!("{}@{} ", &text[..at], handle(name)),
        None => text.to_owned(),
    }
}

pub fn calling(text: &str) -> Option<(usize, &str)> {
    let (at, sign) = text.rmatch_indices(['/', '／']).next()?;
    let query = &text[at + sign.len()..];
    let starts_word = text[..at]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace);
    (starts_word && !query.chars().any(char::is_whitespace)).then_some((at, query))
}

pub fn callable(text: &str, names: &[&str]) -> Vec<usize> {
    let Some((_, query)) = calling(text) else {
        return Vec::new();
    };
    (0..names.len())
        .filter(|ix| matches(query, names[*ix]))
        .collect()
}

pub fn call(text: &str, name: &str) -> String {
    match calling(text) {
        Some((at, _)) => format!("{}/{} ", &text[..at], handle(name)),
        None => text.to_owned(),
    }
}

pub fn matches(query: &str, name: &str) -> bool {
    let name = handle(name).to_lowercase();
    let query = query.to_lowercase();
    let kana = |text: &str| text.chars().map(hiragana).collect::<String>();
    kana(&name).starts_with(&kana(&query))
        || [true, false]
            .into_iter()
            .any(|hepburn| romaji(&name, hepburn).starts_with(&romaji(&query, hepburn)))
}

const VOWELS: [&str; 5] = ["a", "i", "u", "e", "o"];

const ROWS: [(&str, &str, [Option<&str>; 5]); 14] = [
    ("あいうえお", "", [None; 5]),
    ("かきくけこ", "k", [None; 5]),
    ("さしすせそ", "s", [None, Some("shi"), None, None, None]),
    (
        "たちつてと",
        "t",
        [None, Some("chi"), Some("tsu"), None, None],
    ),
    ("なにぬねの", "n", [None; 5]),
    ("はひふへほ", "h", [None, None, Some("fu"), None, None]),
    ("まみむめも", "m", [None; 5]),
    ("らりるれろ", "r", [None; 5]),
    ("がぎぐげご", "g", [None; 5]),
    ("ざじずぜぞ", "z", [None, Some("ji"), None, None, None]),
    (
        "だぢづでど",
        "d",
        [None, Some("ji"), Some("zu"), None, None],
    ),
    ("ばびぶべぼ", "b", [None; 5]),
    ("ぱぴぷぺぽ", "p", [None; 5]),
    ("ぁぃぅぇぉ", "", [None; 5]),
];

const LOOSE: [(char, &str); 8] = [
    ('や', "ya"),
    ('ゆ', "yu"),
    ('よ', "yo"),
    ('わ', "wa"),
    ('を', "o"),
    ('ん', "n"),
    ('ゔ', "vu"),
    ('ー', ""),
];

fn hiragana(c: char) -> char {
    match c {
        'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        _ => c,
    }
}

fn syllable(c: char, hepburn: bool) -> Option<String> {
    if let Some((_, text)) = LOOSE.iter().find(|(kana, _)| *kana == c) {
        return Some((*text).to_owned());
    }
    ROWS.iter().find_map(|(kana, consonant, special)| {
        let at = kana.chars().position(|k| k == c)?;
        Some(match special[at].filter(|_| hepburn) {
            Some(text) => text.to_owned(),
            None => format!("{consonant}{}", VOWELS[at]),
        })
    })
}

fn romaji(text: &str, hepburn: bool) -> String {
    let chars: Vec<char> = text.chars().map(hiragana).collect();
    let mut out = String::new();
    let mut double = false;
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if c == 'っ' {
            double = true;
            at += 1;
            continue;
        }
        let glide = chars.get(at + 1).and_then(|next| match next {
            'ゃ' => Some("a"),
            'ゅ' => Some("u"),
            'ょ' => Some("o"),
            _ => None,
        });
        let piece = match (syllable(c, hepburn), glide) {
            (Some(base), Some(vowel)) if base.ends_with('i') && base.len() > 1 => {
                at += 1;
                let stem = &base[..base.len() - 1];
                if matches!(stem, "sh" | "ch" | "j") {
                    format!("{stem}{vowel}")
                } else {
                    format!("{stem}y{vowel}")
                }
            }
            (Some(base), _) => base,
            (None, _) => c.to_string(),
        };
        if double {
            out.extend(piece.chars().next());
            double = false;
        }
        out.push_str(&piece);
        at += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{call, callable, calling, candidates, complete, find, handle, pending, spans};

    #[test]
    fn kana_names_match_romaji_and_hiragana() {
        use super::matches;
        for query in ["n", "ny", "nya", "にゃ", "ニャ", "ニャーニ"] {
            assert!(matches(query, "ニャーニャー"), "{query}");
        }
        for (name, queries) in [
            ("しかも", ["shi", "si", "し"]),
            ("じめじめ", ["ji", "zi", "ジ"]),
            ("つかぬ", ["tsu", "tu", "ツ"]),
            ("フワフワ", ["fu", "hu", "ふ"]),
            ("あった", ["att", "atta", "あっ"]),
        ] {
            for query in queries {
                assert!(matches(query, name), "{query} {name}");
            }
        }
        assert!(matches("q7", "q7xk2mvp"));
        assert!(!matches("m", "ニャーニャー"));
        assert!(!matches("あ", "ニャーニャー"));
    }

    #[test]
    fn spans_cover_each_written_handle() {
        let body = "@q7xk2mvp と @q7xk w3 @q7";
        assert_eq!(
            spans(body, &["q7xk", "q7xk2mvp", "w3"]),
            [(0..9, 1), (14..19, 0)]
        );
    }

    use crate::model::Person;

    fn person(id: &str, name: &str) -> Person {
        Person {
            id: id.into(),
            name: name.into(),
            is_self: false,
            note: String::new(),
            created_at: 0,
            updated_at: 0,
            workspace_ids: Vec::new(),
        }
    }

    fn people() -> Vec<Person> {
        vec![
            person("a", "zcqb7stw"),
            person("b", "zcqb7stw n3vypxli"),
            person("c", "Epjomkef"),
        ]
    }

    #[test]
    fn handle_drops_spaces() {
        assert_eq!(handle("zcqb7stw n3vypxli"), "zcqb7stwn3vypxli");
        assert_eq!(handle(" A\u{3000}B "), "AB");
    }

    #[test]
    fn finds_known_names_once_in_order() {
        let people = people();
        assert_eq!(
            find("@Epjomkef と @zcqb7stw にお願い。@Epjomkef", &people),
            ["c", "a"]
        );
        assert_eq!(find("@zcqb7stwn3vypxli さん", &people), ["b"]);
        assert!(find("@mjqq5dfm @ 始めて人", &people).is_empty());
        assert!(find("", &people).is_empty());
    }

    #[test]
    fn every_mention_is_found() {
        let many: Vec<Person> = (0..60)
            .map(|i| person(&format!("p{i:02}"), &format!("人{i:02}し")))
            .collect();
        let body: String = many.iter().map(|p| format!("@{} ", p.name)).collect();
        assert_eq!(find(&body, &many).len(), 60);
    }

    #[test]
    fn pending_mention_at_the_end() {
        assert_eq!(pending("確認 @見当"), Some((7, "見当")));
        assert_eq!(pending("@"), Some((0, "")));
        assert_eq!(pending("（＠e"), Some((3, "e")));
        assert_eq!(pending("見当、@e"), Some((9, "e")));
        assert_eq!(pending("確認 @zcqb7stw お願い"), None);
        assert_eq!(pending("a@b"), None);
        assert_eq!(pending("なし"), None);
    }

    #[test]
    fn candidates_list_people_by_name_and_then_bots() {
        use super::Named::{Bot, Person};
        let names = [
            Bot("えて"),
            Person("zcqb7stw n3vypxli"),
            Person("zcqb7stw"),
            Person("Epjomkef"),
            Bot("AI bot"),
        ];
        assert_eq!(candidates("@", &names), [3, 2, 1, 0, 4]);
        assert_eq!(candidates("見当 @zcq", &names), [2, 1]);
        for text in ["@e", "@E", "＠e", "見当、@e"] {
            assert_eq!(candidates(text, &names), [3, 0], "{text}");
        }
        assert_eq!(candidates("@エ", &names), [3, 0]);
        assert!(candidates("@mjq", &names).is_empty());
        assert!(candidates("見当", &names).is_empty());
    }

    #[test]
    fn complete_replaces_the_pending_part() {
        assert_eq!(
            complete("確認 @さ", "zcqb7stw n3vypxli"),
            "確認 @zcqb7stwn3vypxli "
        );
        assert_eq!(complete("見当、＠e", "えて"), "見当、@えて ");
        assert_eq!(complete("なし", "えて"), "なし");
    }

    #[test]
    fn a_skill_is_called_with_a_slash_at_the_start_of_a_word() {
        assert_eq!(calling("/q7"), Some((0, "q7")));
        assert_eq!(calling("見当 ／"), Some((7, "")));
        assert_eq!(calling("q7/xk"), None);
        assert_eq!(calling("/q7xk2mvp "), None);
        let names = ["q7xk2mvp", "n3 vy"];
        assert_eq!(callable("/", &names), [0, 1]);
        assert_eq!(callable("/n3v", &names), [1]);
        assert!(callable("見当", &names).is_empty());
        assert_eq!(call("見当 /n3", names[1]), "見当 /n3vy ");
    }
}
