use malakt_words::mark;
use serde_json::Value;

use crate::{Result, Store};

pub const STOCK_FONT: &str = "LINE Seed JP";
pub const FONT: &str = "font.family";
pub const FONTS: &str = "font.families";

pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub mode: Option<&'static str>,
    pub scene: Option<&'static str>,
    pub clear: u8,
    pub blur: u8,
    pub accent: Option<&'static str>,
    pub light: Option<&'static str>,
    pub dark: Option<&'static str>,
    pub feel: Option<&'static str>,
    pub compact: bool,
    pub mono: bool,
}

const STANDARD: Theme = Theme {
    id: "standard",
    name: mark!("標準"),
    mode: None,
    scene: None,
    clear: 40,
    blur: 30,
    accent: None,
    light: None,
    dark: None,
    feel: None,
    compact: false,
    mono: false,
};

const fn glass(
    id: &'static str,
    name: &'static str,
    scene: &'static str,
    mode: &'static str,
    clear: u8,
    blur: u8,
) -> Theme {
    Theme {
        id,
        name,
        mode: Some(mode),
        scene: Some(scene),
        clear,
        blur,
        feel: Some("glass"),
        ..STANDARD
    }
}

const fn tinted(
    id: &'static str,
    name: &'static str,
    dark: bool,
    accent: &'static str,
    page: &'static str,
) -> Theme {
    Theme {
        id,
        name,
        mode: Some(if dark { "dark" } else { "light" }),
        accent: Some(accent),
        light: if dark { None } else { Some(page) },
        dark: if dark { Some(page) } else { None },
        feel: Some("tint"),
        ..STANDARD
    }
}

const fn dense(theme: Theme, mono: bool) -> Theme {
    Theme {
        compact: true,
        mono,
        feel: Some("crisp"),
        ..theme
    }
}

pub const THEMES: [Theme; 13] = [
    STANDARD,
    glass("sky", mark!("ガラスと青い空"), "sky", "light", 50, 30),
    glass(
        "forest",
        mark!("ダークフォレスト"),
        "forest",
        "dark",
        45,
        25,
    ),
    glass("dusk", mark!("夕暮れ"), "dusk", "light", 45, 30),
    glass("stars", mark!("星空"), "sky", "dark", 50, 10),
    glass("morning", mark!("朝の森"), "forest", "light", 40, 30),
    glass("twilight", mark!("宵の空"), "dusk", "dark", 50, 20),
    tinted("sakura", mark!("さくら"), false, "#c2477a", "#fdf1f5"),
    tinted("paper", mark!("紙とインク"), false, "#7a4a1e", "#f6f0e2"),
    tinted(
        "midnight",
        mark!("ミッドナイト"),
        true,
        "#6aa7ff",
        "#0d1424",
    ),
    dense(
        tinted("note", mark!("ノート風"), true, "#8f7bf0", "#1e1e1e"),
        false,
    ),
    dense(
        tinted("editor", mark!("エディタ風"), true, "#2f8fe0", "#1f1f1f"),
        true,
    ),
    dense(
        tinted(
            "editor-light",
            mark!("明るいエディタ風"),
            false,
            "#005fb8",
            "#f8f8f8",
        ),
        true,
    ),
];

pub fn scene_colors(scene: &str) -> Option<[&'static str; 3]> {
    Some(match scene {
        "sky" => ["#1f6fd0", "#eaf3fc", "#0c1830"],
        "forest" => ["#4f8a3c", "#edf4ea", "#0b1712"],
        "dusk" => ["#c0507a", "#fbf0ec", "#160f26"],
        _ => return None,
    })
}

pub fn tidy_fonts(fonts: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in fonts {
        let name = name.trim();
        if !name.is_empty() && !out.iter().any(|have| have == name) {
            out.push(name.to_owned());
        }
    }
    out
}

pub fn fonts_text(fonts: &[String], stock: &str) -> Option<String> {
    let fonts = tidy_fonts(fonts);
    (!fonts.is_empty() && fonts != [stock]).then(|| Value::from(fonts).to_string())
}

