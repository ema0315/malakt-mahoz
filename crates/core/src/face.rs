use malakt_words::say;
use serde::{Deserialize, Serialize};

use crate::{Error, Result, Store};

pub const TIMER_KEY: &str = "timer.face";
pub const POMODORO_KEY: &str = "pomodoro.face";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Face {
    #[default]
    Ring,
    Jacket,
    Analog,
    Dots,
    Segments,
    Flip,
    Roman,
    Kanji,
    Minimal,
    Hourglass,
    Tomato,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Timer,
    Pomodoro,
}

impl Owner {
    pub fn key(self) -> &'static str {
        match self {
            Owner::Timer => TIMER_KEY,
            Owner::Pomodoro => POMODORO_KEY,
        }
    }

    pub fn faces(self) -> &'static [Face] {
        const TIMER: [Face; 10] = [
            Face::Ring,
            Face::Jacket,
            Face::Analog,
            Face::Dots,
            Face::Segments,
            Face::Flip,
            Face::Roman,
            Face::Kanji,
            Face::Minimal,
            Face::Hourglass,
        ];
        const POMODORO: [Face; 10] = [
            Face::Ring,
            Face::Jacket,
            Face::Analog,
            Face::Dots,
            Face::Segments,
            Face::Flip,
            Face::Roman,
            Face::Kanji,
            Face::Minimal,
            Face::Tomato,
        ];
        match self {
            Owner::Timer => &TIMER,
            Owner::Pomodoro => &POMODORO,
        }
    }

    pub fn names(self) -> String {
        self.faces()
            .iter()
            .map(|f| f.as_str())
            .collect::<Vec<_>>()
            .join(" / ")
    }
}

impl Face {
    pub fn as_str(self) -> &'static str {
        match self {
            Face::Ring => "ring",
            Face::Jacket => "jacket",
            Face::Analog => "analog",
            Face::Dots => "dots",
            Face::Segments => "segments",
            Face::Flip => "flip",
            Face::Roman => "roman",
            Face::Kanji => "kanji",
            Face::Minimal => "minimal",
            Face::Hourglass => "hourglass",
            Face::Tomato => "tomato",
        }
    }

    pub fn parse(text: &str) -> Option<Face> {
        const ALL: [Face; 11] = [
            Face::Ring,
            Face::Jacket,
            Face::Analog,
            Face::Dots,
            Face::Segments,
            Face::Flip,
            Face::Roman,
            Face::Kanji,
            Face::Minimal,
            Face::Hourglass,
            Face::Tomato,
        ];
        ALL.into_iter().find(|f| f.as_str() == text)
    }

    pub fn label(self) -> &'static str {
        match self {
            Face::Ring => say!("輪"),
            Face::Jacket => say!("ジャケット"),
            Face::Analog => say!("アナログ時計"),
            Face::Dots => say!("ドット"),
            Face::Segments => say!("セグメント"),
            Face::Flip => say!("フリップ"),
            Face::Roman => say!("ローマ数字"),
            Face::Kanji => say!("漢数字"),
            Face::Minimal => say!("ミニマル"),
            Face::Hourglass => say!("砂時計"),
            Face::Tomato => say!("トマト"),
        }
    }
}

pub fn roman(n: i64) -> String {
    if n <= 0 {
        return "N".to_owned();
    }
    if n >= 4000 {
        return n.to_string();
    }
    const PARTS: [(i64, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut rest = n;
    let mut out = String::new();
    for (value, text) in PARTS {
        while rest >= value {
            out.push_str(text);
            rest -= value;
        }
    }
    out
}

pub fn kanji(n: i64) -> String {
    if n <= 0 {
        return "〇".to_owned();
    }
    if n >= 10_000 {
        return n.to_string();
    }
    const DIGITS: [&str; 10] = ["", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    const UNITS: [(i64, &str); 4] = [(1000, "千"), (100, "百"), (10, "十"), (1, "")];
    let mut out = String::new();
    for (unit, name) in UNITS {
        let d = (n / unit % 10) as usize;
        if d == 0 {
            continue;
        }
        if d > 1 || unit == 1 {
            out.push_str(DIGITS[d]);
        }
        out.push_str(name);
    }
    out
}

pub fn split(secs: i64) -> (i64, i64, i64) {
    let secs = secs.max(0);
    (secs / 3600, secs / 60 % 60, secs % 60)
}

impl Store {
    pub fn face(&self, owner: Owner) -> Result<Face> {
        Ok(self
            .setting(owner.key())?
            .and_then(|text| Face::parse(&text))
            .filter(|face| owner.faces().contains(face))
            .unwrap_or_default())
    }

    pub fn set_face(&mut self, owner: Owner, face: Face) -> Result<()> {
        if !owner.faces().contains(&face) {
            return Err(Error::Invalid(format!(
                "この表示テーマは選べません: {}（{}）",
                face.as_str(),
                owner.names()
            )));
        }
        self.set_setting(owner.key(), Some(face.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ローマ数字と漢数字() {
        assert_eq!(roman(0), "N");
        assert_eq!(roman(4), "IV");
        assert_eq!(roman(24), "XXIV");
        assert_eq!(roman(59), "LIX");
        assert_eq!(roman(99), "XCIX");
        assert_eq!(roman(180), "CLXXX");
        assert_eq!(kanji(0), "〇");
        assert_eq!(kanji(5), "五");
        assert_eq!(kanji(10), "十");
        assert_eq!(kanji(24), "二十四");
        assert_eq!(kanji(59), "五十九");
        assert_eq!(kanji(110), "百十");
        assert_eq!(split(3725), (1, 2, 5));
    }

    #[test]
    fn 表示テーマはウィンドウごとに覚える() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(store.face(Owner::Timer).unwrap(), Face::Ring);
        store.set_face(Owner::Timer, Face::Hourglass).unwrap();
        store.set_face(Owner::Pomodoro, Face::Tomato).unwrap();
        assert_eq!(store.face(Owner::Timer).unwrap(), Face::Hourglass);
        assert_eq!(store.face(Owner::Pomodoro).unwrap(), Face::Tomato);
        assert!(store.set_face(Owner::Timer, Face::Tomato).is_err());
        assert!(store.set_face(Owner::Pomodoro, Face::Hourglass).is_err());
        assert_eq!(store.face(Owner::Timer).unwrap(), Face::Hourglass);
        for owner in [Owner::Timer, Owner::Pomodoro] {
            assert_eq!(owner.faces().len(), 10);
            for face in owner.faces() {
                assert_eq!(Face::parse(face.as_str()), Some(*face));
            }
        }
    }

    #[test]
    fn every_face_has_a_label_and_reads_back_by_name() {
        let faces = [
            Face::Ring,
            Face::Jacket,
            Face::Analog,
            Face::Dots,
            Face::Segments,
            Face::Flip,
            Face::Roman,
            Face::Kanji,
            Face::Minimal,
            Face::Hourglass,
            Face::Tomato,
        ];
        for face in faces {
            assert_eq!(Face::parse(face.as_str()), Some(face));
        }
        assert_eq!(
            faces.map(Face::label),
            [
                "輪",
                "ジャケット",
                "アナログ時計",
                "ドット",
                "セグメント",
                "フリップ",
                "ローマ数字",
                "漢数字",
                "ミニマル",
                "砂時計",
                "トマト"
            ]
        );
    }
}
