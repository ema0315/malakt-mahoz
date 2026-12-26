use std::{
    cell::Cell,
    collections::HashMap,
    fmt::Display,
    sync::{
        atomic::{AtomicU8, Ordering},
        OnceLock,
    },
};

#[cfg(test)]
mod check;
#[cfg(test)]
mod tests;

pub const ENGLISH_IS_OPEN: bool = option_env!("MALAKT_ENGLISH").is_some();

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

pub fn choose(saved: Option<&str>, locale: Option<&str>, open: bool) -> Lang {
    if !open {
        return Lang::Ja;
    }
    saved
        .and_then(Lang::from_code)
        .or(locale.map(Lang::of_locale))
        .unwrap_or(Lang::Ja)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    pub code: String,
    pub name: String,
}

pub fn languages() -> Vec<Language> {
    [(Lang::Ja, "日本語"), (Lang::En, "English")]
        .map(|(lang, name)| Language {
            code: lang.code().to_owned(),
            name: name.to_owned(),
        })
        .into()
}

pub fn open() -> bool {
    ENGLISH_IS_OPEN || WITHIN.get().is_some()
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub fn os_locale() -> Option<String> {
    sys_locale::get_locale()
}

static SHOWN: AtomicU8 = AtomicU8::new(Lang::Ja as u8);

thread_local! {
    static WITHIN: Cell<Option<Lang>> = const { Cell::new(None) };
}

pub fn show(lang: Lang) {
    SHOWN.store(lang as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    WITHIN.get().unwrap_or_else(|| {
        if SHOWN.load(Ordering::Relaxed) == Lang::En as u8 {
            Lang::En
        } else {
            Lang::Ja
        }
    })
}

pub fn within<T>(lang: Lang, run: impl FnOnce() -> T) -> T {
    struct Back(Option<Lang>);
    impl Drop for Back {
        fn drop(&mut self) {
            WITHIN.set(self.0);
        }
    }
    let _back = Back(WITHIN.replace(Some(lang)));
    run()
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

pub fn tell(ja: &str) -> &str {
    match lang() {
        Lang::Ja => ja,
        Lang::En => english().get(ja).copied().unwrap_or(ja),
    }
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
    ends && letters.chars().filter(char::is_ascii_alphabetic).count() >= LETTERS
}

pub fn is_english_text(line: &str) -> bool {
    english()
        .values()
        .filter_map(|text| text.lines().next())
        .any(|text| fits(text, line))
}

pub fn tell_of(ja: &'static str, context: &str) -> &'static str {
    match lang() {
        Lang::Ja => ja,
        Lang::En => english()
            .get(format!("{ja}{CONTEXT}{context}").as_str())
            .copied()
            .unwrap_or_else(|| tell(ja)),
    }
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

#[doc(hidden)]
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

#[doc(hidden)]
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

#[doc(hidden)]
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