pub fn parse_fonts(saved: &str) -> Vec<String> {
    let list: Vec<String> = serde_json::from_str(saved).unwrap_or_default();
    tidy_fonts(&list)
}

impl Store {
    pub fn fonts(&self) -> Result<Vec<String>> {
        Ok(match self.setting(FONTS)? {
            Some(saved) => parse_fonts(&saved),
            None => tidy_fonts(&Vec::from_iter(self.setting(FONT)?)),
        })
    }

    pub fn set_fonts(&mut self, fonts: &[String]) -> Result<()> {
        self.set_setting(FONTS, fonts_text(fonts, STOCK_FONT).as_deref())?;
        self.set_setting(FONT, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn a_font_list_drops_blanks_and_repeats_and_reads_back_in_order() {
        assert_eq!(
            tidy_fonts(&list(&[" r7qk2m ", "", "r7qk2m", STOCK_FONT])),
            list(&["r7qk2m", STOCK_FONT])
        );
        let saved = fonts_text(&list(&["v8nx4t", STOCK_FONT]), STOCK_FONT).unwrap();
        assert_eq!(parse_fonts(&saved), list(&["v8nx4t", STOCK_FONT]));
        assert_eq!(fonts_text(&list(&[STOCK_FONT]), STOCK_FONT), None);
        assert_eq!(fonts_text(&[], STOCK_FONT), None);
        assert!(parse_fonts("とんと").is_empty());
    }

    #[test]
    fn the_font_list_is_kept_and_the_single_font_is_read_as_a_list() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(s.fonts().unwrap().is_empty());
        s.set_setting(FONT, Some("h3wz9c")).unwrap();
        assert_eq!(s.fonts().unwrap(), ["h3wz9c"]);
        s.set_fonts(&list(&["v8nx4t", "h3wz9c"])).unwrap();
        assert_eq!(s.fonts().unwrap(), ["v8nx4t", "h3wz9c"]);
        assert_eq!(s.setting(FONT).unwrap(), None);
        s.set_fonts(&list(&[STOCK_FONT])).unwrap();
        assert!(s.fonts().unwrap().is_empty());
    }

    #[test]
    fn each_theme_keeps_its_own_name_transparency_page_color_and_density() {
        let themes: Vec<_> = THEMES
            .iter()
            .map(|t| (t.id, t.clear, t.light, t.compact))
            .collect();
        assert_eq!(
            themes,
            [
                ("standard", 40, None, false),
                ("sky", 50, None, false),
                ("forest", 45, None, false),
                ("dusk", 45, None, false),
                ("stars", 50, None, false),
                ("morning", 40, None, false),
                ("twilight", 50, None, false),
                ("sakura", 40, Some("#fdf1f5"), false),
                ("paper", 40, Some("#f6f0e2"), false),
                ("midnight", 40, None, false),
                ("note", 40, None, true),
                ("editor", 40, None, true),
                ("editor-light", 40, Some("#f8f8f8"), true),
            ]
        );
    }

    #[test]
    fn each_scene_has_the_colors_it_is_painted_with() {
        assert_eq!(
            ["sky", "forest", "dusk"].map(scene_colors),
            [
                Some(["#1f6fd0", "#eaf3fc", "#0c1830"]),
                Some(["#4f8a3c", "#edf4ea", "#0b1712"]),
                Some(["#c0507a", "#fbf0ec", "#160f26"]),
            ]
        );
    }

    #[test]
    fn a_dark_tinted_theme_colors_the_dark_page() {
        let midnight = THEMES.iter().find(|t| t.id == "midnight").unwrap();
        assert_eq!((midnight.light, midnight.dark), (None, Some("#0d1424")));
    }

    #[test]
    fn the_compact_themes_feel_crisp() {
        let feels: Vec<_> = THEMES
            .iter()
            .filter(|t| t.compact)
            .map(|t| (t.id, t.feel))
            .collect();
        assert_eq!(
            feels,
            [
                ("note", Some("crisp")),
                ("editor", Some("crisp")),
                ("editor-light", Some("crisp")),
            ]
        );
    }
}
