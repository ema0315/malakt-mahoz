use malakt_core::Store;
use malakt_words::{say, Fault, Tongue};

use crate::{
    discover::{Assets, Found},
    manifest::{Manifest, API_VERSION},
    shelf::Plugins,
};

pub const WORDS: &str = "words.tsv";

fn why(fault: Fault) -> &'static str {
    match fault {
        Fault::Code => say!("言語のコードを確認してください"),
        Fault::Name => say!("言語の名前を確認してください"),
        Fault::TooLarge => say!("翻訳のファイルが大きすぎます"),
        Fault::Row => say!("タブで区切った 3 列にしてください"),
        Fault::Hidden => say!("見えない文字か制御文字があります"),
        Fault::Blanks => say!("波括弧の中の名前が元の文と違います"),
        Fault::Markup => say!("元の文にないリンクか記号があります"),
        Fault::TooLong => say!("訳が長すぎます"),
    }
}

pub fn read(manifest: &Manifest, assets: &Assets) -> Result<Vec<Tongue>, String> {
    let languages = manifest.languages.iter();
    languages
        .map(|language| {
            let inline = !language.table.is_empty();
            let file = if inline { "table" } else { &language.file };
            let data = match inline {
                true => language.table.as_bytes(),
                false => assets
                    .get(file)
                    .ok_or_else(|| say!("{file} がありません", file))?,
            };
            if data.len() > malakt_words::MAX_BYTES {
                return Err(format!("{file}: {}", why(Fault::TooLarge)));
            }
            let table = std::str::from_utf8(data)
                .map_err(|_| say!("{name} が UTF-8 ではありません", name = file))?;
            Tongue::read(&language.id, &language.title, table).map_err(|faults| {
                let lines = faults.into_iter().map(|(line, fault)| match line {
                    0 => format!("{file}: {}", why(fault)),
                    _ => say!("{file} の {line} 行目: {why}", file, line, why = why(fault)),
                });
                lines.collect::<Vec<_>>().join("\n")
            })
        })
        .collect()
}

fn offered(plugins: &Plugins) -> Vec<Tongue> {
    let active = plugins.active();
    let packs = active.filter(|found| !found.manifest.languages.is_empty());
    let read = |found: &Found| read(&found.manifest, &found.assets).unwrap_or_default();
    packs.flat_map(read).collect()
}

pub fn speak(store: &Store, plugins: &Plugins, locale: Option<&str>, open: bool) -> bool {
    let added = malakt_words::offer(offered(plugins));
    malakt_core::settings::speak(store, locale, &added, open)
}

pub fn speak_own(store: &Store, locale: Option<&str>) -> bool {
    let open = malakt_words::ENGLISH_IS_OPEN;
    let plugins = match open {
        true => crate::shelf::load(store),
        false => Plugins::default(),
    };
    speak(store, &plugins, locale, open)
}

