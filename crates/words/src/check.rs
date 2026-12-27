use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
};

use super::{
    english, is_plain_text, pairs,
    shipped::{OPEN, TABLES},
    AREAS, CONTEXT, KEPT, LEFT,
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Said {
    text: String,
    context: Option<String>,
    call: String,
}

impl Said {
    fn translated(&self) -> bool {
        ["say!", "mark!", "tr"].contains(&self.call.as_str())
    }

    fn key(&self) -> String {
        match &self.context {
            Some(context) => format!("{}{CONTEXT}{context}", self.text),
            None => self.text.clone(),
        }
    }
}

fn japanese(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, 'ぁ'..='ん' | 'ァ'..='ヶ' | '一'..='龠'))
}

fn called(before: &str) -> String {
    let name = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '!';
    before[before.trim_end_matches(name).len()..].to_owned()
}

struct Reader<'a> {
    source: &'a str,
    at: usize,
    rust: bool,
    letters: bool,
    found: Vec<Said>,
}

impl Reader<'_> {
    fn byte(&self, ahead: usize) -> u8 {
        *self.source.as_bytes().get(self.at + ahead).unwrap_or(&0)
    }

    fn code(&mut self, call: String, close: Option<u8>) {
        let mut first = true;
        while self.at < self.source.len() {
            let byte = self.byte(0);
            if Some(byte) == close {
                self.at += 1;
                return;
            }
            match byte {
                b'(' | b'[' | b'{' => {
                    let inner = match byte {
                        b'(' => called(&self.source[..self.at]),
                        _ => String::new(),
                    };
                    let end = match byte {
                        b'(' => b')',
                        b'[' => b']',
                        _ => b'}',
                    };
                    self.at += 1;
                    self.code(inner, Some(end));
                }
                b'r' if self.rust && self.raw() => {}
                b'\'' if self.letters => self.letter(),
                b'"' => {
                    let slot = self.found.len();
                    let text = self.text();
                    if japanese(&text) {
                        let said = Said {
                            text,
                            context: None,
                            call: call.clone(),
                        };
                        let context = (first && said.translated())
                            .then(|| self.context())
                            .flatten();
                        self.found.insert(slot, Said { context, ..said });
                    }
                }
                _ => self.at += 1,
            }
            first &= byte.is_ascii_whitespace();
        }
    }

    fn context(&self) -> Option<String> {
        let rest = self.source[self.at..].trim_start();
        let rest = match self.rust {
            true => rest.strip_prefix(';')?,
            false => {
                let rest = rest.strip_prefix(',')?.trim_start();
                let named = rest.strip_prefix("of").map(str::trim_start);
                named.and_then(|r| r.strip_prefix(':')).unwrap_or(rest)
            }
        };
        let rest = rest.trim_start().strip_prefix('"')?;
        let (context, after) = rest.split_once('"')?;
        (!after.starts_with(" to ")).then(|| context.to_owned())
    }

    fn letter(&mut self) {
        let rest = &self.source[self.at + 1..];
        let one = match rest.starts_with('\\') {
            true => 2,
            false => rest.chars().next().map_or(1, char::len_utf8),
        };
        let closed = rest.as_bytes().get(one) == Some(&b'\'');
        self.at += if closed { one + 2 } else { 1 };
    }

    fn raw(&mut self) -> bool {
        let before = self.source[..self.at].chars().next_back();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() && c != 'b' || c == '_') {
            return false;
        }
        let rest = &self.source[self.at + 1..];
        let marks = rest.len() - rest.trim_start_matches('#').len();
        if rest.as_bytes().get(marks) != Some(&b'"') {
            return false;
        }
        let body = &rest[marks + 1..];
        let end = format!("\"{}", "#".repeat(marks));
        let length = body.find(&end).unwrap_or(body.len());
        if japanese(&body[..length]) {
            self.found.push(Said {
                text: body[..length].to_owned(),
                context: None,
                call: String::new(),
            });
        }
        self.at += 1 + marks + 1 + length + end.len();
        true
    }

    fn text(&mut self) -> String {
        let long = !self.rust && self.source[self.at..].starts_with("\"\"\"");
        let end = if long { "\"\"\"" } else { "\"" };
        self.at += end.len();
        let mut text = String::new();
        while self.at < self.source.len() && !self.source[self.at..].starts_with(end) {
            let hole = match (self.byte(0), self.byte(1)) {
                (b'\\', b'(') if !self.rust => Some(b')'),
                (b'$', b'{') if !self.rust => Some(b'}'),
                _ => None,
            };
            if let Some(close) = hole {
                self.at += 2;
                self.code(String::new(), Some(close));
                text.push('\u{fffc}');
                continue;
            }
            let c = self.source[self.at..].chars().next().unwrap_or_default();
            self.at += c.len_utf8();
            if c != '\\' {
                text.push(c);
                continue;
            }
            let c = self.source[self.at..].chars().next().unwrap_or_default();
            self.at += c.len_utf8();
            match c {
                'n' => text.push('\n'),
                '\n' => {
                    let rest = &self.source[self.at..];
                    self.at += rest.len() - rest.trim_start().len();
                }
                c => text.push(c),
            }
        }
        self.at += end.len();
        text
    }
}

