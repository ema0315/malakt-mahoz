use crate::appearance::{parse_fonts, tidy_fonts};
use crate::prefs::WATCH_MINUTES;
use crate::{Result, Store};
use malakt_words::say;

pub const MODE: &str = "theme";
pub const SCENE: &str = "scene";
pub const LANGUAGE: &str = "language";
pub const AI_PROMO_HIDDEN: &str = "ai.promo.hidden";
pub const PRESETS: &str = "presets";
pub const DENSITY: &str = "density";
pub const FEEL: &str = "feel";
pub const TEXT_ZOOM: &str = "text.zoom";
pub const DUE_FORMAT: &str = "due.format";
pub const CHAT_TIME: &str = "chat.time";
pub const MONO_FONTS: &str = "font.mono";
pub const APP_NAME: &str = "app.name";
pub const APP_ICON: &str = "app.icon";
pub const WATCH_EVERY: &str = "ai.watch.minutes";
pub const WATCH_ASK: &str = "ai.watch.instruction";

pub fn speak(store: &Store, locale: Option<&str>, added: &[&'static malakt_words::Tongue]) -> bool {
    let saved = store.setting(LANGUAGE).ok().flatten();
    malakt_words::show(malakt_words::choose(saved.as_deref(), locale, added))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switch {
    pub id: &'static str,
    pub key: &'static str,
    pub standard: bool,
    on: Option<&'static str>,
    off: Option<&'static str>,
}

impl Switch {
    const fn kept(id: &'static str, key: &'static str, standard: bool) -> Self {
        Switch {
            id,
            key,
            standard,
            on: Some("1"),
            off: Some("0"),
        }
    }

    const fn marked(id: &'static str, key: &'static str) -> Self {
        Switch {
            id,
            key,
            standard: false,
            on: Some("1"),
            off: None,
        }
    }

    pub fn read(&self, store: &Store) -> Result<bool> {
        self.read_or(store, self.standard)
    }

    pub fn read_or(&self, store: &Store, standard: bool) -> Result<bool> {
        Ok(match store.setting(self.key)?.as_deref() {
            Some("1") => true,
            Some("0") => false,
            _ => standard,
        })
    }

    pub fn write(&self, store: &mut Store, on: bool) -> Result<()> {
        store.set_setting(self.key, self.saved(on))
    }

    pub fn saved(&self, on: bool) -> Option<&'static str> {
        if on {
            self.on
        } else {
            self.off
        }
    }
}

pub const CARDS: Switch = Switch::marked("Cards", "list.cards");
pub const PHONE_CARDS: Switch = Switch::kept("Cards", "mobile.cards", true);
pub const FLOAT: Switch = Switch::marked("Float", "panels.float");
pub const OVERLAY: Switch = Switch {
    id: "Overlay",
    key: "panel.overlay",
    standard: true,
    on: None,
    off: Some("0"),
};
pub const NAME_HIDDEN: Switch = Switch::marked("AppNameHidden", "app.name_hidden");
pub const ARRANGE: Switch = Switch::kept("AiArrange", "ai.arrange", true);
pub const TRACK: Switch = Switch::kept("AiTrack", "ai.track", true);
pub const WATCH: Switch = Switch::kept("AiWatch", "ai.watch.enabled", true);
pub const BROWSER_LINKS: Switch = Switch::kept("AiBrowserLinks", "ai.links.browser", false);
pub const SLACK_BROWSER: Switch = Switch::kept("AiSlackBrowser", "ai.links.slack_browser", false);
pub const AUTO_RUN: Switch = Switch::kept("AiAutoRun", "ai.auto_run", false);
pub const CATCH_OS: Switch = Switch::marked("AiCatchOs", crate::catch::OS_SETTING);
pub const CATCH_BROWSER: Switch = Switch::marked("AiCatchBrowser", crate::catch::BROWSER_SETTING);

pub const SWITCHES: [Switch; 12] = [
    CARDS,
    FLOAT,
    OVERLAY,
    NAME_HIDDEN,
    ARRANGE,
    TRACK,
    WATCH,
    BROWSER_LINKS,
    SLACK_BROWSER,
    AUTO_RUN,
    CATCH_OS,
    CATCH_BROWSER,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Percent {
    pub id: &'static str,
    pub key: &'static str,
    pub standard: u8,
    pub max: u8,
}

pub const CLEAR: Percent = Percent {
    id: "Clear",
    key: "scene.clear",
    standard: 40,
    max: 70,
};
pub const BLUR: Percent = Percent {
    id: "Blur",
    key: "scene.blur",
    standard: 30,
    max: 100,
};

impl Percent {
    pub fn of(&self, saved: Option<&str>) -> u8 {
        saved
            .and_then(|value| value.parse::<u8>().ok())
            .map_or(self.standard, |value| value.min(self.max))
    }

    pub fn read(&self, store: &Store) -> Result<u8> {
        Ok(self.of(store.setting(self.key)?.as_deref()))
    }

    pub fn write(&self, store: &mut Store, value: u8) -> Result<()> {
        store.set_setting(self.key, Some(&value.min(self.max).to_string()))
    }
}

pub const COLORS: [(&str, &str); 3] = [
    ("Accent", "color.accent"),
    ("Light", "color.background.light"),
    ("Dark", "color.background.dark"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Density {
    Roomy,
    #[default]
    Standard,
    Compact,
}

impl Density {
    pub const ALL: [Density; 3] = [Density::Roomy, Density::Standard, Density::Compact];

    pub fn label(self) -> &'static str {
        match self {
            Density::Roomy => say!("ゆったり"),
            Density::Standard => say!("標準"),
            Density::Compact => say!("詰める"),
        }
    }

    pub fn key(self) -> Option<&'static str> {
        match self {
            Density::Roomy => Some("roomy"),
            Density::Standard => None,
            Density::Compact => Some("compact"),
        }
    }

    pub fn from_key(key: Option<&str>) -> Self {
        match key {
            Some("roomy") => Density::Roomy,
            Some("compact") => Density::Compact,
            _ => Density::Standard,
        }
    }

    pub fn rows(self) -> f32 {
        match self {
            Density::Roomy => 1.2,
            Density::Standard => 1.,
            Density::Compact => 0.75,
        }
    }

    pub fn cards(self) -> f32 {
        match self {
            Density::Roomy => 1.15,
            Density::Standard => 1.,
            Density::Compact => 0.85,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextZoom(u16);

impl Default for TextZoom {
    fn default() -> Self {
        TextZoom(100)
    }
}

impl TextZoom {
    pub const LEVELS: [u16; 11] = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200];
    pub const MIN: u16 = 50;
    pub const MAX: u16 = 200;

    pub fn new(percent: u16) -> Self {
        TextZoom(percent.clamp(Self::MIN, Self::MAX))
    }

    pub fn percent(self) -> u16 {
        self.0
    }

    pub fn factor(self) -> f32 {
        f32::from(self.0) / 100.
    }

    pub fn label(self) -> String {
        format!("{}%", self.0)
    }

    pub fn larger(self) -> Self {
        let next = Self::LEVELS.into_iter().find(|level| *level > self.0);
        TextZoom(next.unwrap_or(Self::MAX))
    }

    pub fn smaller(self) -> Self {
        let next = Self::LEVELS.into_iter().rev().find(|level| *level < self.0);
        TextZoom(next.unwrap_or(Self::MIN))
    }

    pub fn key(self) -> Option<String> {
        (self != TextZoom::default()).then(|| self.0.to_string())
    }

    pub fn from_key(key: Option<&str>) -> Self {
        key.and_then(|key| key.parse().ok())
            .map(TextZoom::new)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Feel {
    #[default]
    Standard,
    Glass,
    Crisp,
    Tint,
}

impl Feel {
    pub const ALL: [Feel; 4] = [Feel::Standard, Feel::Glass, Feel::Crisp, Feel::Tint];

    pub fn label(self) -> &'static str {
        match self {
            Feel::Standard => say!("標準"),
            Feel::Glass => say!("ガラス"),
            Feel::Crisp => say!("くっきり"),
            Feel::Tint => say!("色づく"),
        }
    }

    pub fn key(self) -> Option<&'static str> {
        match self {
            Feel::Standard => None,
            Feel::Glass => Some("glass"),
            Feel::Crisp => Some("crisp"),
            Feel::Tint => Some("tint"),
        }
    }

    pub fn from_key(key: Option<&str>) -> Self {
        match key {
            Some("glass") => Feel::Glass,
            Some("crisp") => Feel::Crisp,
            Some("tint") => Feel::Tint,
            _ => Feel::Standard,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    System,
    Light,
    Dark,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::System, Mode::Light, Mode::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Mode::System => say!("システムに合わせる"),
            Mode::Light => say!("ライト"),
            Mode::Dark => say!("ダーク"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Mode::System => "system",
            Mode::Light => "light",
            Mode::Dark => "dark",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|c| c.key() == key)
            .unwrap_or_default()
    }
}

impl Store {
    pub fn mono_fonts(&self) -> Result<Vec<String>> {
        Ok(match self.setting(MONO_FONTS)? {
            Some(saved) if !saved.starts_with('[') => tidy_fonts(&[saved]),
            saved => parse_fonts(&saved.unwrap_or_default()),
        })
    }

    pub fn set_mono_fonts(&mut self, fonts: &[String]) -> Result<()> {
        let fonts = tidy_fonts(fonts);
        let text = (!fonts.is_empty()).then(|| serde_json::Value::from(fonts).to_string());
        self.set_setting(MONO_FONTS, text.as_deref())
    }

    pub fn set_layout(&mut self, overlay: bool, cards: bool, floating: bool) -> Result<()> {
        OVERLAY.write(self, overlay)?;
        CARDS.write(self, cards)?;
        FLOAT.write(self, floating)
    }
}

pub fn watch_minutes(text: &str) -> Option<u32> {
    let minutes = text.trim().parse().ok()?;
    WATCH_MINUTES.contains(&minutes).then_some(minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_reads_back_what_was_written() {
        let mut s = Store::open_in_memory().unwrap();
        for switch in SWITCHES {
            assert_eq!(switch.read(&s).unwrap(), switch.standard, "{}", switch.id);
            for on in [true, false, true] {
                switch.write(&mut s, on).unwrap();
                assert_eq!(switch.read(&s).unwrap(), on, "{}", switch.id);
                assert_eq!(switch.read_or(&s, on).unwrap(), on, "{}", switch.id);
            }
        }
    }

    #[test]
    fn switches_do_not_share_a_name_or_a_place() {
        for (at, one) in SWITCHES.iter().enumerate() {
            for other in &SWITCHES[at + 1..] {
                assert!(one.id != other.id && one.key != other.key, "{}", one.id);
            }
        }
    }

    #[test]
    fn a_percent_stops_at_its_top() {
        let mut s = Store::open_in_memory().unwrap();
        for row in [CLEAR, BLUR] {
            assert_eq!(row.read(&s).unwrap(), row.standard);
            for (value, kept) in [(0, 0), (row.max, row.max), (row.max + 1, row.max)] {
                row.write(&mut s, value).unwrap();
                assert_eq!(row.read(&s).unwrap(), kept);
            }
        }
    }

    #[test]
    fn every_look_reads_back_from_its_key() {
        for density in Density::ALL {
            assert_eq!(Density::from_key(density.key()), density);
        }
        for feel in Feel::ALL {
            assert_eq!(Feel::from_key(feel.key()), feel);
        }
        for mode in Mode::ALL {
            assert_eq!(Mode::from_key(mode.key()), mode);
        }
        for percent in TextZoom::LEVELS {
            let zoom = TextZoom::new(percent);
            assert_eq!(TextZoom::from_key(zoom.key().as_deref()), zoom);
        }
        assert_eq!(TextZoom::new(150).factor(), 1.5);
        let shown = |percent| TextZoom::new(percent).percent();
        assert_eq!([shown(49), shown(50)], [50, 50]);
        assert_eq!([shown(200), shown(201)], [200, 200]);
    }

    #[test]
    fn mono_fonts_read_back_in_order_and_an_older_single_name_is_read() {
        let mut s = Store::open_in_memory().unwrap();
        let fonts = ["r7qk2m".to_owned(), "x4bn8t".to_owned()];
        s.set_mono_fonts(&fonts).unwrap();
        assert_eq!(s.mono_fonts().unwrap(), fonts);
        s.set_mono_fonts(&[]).unwrap();
        assert!(s.mono_fonts().unwrap().is_empty());
        s.set_setting(MONO_FONTS, Some("r7qk2m")).unwrap();
        assert_eq!(s.mono_fonts().unwrap(), ["r7qk2m"]);
    }

    #[test]
    fn a_layout_keeps_its_three_switches() {
        let mut s = Store::open_in_memory().unwrap();
        for wanted in [
            (true, false, false),
            (false, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            s.set_layout(wanted.0, wanted.1, wanted.2).unwrap();
            let read = |switch: Switch| switch.read(&s).unwrap();
            assert_eq!((read(OVERLAY), read(CARDS), read(FLOAT)), wanted);
        }
    }

    #[test]
    fn only_the_listed_watch_times_are_taken() {
        assert_eq!(watch_minutes("60"), Some(60));
        assert_eq!(watch_minutes("1440"), Some(1440));
        assert_eq!(watch_minutes("59"), None);
        assert_eq!(watch_minutes("1441"), None);
    }

    #[test]
    fn cards_are_further_apart_when_roomy_and_closer_when_compact() {
        assert!(Density::Roomy.cards() > Density::Standard.cards());
        assert!(Density::Compact.cards() < Density::Standard.cards());
    }
}
