use std::{
    collections::{BTreeSet, HashMap},
    sync::{PoisonError, RwLock},
};

use super::{english, pairs, shipped, AREAS};

pub const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_NAME: usize = 60;
const FAULTS: usize = 5;
const FIXED: &str = include_str!("../fixed.txt");
const GUARDED: &[&str] = &[
    "削除",
    "消去",
    "消し",
    "消え",
    "消す",
    "破棄",
    "戻せ",
    "取り消",
    "上書き",
    "許可",
    "拒否",
    "閲覧のみ",
    "権限",
    "承認",
    "認証",
    "信頼",
    "パスキー",
    "パスワード",
    "ロック",
    "アクセスキー",
    "API キー",
    "サインイン",
    "ログイン",
    "証明書",
    "プラグイン",
    "を読み込めませんでした",
    "Slack が断りました",
    "ますか",
    "ですか",
    "？",
];
const MARKUP: &[&str] = &["<", ">", "[", "]", "`", "\\", "://", "www.", "mailto:"];

#[derive(Debug, PartialEq, Eq)]
pub struct Tongue {
    pub code: String,
    pub name: String,
    pub(crate) words: HashMap<&'static str, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Code,
    Name,
    TooLarge,
    Row,
    Hidden,
    Blanks,
    Markup,
    TooLong,
}

pub fn is_code(code: &str) -> bool {
    let mut parts = code.split('-');
    let first = parts.next().unwrap_or_default();
    (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_lowercase())
        && !["ja", "en"].contains(&first)
        && code.len() <= 20
        && parts.all(|part| {
            (2..=8).contains(&part.len())
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}' | '\u{200e}' | '\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
            | '\u{e000}'..='\u{f8ff}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}'
            | '\u{fff0}'..='\u{ffff}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{10ffff}')
}

fn has_hidden(text: &str) -> bool {
    let all: Vec<char> = text.chars().collect();
    all.iter().enumerate().any(|(at, c)| match c {
        '\u{200c}' | '\u{200d}' => {
            let joins = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() && !c.is_ascii());
            let before = all[..at].iter().rfind(|c| !is_mark(**c));
            !(joins(before) && joins(all.get(at + 1)))
        }
        c => is_hidden(*c),
    })
}

fn is_mark(c: char) -> bool {
    matches!(c, '\u{900}'..='\u{dff}') && !c.is_alphanumeric()
}

pub fn without_hidden(text: &str) -> String {
    let shown = |c: char| match c != '\n' && is_hidden(c) {
        true => '\u{fffd}',
        false => c,
    };
    text.chars().map(shown).collect()
}

pub fn is_plain_text(text: &str) -> bool {
    text.split('\n')
        .all(|line| !has_hidden(&line.replace(['\t', '\u{fe0f}'], "")))
}

pub fn is_plain_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.trim() == name
        && name.chars().count() <= MAX_NAME
        && !has_hidden(name)
        && !MARKUP.iter().any(|mark| name.contains(mark))
        && !["日本語", "english", "japanese"].contains(&name.to_lowercase().as_str())
}

type Blanks<'a> = (BTreeSet<&'a str>, BTreeSet<&'a str>);

fn blanks(text: &str) -> Option<Blanks<'_>> {
    let (mut plain, mut counted) = Blanks::default();
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        let inside = rest[at..].strip_prefix('{')?;
        let (inside, after) = inside.split_once('}')?;
        let parts: Vec<&str> = inside.split('|').collect();
        match parts[..] {
            _ if inside.contains('{') => return None,
            [name] => plain.insert(name),
            [name, _, _] => counted.insert(name),
            _ => return None,
        };
        rest = after;
    }
    Some((plain, counted))
}

fn fits_the_blanks(ja: &str, en: &str, told: &str) -> bool {
    let (Some(ja), Some(en)) = (blanks(ja), blanks(en)) else {
        return ja == told || en == told;
    };
    let Some(told) = blanks(told) else {
        return false;
    };
    let known = |name: &&str| ja.0.contains(name) || ja.1.contains(name);
    told.0.iter().chain(&told.1).all(known)
        && ja.0.intersection(&en.0).all(|name| told.0.contains(name))
        && ja
            .0
            .iter()
            .all(|name| told.0.contains(name) || told.1.contains(name))
}

pub fn is_fixed(key: &str) -> bool {
    let ja = key.split(super::CONTEXT).next().unwrap_or(key);
    GUARDED.iter().any(|word| ja.contains(word))
        || FIXED.lines().any(|line| line.replace("\\n", "\n") == ja)
}