fn read(source: &str, kind: &str) -> Vec<Said> {
    let source = source.replace("\r\n", "\n");
    let source = source.split("#[cfg(test)]\nmod ").next().unwrap();
    let mut reader = Reader {
        source,
        at: 0,
        rust: kind == "rs",
        letters: ["rs", "kt"].contains(&kind),
        found: Vec::new(),
    };
    while reader.at < source.len() {
        reader.code(String::new(), None);
    }
    if kind == "json" {
        for said in &mut reader.found {
            said.call = "tr".into();
        }
    }
    reader.found
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .to_owned()
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            let other = ["tests", "benches", "androidTest", "build", "target", "gh"];
            if !other.contains(&name.as_str()) {
                walk(&path, found);
            }
            continue;
        }
        let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let code = ["rs", "swift", "kt", "json"].contains(&kind);
        if code && !["tests.rs", "build.rs", "Checks.swift"].contains(&name.as_str()) {
            found.push(path);
        }
    }
}

fn sources() -> BTreeMap<String, Vec<Said>> {
    let root = root();
    let mut paths = Vec::new();
    for entry in fs::read_dir(root.join("crates")).unwrap() {
        let krate = entry.unwrap().path();
        if krate.ends_with("words") {
            continue;
        }
        for part in ["src", "ios", "android/src/main"] {
            walk(&krate.join(part), &mut paths);
        }
    }
    paths
        .into_iter()
        .map(|path| {
            let kind = path.extension().unwrap().to_str().unwrap();
            let said = read(&fs::read_to_string(&path).unwrap(), kind);
            let name = path.strip_prefix(&root).unwrap().to_string_lossy();
            (name.replace('\\', "/"), said)
        })
        .filter(|(_, said)| !said.is_empty())
        .collect()
}

fn blanks(text: &str) -> BTreeSet<&str> {
    text.split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}'))
        .map(|(name, _)| name.split('|').next().unwrap_or_default())
        .collect()
}

#[test]
fn every_japanese_text_on_the_screen_has_an_english_text() {
    let english: HashMap<&str, &str> = AREAS.iter().flat_map(|(_, t)| pairs(t)).collect();
    let left: BTreeSet<&str> = LEFT.iter().flat_map(|(_, files)| files.lines()).collect();
    let kept: BTreeSet<(&str, &str)> = KEPT.iter().flat_map(|(_, t)| pairs(t)).collect();
    let sources = sources();
    let mut without = BTreeSet::new();
    let mut bare = BTreeSet::new();
    let mut used = BTreeSet::new();
    for (file, all) in &sources {
        for said in all {
            let whole = kept.get(&(file.as_str(), "*"));
            if let Some(entry) = whole.filter(|_| file.ends_with(".json")) {
                used.insert(*entry);
            } else if said.translated() {
                let has = english.contains_key(said.key().as_str());
                if !has && !(file.ends_with(".json") && left.contains(file.as_str())) {
                    without.insert((file, said.key()));
                }
            } else if let Some(entry) = [said.text.as_str(), "*"]
                .iter()
                .find_map(|text| kept.get(&(file.as_str(), *text)))
            {
                used.insert(*entry);
            } else if !left.contains(file.as_str()) {
                bare.insert((file, &said.text));
            }
        }
    }
    assert!(without.is_empty(), "英語がない文言: {without:#?}");
    assert!(
        bare.is_empty(),
        "say! を通していない日本語。画面に出ないものは keep.tsv に入れる: {bare:#?}"
    );
    let stale: Vec<_> = kept.difference(&used).collect();
    assert!(stale.is_empty(), "keep.tsv から外す行: {stale:#?}");
    let gone: Vec<_> = left.iter().filter(|f| !sources.contains_key(**f)).collect();
    assert!(gone.is_empty(), "left.txt から外すファイル: {gone:#?}");
}

#[test]
fn the_same_japanese_has_one_english_and_the_same_blanks() {
    let mut seen: HashMap<&str, (&str, &str)> = HashMap::new();
    for (area, table) in AREAS {
        for line in table.lines() {
            assert_eq!(line.matches('\t').count(), 1, "{area}: {line}");
        }
        for (ja, en) in pairs(table) {
            assert!(!en.trim().is_empty() && !japanese(en), "{area}: {ja}");
            assert_eq!(blanks(ja), blanks(en), "{area}: {ja}");
            if let Some((other, said)) = seen.insert(ja, (area, en)) {
                assert_eq!(said, en, "{other} と {area} で英語が違う: {ja}");
            }
        }
    }
}