pub fn started(code: &str, name: &str) -> Result<[(&'static str, String); 2], String> {
    Tongue::read(code, name, "").map_err(|faults| why(faults[0].1).to_owned())?;
    let name = serde_json::Value::from(name);
    let about = format!(
        "id = \"language-{code}\"\nname = {name}\nversion = \"1\"\napi = {API_VERSION}\n\n[[languages]]\nid = \"{code}\"\ntitle = {name}\nfile = \"{WORDS}\"\n"
    );
    Ok([
        (crate::manifest::FILE, about),
        (WORDS, malakt_words::template()),
    ])
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use malakt_words::{choose, Lang, Shown};

    use super::*;
    use crate::{
        discover::{discover, Folder, Source},
        shelf::{change, load_own, State},
        ShelfChange,
    };

    fn plugin(root: &Path, code: &str, table: &str) -> std::path::PathBuf {
        let dir = root.join(code);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, text) in started(code, "Q7xk2mvp").unwrap() {
            std::fs::write(dir.join(file), text).unwrap();
        }
        std::fs::write(dir.join(WORDS), table).unwrap();
        dir
    }

    fn problem(root: &Path) -> String {
        let folder = Folder {
            path: root.to_owned(),
            from: Source::Setting,
        };
        let found = discover(&[folder]);
        assert!(found.plugins.is_empty());
        found.problems[0].text.clone()
    }

    #[test]
    fn a_language_is_offered_only_while_its_plugin_is_on_and_unchanged() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let dir = plugin(root.path(), "fr", "一覧\tList\tQ7xk2mvp\n");
        let shelf = |store: &Store| load_own(store, Some(root.path().to_owned()), Vec::new());
        let now = shelf(&store);
        assert!(offered(&now).is_empty());
        let hash = now.found.plugins[0].hash.clone();
        change(&mut store, &now, ShelfChange::Enable { hash }).unwrap();
        let now = shelf(&store);
        let tongues = offered(&now);
        assert_eq!(tongues[0].code, "fr");
        std::fs::write(dir.join(WORDS), "一覧\tList\tK3vn8rtc\n").unwrap();
        let now = shelf(&store);
        assert_eq!(now.state(&now.found.plugins[0]), State::Changed);
        assert!(offered(&now).is_empty());
    }

    #[test]
    fn a_started_plugin_is_read_as_it_is() {
        let [(_, about), (_, table)] = started("pt-br", "Q7\"xk2mvp").unwrap();
        let manifest = Manifest::parse(&about).unwrap();
        assert!(manifest.is_pack());
        assert_eq!(manifest.languages[0].title, "Q7\"xk2mvp");
        let assets = Assets::from([(WORDS.to_owned(), table.as_bytes().into())]);
        let tongues = read(&manifest, &assets).unwrap();
        let shown = choose(Some("pt-br"), None, &malakt_words::offer(tongues), true);
        malakt_words::showing(shown, || assert_eq!(say!("一覧"), "List"));
        assert_eq!(shown.lang(), Lang::En);
        assert!(matches!(shown, Shown::Added(_)));
        assert!(started("../q7xk2mvp", "Q7xk2mvp").is_err());
    }

    #[test]
    fn a_language_is_written_in_one_file_too() {
        let root = tempfile::tempdir().unwrap();
        let dir = plugin(root.path(), "fr", "");
        let [(_, about), _] = started("fr", "Q7xk2mvp").unwrap();
        let one =
            |row: &str| about.replace("file = \"words.tsv\"", &format!("table = '''\n{row}\n'''"));
        std::fs::remove_file(dir.join(WORDS)).unwrap();
        std::fs::write(dir.join("plugin.toml"), one("一覧\tList\tQ7")).unwrap();
        let folder = Folder {
            path: root.path().to_owned(),
            from: Source::Setting,
        };
        let found = discover(&[folder]).plugins.remove(0);
        let tongue = read(&found.manifest, &found.assets).unwrap().remove(0);
        let shown = malakt_words::offer(vec![tongue])[0];
        malakt_words::showing(Shown::Added(shown), || assert_eq!(say!("一覧"), "Q7"));
        std::fs::write(dir.join("plugin.toml"), one("一覧\tList\t<q7>")).unwrap();
        assert!(problem(root.path()).contains("table の 1 行目"));
        let both = about.replace("file =", "table = \"q7\"\nfile =");
        assert!(Manifest::parse(&both).is_err());
    }

    #[test]
    fn a_wrong_table_is_reported_with_its_line() {
        let root = tempfile::tempdir().unwrap();
        plugin(
            root.path(),
            "fr",
            "一覧\tList\tq7\n一覧\tList\tq7\u{1b}[2J\n",
        );
        let text = problem(root.path());
        assert!(text.contains("words.tsv の 2 行目"), "{text}");
    }

    #[test]
    fn a_table_that_is_not_text_is_reported() {
        let root = tempfile::tempdir().unwrap();
        let dir = plugin(root.path(), "fr", "");
        std::fs::write(dir.join(WORDS), [0xff, 0xfe, 0]).unwrap();
        assert!(problem(root.path()).contains("UTF-8"));
    }

    #[test]
    fn a_table_outside_the_folder_is_not_read() {
        for file in ["../words.tsv", "/words.tsv", "a\\words.tsv", ".."] {
            let [(_, about), _] = started("fr", "Q7xk2mvp").unwrap();
            let about = about.replace("\"words.tsv\"", &serde_json::json!(file).to_string());
            assert!(Manifest::parse(&about).is_err(), "{file}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_table_behind_a_link_is_not_read() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::NamedTempFile::new().unwrap();
        let dir = plugin(root.path(), "fr", "");
        std::fs::remove_file(dir.join(WORDS)).unwrap();
        std::os::unix::fs::symlink(other.path(), dir.join(WORDS)).unwrap();
        assert!(problem(root.path()).contains("words.tsv"));
    }
}
