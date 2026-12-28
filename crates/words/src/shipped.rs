use std::sync::OnceLock;

use super::{pairs, Lang, Shown, Tongue};

pub(crate) const OPEN: &[&str] = &["ko", "zh-hans", "zh-hant"];

macro_rules! shipped {
    ($($code:literal $name:literal),+ $(,)?) => {
        pub(crate) const TABLES: &[(&str, &str, &[(&str, &str)])] = &[$((
            $code,
            $name,
            shipped!(@areas $code:
                "common", "pc-main", "pc-bot", "pc-bot-settings", "pc-browser", "pc-settings",
                "pc-windows", "pc-rest", "ios-tasks", "ios-bot", "ios-settings", "android-tasks",
                "android-bot", "android-settings", "phone", "screens", "screens-settings",
                "core-emoji", "core-tasks", "core-store", "core-rest", "ai-tools", "ai-service",
                "ai-watch", "outside", "terminal", "languages",
                "greetings",
            ),
        )),+];
    };
    (@areas $code:literal: $($area:literal),+ $(,)?) => {
        &[$(($area, include_str!(concat!("../", $code, "/", $area, "/words.tsv")))),+]
    };
}

shipped!("ko" "한국어", "zh-hans" "简体中文", "zh-hant" "繁體中文");

fn all() -> &'static [Tongue] {
    static ALL: OnceLock<Vec<Tongue>> = OnceLock::new();
    ALL.get_or_init(|| {
        let made = TABLES.iter().map(|(code, name, areas)| Tongue {
            code: (*code).to_owned(),
            name: (*name).to_owned(),
            words: areas
                .iter()
                .flat_map(|(_, table)| pairs(table))
                .map(|(ja, told)| (ja, told.to_owned()))
                .collect(),
        });
        made.collect()
    })
}

pub(crate) fn open() -> impl Iterator<Item = &'static Tongue> {
    all().iter().filter(|one| OPEN.contains(&one.code.as_str()))
}

pub(crate) fn beside(
    own: impl Iterator<Item = &'static Tongue>,
    added: &[&'static Tongue],
) -> Vec<&'static Tongue> {
    let mut made: Vec<&'static Tongue> = own.collect();
    let new = added.iter().filter(|one| {
        let code = &one.code;
        !made.iter().any(|built| built.code == *code)
    });
    let new: Vec<_> = new.copied().collect();
    made.extend(new);
    made
}

pub fn every() -> impl Iterator<Item = Shown> {
    let built_in = [Shown::BuiltIn(Lang::Ja), Shown::BuiltIn(Lang::En)];
    built_in.into_iter().chain(all().iter().map(Shown::Added))
}