#[test]
fn a_text_is_read_with_the_call_around_it() {
    let rust = r##"a(say!("吾輩"), '"', mark!("猫"; "x"), r#"名"前"#, b("\"無\
            い"))"##;
    let read: Vec<_> = read(rust, "rs")
        .into_iter()
        .map(|s| (s.key(), s.call))
        .collect();
    let said = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(
        read,
        [
            said("吾輩", "say!"),
            said("猫@x", "mark!"),
            said("名\"前", ""),
            said("\"無い", "b"),
        ]
    );
}

#[test]
fn a_value_on_android_is_not_a_context() {
    let found = read(r#"tr("{n} 匹", "n" to 2)"#, "kt");
    assert_eq!(found[0].key(), "{n} 匹");
}

#[test]
fn a_text_inside_a_blank_of_a_phone_is_read_too() {
    let swift = r#"Quiet("\(tr("吾輩")) は", tr("猫", of: "x"))"#;
    let kotlin = r#"Quiet("${tr("吾輩")} は", tr("猫", "x"))"#;
    for (source, kind) in [(swift, "swift"), (kotlin, "kt")] {
        let found = read(source, kind);
        let keys: Vec<_> = found.iter().map(Said::key).collect();
        assert_eq!(keys, ["\u{fffc} は", "吾輩", "猫@x"]);
        assert_eq!(found[0].call, "Quiet");
        assert!(found[1].translated() && found[2].translated());
    }
}

#[test]
fn what_ios_shows_for_the_app_has_a_text_in_every_language() {
    let ios = root().join("crates/mobile/ios");
    for folder in ["en.lproj", "ko.lproj", "zh-Hans.lproj", "zh-Hant.lproj"] {
        texts_fit(&ios, folder);
    }
}

fn texts_fit(ios: &Path, folder: &str) {
    let told = |name: &str| fs::read_to_string(ios.join(folder).join(name)).unwrap();
    let keys = |text: &str| -> BTreeSet<String> {
        text.lines()
            .filter_map(|line| line.strip_prefix('"')?.split_once("\" = \""))
            .filter(|(_, told)| told.ends_with("\";") && told.len() > 2)
            .map(|(key, _)| key.to_owned())
            .collect()
    };
    let plist = fs::read_to_string(ios.join("Info.plist")).unwrap();
    let asked: BTreeSet<String> = plist
        .split("<key>")
        .filter_map(|rest| rest.split_once("</key>"))
        .map(|(key, _)| key.to_owned())
        .filter(|key| key.ends_with("UsageDescription"))
        .collect();
    assert_eq!(asked, keys(&told("InfoPlist.strings")));
    let shortcut: BTreeSet<String> = KEPT
        .iter()
        .flat_map(|(_, kept)| pairs(kept))
        .filter(|(file, _)| *file == "crates/mobile/ios/Shortcut.swift")
        .map(|(_, text)| {
            text.replacen('\u{fffc}', "${bot}", 1)
                .replacen('\u{fffc}', "${text}", 1)
        })
        .collect();
    assert_eq!(shortcut, keys(&told("Localizable.strings")));
}

#[test]
fn a_shipped_translation_fits_the_japanese_it_translates() {
    for (code, _, areas) in TABLES {
        let mut seen: HashMap<&str, &str> = HashMap::new();
        for (area, table) in *areas {
            for line in table.lines() {
                assert_eq!(line.matches('\t').count(), 1, "{code}/{area}: {line}");
            }
            for (ja, told) in pairs(table) {
                let at = format!("{code}/{area}: {ja}");
                assert!(english().contains_key(ja), "{at}");
                assert!(!told.trim().is_empty(), "{at}");
                assert!(is_plain_text(told), "{at}");
                let text = ja.split(CONTEXT).next().unwrap();
                assert_eq!(blanks(text), blanks(told), "{at}");
                if let Some(said) = seen.insert(ja, told) {
                    assert_eq!(said, told, "{at}");
                }
            }
        }
    }
}

#[test]
fn an_open_language_translates_every_text() {
    for code in OPEN {
        let (_, _, areas) = TABLES.iter().find(|one| one.0 == *code).unwrap();
        let told: BTreeSet<&str> = areas
            .iter()
            .flat_map(|(_, table)| pairs(table))
            .map(|(ja, _)| ja)
            .collect();
        let missing: Vec<_> = english().keys().filter(|ja| !told.contains(*ja)).collect();
        assert!(missing.is_empty(), "{code}: {missing:#?}");
    }
}
