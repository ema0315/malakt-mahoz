use std::{
    cell::Cell,
    collections::HashMap,
    fmt::Display,
    future::Future,
    sync::{OnceLock, PoisonError, RwLock},
};

#[cfg(not(any(target_os = "ios", target_os = "android")))]
use std::sync::atomic::{AtomicBool, Ordering};

mod added;
#[cfg(test)]
mod check;
mod shipped;
#[cfg(test)]
mod tests;

pub use added::{
    is_code, is_fixed, is_plain_name, is_plain_text, offer, offered, template, without_hidden,
    Fault, Tongue, MAX_BYTES,
};
pub use shipped::every;

const CONTEXT: char = '@';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Lang {
    Ja,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Ja => "ja",
            Lang::En => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "ja" => Some(Lang::Ja),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    pub fn of_locale(locale: &str) -> Self {
        let language = locale.split(['-', '_', '.']).next().unwrap_or_default();
        if language.eq_ignore_ascii_case("ja") {
            Lang::Ja
        } else {
            Lang::En
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    BuiltIn(Lang),
    Added(&'static Tongue),
}

impl Shown {
    pub fn code(self) -> &'static str {
        match self {
            Shown::BuiltIn(lang) => lang.code(),
            Shown::Added(tongue) => &tongue.code,
        }
    }

    pub fn lang(self) -> Lang {
        match self {
            Shown::BuiltIn(lang) => lang,
            Shown::Added(_) => Lang::En,
        }
    }
}

pub fn choose(saved: Option<&str>, locale: Option<&str>, added: &[&'static Tongue]) -> Shown {
    let of_code = |code: &str| {
        let tongue = added.iter().find(|one| one.code == code);
        let built_in = Lang::from_code(code).map(Shown::BuiltIn);
        built_in.or(tongue.map(|one| Shown::Added(one)))
    };
    let of_locale = |locale: &str| {
        let whole = locale.split('.').next().unwrap_or_default();
        let whole = whole.replace('_', "-").to_lowercase();
        let ends = whole.match_indices('-').map(|(at, _)| at);
        let mut ends: Vec<usize> = ends.chain([whole.len()]).collect();
        ends.reverse();
        let near = ends.into_iter().find_map(|end| of_code(&whole[..end]));
        near.or_else(|| of_chinese(&whole).and_then(of_code))
            .unwrap_or(Shown::BuiltIn(Lang::of_locale(locale)))
    };
    saved
        .and_then(of_code)
        .or(locale.map(of_locale))
        .unwrap_or(Shown::BuiltIn(Lang::Ja))
}

fn of_chinese(locale: &str) -> Option<&'static str> {
    let mut parts = locale.split('-');
    (parts.next() == Some("zh")).then(|| {
        let traditional = parts.any(|part| ["hant", "tw", "hk", "mo"].contains(&part));
        match traditional && !locale.contains("hans") {
            true => "zh-hant",
            false => "zh-hans",
        }
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    pub code: String,
    pub name: String,
}

pub fn languages() -> Vec<Language> {
    let named = |code: &str, name: &str| Language {
        code: code.to_owned(),
        name: name.to_owned(),
    };
    let added = offered().into_iter();
    [named("ja", "日本語"), named("en", "English")]
        .into_iter()
        .chain(added.map(|one| named(&one.code, &one.name)))
        .collect()
}

pub fn grown() -> bool {
    languages().len() > 2 + shipped::open().count()
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
static FOLLOWS_THE_OS: AtomicBool = AtomicBool::new(false);

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub fn follow_the_os() {
    FOLLOWS_THE_OS.store(true, Ordering::Relaxed);
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub fn os_locale() -> Option<String> {
    let follows = FOLLOWS_THE_OS.load(Ordering::Relaxed);
    follows.then(sys_locale::get_locale).flatten()
}

static SHOWN: RwLock<Shown> = RwLock::new(Shown::BuiltIn(Lang::Ja));

thread_local! {
    static WITHIN: Cell<Option<Shown>> = const { Cell::new(None) };
}

pub fn show(shown: Shown) -> bool {
    let mut now = SHOWN.write().unwrap_or_else(PoisonError::into_inner);
    std::mem::replace(&mut *now, shown) != shown
}

pub fn shown() -> Shown {
    WITHIN
        .get()
        .unwrap_or_else(|| *SHOWN.read().unwrap_or_else(PoisonError::into_inner))
}

pub fn lang() -> Lang {
    shown().lang()
}

pub fn counts_months(shown: Shown) -> bool {
    matches!(shown.code(), "ja" | "ko" | "zh-hans" | "zh-hant")
}

pub fn script_fonts(shown: Shown) -> &'static [&'static str] {
    match shown.code() {
        "zh-hans" => &[
            "PingFang SC",
            "Microsoft YaHei UI",
            "Noto Sans CJK SC",
            "Noto Sans SC",
        ],
        "zh-hant" => &[
            "PingFang TC",
            "Microsoft JhengHei UI",
            "Noto Sans CJK TC",
            "Noto Sans TC",
        ],
        "ko" => &[
            "Apple SD Gothic Neo",
            "Malgun Gothic",
            "Noto Sans CJK KR",
            "Noto Sans KR",
        ],
        _ => &[],
    }
}

pub fn within<T>(lang: Lang, run: impl FnOnce() -> T) -> T {
    showing(Shown::BuiltIn(lang), run)
}

pub fn built_in<T>(run: impl FnOnce() -> T) -> T {
    within(lang(), run)
}

#[derive(Debug, Clone, Copy)]
pub struct Held(Option<Shown>);

pub fn held() -> Held {
    Held(WITHIN.get())
}

impl Held {
    pub fn run<T>(self, run: impl FnOnce() -> T) -> T {
        match self.0 {
            Some(shown) => showing(shown, run),
            None => run(),
        }
    }

    pub async fn during<F: Future>(self, run: F) -> F::Output {
        let mut run = std::pin::pin!(run);
        std::future::poll_fn(|cx| self.run(|| run.as_mut().poll(cx))).await
    }
}

pub fn showing<T>(shown: Shown, run: impl FnOnce() -> T) -> T {
    held_to(Some(shown), run)
}

pub fn on_screen<T>(run: impl FnOnce() -> T) -> T {
    held_to(None, run)
}

fn held_to<T>(shown: Option<Shown>, run: impl FnOnce() -> T) -> T {
    struct Back(Option<Shown>);
    impl Drop for Back {
        fn drop(&mut self) {
            WITHIN.set(self.0);
        }
    }
    let _back = Back(WITHIN.replace(shown));
    run()
}

pub fn asked(code: Option<&str>) -> Shown {
    code.map_or_else(shown, |code| choose(Some(code), Some(code), &offered()))
}

macro_rules! areas {
    ($($name:literal),+ $(,)?) => {
        const AREAS: &[(&str, &str)] =
            &[$(($name, include_str!(concat!("../en/", $name, "/words.tsv")))),+];
        #[cfg(test)]
        const KEPT: &[(&str, &str)] =
            &[$(($name, include_str!(concat!("../en/", $name, "/keep.tsv")))),+];
        #[cfg(test)]
        const LEFT: &[(&str, &str)] =
            &[$(($name, include_str!(concat!("../en/", $name, "/left.txt")))),+];
    };
}

areas!(
    "common",
    "pc-main",
    "pc-bot",
    "pc-bot-settings",
    "pc-browser",
    "pc-settings",
    "pc-windows",
    "pc-rest",
    "ios-tasks",
    "ios-bot",
    "ios-settings",
    "android-tasks",
    "android-bot",
    "android-settings",
    "phone",
    "screens",
    "screens-settings",
    "core-emoji",
    "core-tasks",
    "core-store",
    "core-rest",
    "ai-tools",
    "ai-service",
    "ai-watch",
    "outside",
    "terminal",
    "languages",
    "greetings",
);

fn plain(text: &'static str) -> &'static str {
    if text.contains("\\n") {
        Box::leak(text.replace("\\n", "\n").into_boxed_str())
    } else {
        text
    }
}

fn pairs(table: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    table
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(ja, en)| (plain(ja), plain(en)))
}

pub fn english() -> &'static HashMap<&'static str, &'static str> {
    static ALL: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    ALL.get_or_init(|| AREAS.iter().flat_map(|(_, table)| pairs(table)).collect())
}

fn told(key: &str) -> Option<&'static str> {
    let added = match shown() {
        Shown::BuiltIn(Lang::Ja) => return None,
        Shown::BuiltIn(Lang::En) => None,
        Shown::Added(tongue) => tongue.words.get(key),
    };
    added
        .map(String::as_str)
        .or_else(|| english().get(key).copied())
}

pub fn tell(ja: &str) -> &str {
    told(ja).unwrap_or(ja)
}

fn fits(template: &str, line: &str) -> bool {
    const LETTERS: usize = 6;
    let mut parts = template.split('{').enumerate().map(|(at, part)| match at {
        0 => part,
        _ => part.split_once('}').map_or(part, |(_, rest)| rest),
    });
    let Some(mut rest) = parts.next().and_then(|head| line.strip_prefix(head)) else {
        return false;
    };
    let mut last = None;
    let mut letters = line[..line.len() - rest.len()].to_owned();
    for part in parts {
        let Some(at) = rest.find(part) else {
            return false;
        };
        letters.push_str(part);
        rest = &rest[at + part.len()..];
        last = Some(part);
    }
    let ends = match last {
        Some(tail) => line.ends_with(tail),
        None => rest.is_empty(),
    };
    let weight = |c: char| match c.is_ascii() {
        true => usize::from(c.is_ascii_alphabetic()),
        false => 3 * usize::from(c.is_alphabetic()),
    };
    ends && letters.chars().map(weight).sum::<usize>() >= LETTERS
}

pub fn is_english_text(line: &str) -> bool {
    let added = match shown() {
        Shown::Added(tongue) => Some(tongue.words.values().map(String::as_str)),
        Shown::BuiltIn(_) => None,
    };
    let mut known = english()
        .values()
        .copied()
        .chain(added.into_iter().flatten())
        .filter_map(|text| text.lines().next());
    known.any(|text| text == line || fits(text, line))
}

pub fn tell_of(ja: &'static str, context: &str) -> &'static str {
    if shown() == Shown::BuiltIn(Lang::Ja) {
        return ja;
    }
    told(&format!("{ja}{CONTEXT}{context}")).unwrap_or_else(|| tell(ja))
}

pub fn fill(template: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut made = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(at) = rest.find(['{', '}']) {
        made.push_str(&rest[..at]);
        let mark = &rest[at..];
        if mark.starts_with("{{") || mark.starts_with("}}") {
            made.push_str(&mark[..1]);
            rest = &mark[2..];
            continue;
        }
        let Some(end) = mark.find('}').filter(|_| mark.starts_with('{')) else {
            made.push_str(&mark[..1]);
            rest = &mark[1..];
            continue;
        };
        let mut parts = mark[1..end].split('|');
        let name = parts.next().unwrap_or_default();
        match values.iter().find(|(key, _)| *key == name) {
            Some((_, value)) => {
                let value = value.to_string();
                match (parts.next(), parts.next()) {
                    (Some(one), Some(other)) => {
                        made.push_str(if value == "1" { one } else { other })
                    }
                    _ => made.push_str(&value),
                }
            }
            None => made.push_str(&mark[..=end]),
        }
        rest = &mark[end + 1..];
    }
    made.push_str(rest);
    made
}

pub const fn has_no_blank(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'{' {
            return false;
        }
        at += 1;
    }
    true
}

#[macro_export]
macro_rules! __value {
    ($name:ident) => {
        $name
    };
    ($name:ident $value:expr) => {
        $value
    };
}

#[macro_export]
macro_rules! say {
    ($ja:literal $(; $of:literal)? $(,)?) => {{
        const _: () = assert!($crate::has_no_blank($ja), "埋める値がありません");
        $crate::__told!($ja $(; $of)?)
    }};
    ($ja:literal $(; $of:literal)?, $($name:ident $(= $value:expr)?),+ $(,)?) => {{
        let _ = || ::std::format!($ja, $($name = ""),+);
        $crate::fill(
            $crate::__told!($ja $(; $of)?),
            &[$((
                ::std::stringify!($name),
                &$crate::__value!($name $($value)?) as &dyn ::std::fmt::Display,
            )),+],
        )
    }};
}

#[macro_export]
macro_rules! __told {
    ($ja:literal) => {
        $crate::tell($ja)
    };
    ($ja:literal; $of:literal) => {
        $crate::tell_of($ja, $of)
    };
}

#[macro_export]
macro_rules! mark {
    ($ja:literal) => {
        $ja
    };
}