fn fault(ja: &str, en: &str, told: &str) -> Option<Fault> {
    let ja = ja.split(super::CONTEXT).next().unwrap_or(ja);
    let kept = |mark: &str| ja.contains(mark) || en.contains(mark);
    let breaks = |text: &str| text.matches('\n').count();
    if has_hidden(&told.replace('\n', "")) || breaks(told) > breaks(ja).max(breaks(en)) {
        return Some(Fault::Hidden);
    }
    if !fits_the_blanks(ja, en, told) {
        return Some(Fault::Blanks);
    }
    let lower = told.to_lowercase();
    if MARKUP
        .iter()
        .any(|mark| lower.contains(mark) && !kept(mark))
    {
        return Some(Fault::Markup);
    }
    let links = |text: &str| -> BTreeSet<String> {
        text.split_whitespace()
            .filter(|word| word.contains("://"))
            .map(str::to_owned)
            .collect()
    };
    if links(told)
        .iter()
        .any(|link| !ja.contains(link.as_str()) && !en.contains(link.as_str()))
    {
        return Some(Fault::Markup);
    }
    let long = ja.chars().count().max(en.chars().count()) * 4 + 40;
    (told.chars().count() > long).then_some(Fault::TooLong)
}

fn unquoted(cell: &str) -> String {
    let inside = cell.strip_prefix('"').and_then(|c| c.strip_suffix('"'));
    match inside.filter(|c| c.contains("\"\"") && !c.replace("\"\"", "").contains('"')) {
        Some(inside) => inside.replace("\"\"", "\""),
        None => cell.to_owned(),
    }
}

impl Tongue {
    pub fn read(code: &str, name: &str, table: &str) -> Result<Tongue, Vec<(usize, Fault)>> {
        let whole = [
            (!is_code(code), Fault::Code),
            (!is_plain_name(name), Fault::Name),
            (table.len() > MAX_BYTES, Fault::TooLarge),
        ];
        if let Some((_, fault)) = whole.into_iter().find(|(bad, _)| *bad) {
            return Err(vec![(0, fault)]);
        }
        let mut words = HashMap::new();
        let mut faults = Vec::new();
        let table = table.strip_prefix('\u{feff}').unwrap_or(table);
        for (at, line) in table.lines().enumerate() {
            if faults.len() == FAULTS {
                break;
            }
            let cells: Vec<&str> = line.split('\t').collect();
            let (key, told) = match cells[..] {
                [key, _, told] => (unquoted(key), unquoted(told)),
                [_, _] => continue,
                [only] if only.trim().is_empty() => continue,
                _ => {
                    faults.push((at + 1, Fault::Row));
                    continue;
                }
            };
            let key = key.replace("\\n", "\n");
            let told = told.trim_end_matches(' ').replace("\\n", "\n");
            let Some((ja, en)) = english().get_key_value(key.as_str()) else {
                continue;
            };
            if told.trim().is_empty() || is_fixed(ja) {
                continue;
            }
            match fault(ja, en, &told) {
                Some(fault) => faults.push((at + 1, fault)),
                None => {
                    words.insert(*ja, told);
                }
            }
        }
        match faults.is_empty() {
            true => Ok(Tongue {
                code: code.to_owned(),
                name: name.to_owned(),
                words,
            }),
            false => Err(faults),
        }
    }

    pub fn whole(&'static self) -> HashMap<&'static str, &'static str> {
        let mut all = english().clone();
        all.extend(self.words.iter().map(|(ja, told)| (*ja, told.as_str())));
        all
    }
}

pub fn template() -> String {
    let mut seen = BTreeSet::new();
    let mut made = String::new();
    for (ja, en) in AREAS.iter().flat_map(|(_, table)| pairs(table)) {
        if !is_fixed(ja) && seen.insert(ja) {
            let line = |text: &str| text.replace('\n', "\\n");
            made += &format!("{}\t{}\t\n", line(ja), line(en));
        }
    }
    made
}

static KNOWN: RwLock<Vec<&'static Tongue>> = RwLock::new(Vec::new());
static OFFERED: RwLock<Vec<&'static Tongue>> = RwLock::new(Vec::new());

fn keep(tongue: Tongue) -> &'static Tongue {
    let mut known = KNOWN.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(same) = known.iter().find(|one| ***one == tongue) {
        return same;
    }
    let kept: &'static Tongue = Box::leak(Box::new(tongue));
    known.push(kept);
    kept
}

pub fn offer(tongues: Vec<Tongue>) -> Vec<&'static Tongue> {
    let mut made: Vec<&'static Tongue> = Vec::new();
    for tongue in tongues {
        if !made.iter().any(|one| one.code == tongue.code) {
            made.push(keep(tongue));
        }
    }
    *OFFERED.write().unwrap_or_else(PoisonError::into_inner) = made;
    offered()
}

pub fn offered() -> Vec<&'static Tongue> {
    let added = OFFERED.read().unwrap_or_else(PoisonError::into_inner);
    shipped::beside(shipped::open(), &added)
}
