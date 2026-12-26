use malakt_words::{say, tell};
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::appearance::{scene_colors, THEMES};
use crate::palette::{stock_color, Color, Colors};
use crate::settings::{Density, Feel, Mode, BLUR, CLEAR, COLORS, PRESETS};
use crate::{Error, Result, Store};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Scene {
    #[default]
    None,
    Sky,
    Forest,
    Dusk,
    File(PathBuf),
}

impl Scene {
    pub const BUNDLED: [Scene; 4] = [Scene::None, Scene::Sky, Scene::Forest, Scene::Dusk];

    pub fn label(&self) -> String {
        match self {
            Scene::None => say!("なし").into(),
            Scene::Sky => say!("青い空").into(),
            Scene::Forest => say!("森").into(),
            Scene::Dusk => say!("夕暮れ").into(),
            Scene::File(path) => path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into(),
            ),
        }
    }

    pub fn key(&self) -> Option<String> {
        match self {
            Scene::None => None,
            Scene::Sky => Some("sky".into()),
            Scene::Forest => Some("forest".into()),
            Scene::Dusk => Some("dusk".into()),
            Scene::File(path) => Some(format!("file:{}", path.display())),
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "sky" => Scene::Sky,
            "forest" => Scene::Forest,
            "dusk" => Scene::Dusk,
            _ => key
                .strip_prefix("file:")
                .map_or(Scene::None, |path| Scene::File(path.into())),
        }
    }

    pub fn colors(&self) -> Option<[Color; 3]> {
        let hex = scene_colors(&self.key()?)?;
        Some(hex.map(|hex| Color::parse(hex).expect("正しい色")))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Accent,
    Light,
    Dark,
}

impl Slot {
    pub const ALL: [Slot; 3] = [Slot::Accent, Slot::Light, Slot::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Slot::Accent => say!("アクセント"),
            Slot::Light => say!("背景（ライト）"),
            Slot::Dark => say!("背景（ダーク）"),
        }
    }

    pub fn key(self) -> &'static str {
        COLORS[self as usize].1
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Look {
    pub fonts: Vec<String>,
    pub accent: Option<Color>,
    pub light: Option<Color>,
    pub dark: Option<Color>,
}

impl Look {
    pub fn color(&self, slot: Slot) -> Option<Color> {
        match slot {
            Slot::Accent => self.accent,
            Slot::Light => self.light,
            Slot::Dark => self.dark,
        }
    }

    pub fn colors(&self) -> Colors {
        Colors {
            accent: self.accent,
            light: self.light,
            dark: self.dark,
        }
    }

    pub fn with_scene(mut self, scene: &Scene) -> Look {
        let colors = self.colors().with_scene(scene.key().as_deref());
        self.accent = colors.accent;
        self.light = colors.light;
        self.dark = colors.dark;
        self
    }
}

const MONO_FONTS: [&str; 10] = [
    "JetBrains Mono",
    "Cascadia Code",
    "Cascadia Mono",
    "Consolas",
    "SF Mono",
    "Menlo",
    "Source Han Code JP",
    "Noto Sans Mono CJK JP",
    "Noto Sans Mono",
    "DejaVu Sans Mono",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    pub name: String,
    pub mode: Option<Mode>,
    pub scene: Scene,
    pub look: Look,
    pub clear: u8,
    pub blur: u8,
    pub cards: bool,
    pub floating: bool,
    pub density: Density,
    pub feel: Feel,
}

impl Preset {
    pub fn recommended() -> Vec<Preset> {
        Preset::recommended_with(&[])
    }

    pub fn recommended_with(installed: &[String]) -> Vec<Preset> {
        let mono = MONO_FONTS
            .iter()
            .find(|name| installed.iter().any(|have| have == *name))
            .map(|name| (*name).to_owned());
        THEMES
            .iter()
            .map(|p| Preset {
                name: tell(p.name).into(),
                mode: p.mode.map(Mode::from_key),
                scene: p.scene.map(Scene::from_key).unwrap_or_default(),
                look: Look {
                    fonts: mono.iter().filter(|_| p.mono).cloned().collect(),
                    accent: p.accent.and_then(Color::parse),
                    light: p.light.and_then(Color::parse),
                    dark: p.dark.and_then(Color::parse),
                },
                clear: p.clear,
                blur: p.blur,
                cards: false,
                floating: p.scene.is_some(),
                density: if p.compact {
                    Density::Compact
                } else {
                    Density::Standard
                },
                feel: Feel::from_key(p.feel),
            })
            .collect()
    }

    pub fn same_look(&self, other: &Preset) -> bool {
        let mode = self.mode.is_none() || other.mode.is_none() || self.mode == other.mode;
        let glass =
            self.scene == Scene::None || (self.clear, self.blur) == (other.clear, other.blur);
        mode && glass
            && self.scene == other.scene
            && self.look == other.look
            && self.cards == other.cards
            && self.floating == other.floating
            && self.density == other.density
            && self.feel == other.feel
    }

    pub fn dark(&self, fallback: bool) -> bool {
        match self.mode {
            Some(Mode::Dark) => true,
            Some(Mode::Light) => false,
            _ => fallback,
        }
    }

    pub fn swatch(&self, dark: bool) -> (Color, Color) {
        let look = self.look.clone().with_scene(&self.scene);
        let accent = look
            .accent
            .unwrap_or_else(|| stock_color(dark, "primary.background"));
        let page = if dark { look.dark } else { look.light };
        (
            accent,
            page.unwrap_or_else(|| stock_color(dark, "background")),
        )
    }

    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "mode": self.mode.map(Mode::key),
            "scene": self.scene.key(),
            "fonts": self.look.fonts,
            "accent": self.look.accent.map(Color::hex),
            "light": self.look.light.map(Color::hex),
            "dark": self.look.dark.map(Color::hex),
            "clear": self.clear,
            "blur": self.blur,
            "cards": self.cards,
            "floating": self.floating,
            "density": self.density.key(),
            "feel": self.feel.key(),
        })
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        let text = |key: &str| value[key].as_str();
        let color = |key: &str| text(key).and_then(Color::parse);
        let number = |key: &str, max: u8| value[key].as_u64().map(|n| n.min(u64::from(max)) as u8);
        Some(Preset {
            name: text("name")?.to_owned(),
            mode: text("mode").map(Mode::from_key),
            scene: text("scene").map_or(Scene::None, Scene::from_key),
            look: Look {
                fonts: match value["fonts"].as_array() {
                    Some(list) => list
                        .iter()
                        .map(|name| name.as_str().map(str::to_owned))
                        .collect::<Option<Vec<_>>>()?,
                    None => text("font").map(str::to_owned).into_iter().collect(),
                },
                accent: color("accent"),
                light: color("light"),
                dark: color("dark"),
            },
            clear: number("clear", CLEAR.max)?,
            blur: number("blur", BLUR.max)?,
            cards: value["cards"].as_bool()?,
            floating: value["floating"].as_bool()?,
            density: Density::from_key(text("density")),
            feel: Feel::from_key(text("feel")),
        })
    }
}

impl Store {
    pub fn own_themes(&self) -> Result<Vec<Preset>> {
        let Some(saved) = self.setting(PRESETS)? else {
            return Ok(Vec::new());
        };
        let broken = || {
            Error::Invalid(say!("保存したテーマを読めませんでした（中身が壊れています）。").into())
        };
        let list: Vec<Value> = serde_json::from_str(&saved).map_err(|_| broken())?;
        list.iter()
            .map(|value| Preset::from_json(value).ok_or_else(broken))
            .collect()
    }

    pub fn set_own_themes(&mut self, themes: &[Preset]) -> Result<()> {
        let list: Vec<_> = themes.iter().map(Preset::to_json).collect();
        let text = (!list.is_empty()).then(|| Value::from(list).to_string());
        self.set_setting(PRESETS, text.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_themes_read_back_in_order_until_the_last_is_removed() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(s.own_themes().unwrap().is_empty());
        let mut themes = Preset::recommended();
        themes[1].scene = Scene::File("/q7xk2m/t4hz9w.png".into());
        themes[2].look.fonts = vec!["r7qk2m".into(), "x4bn8t".into()];
        s.set_own_themes(&themes).unwrap();
        assert_eq!(s.own_themes().unwrap(), themes);
        s.set_own_themes(&[]).unwrap();
        assert_eq!(s.setting(PRESETS).unwrap(), None);
    }

    #[test]
    fn old_themes_keep_their_font() {
        let mut old = Preset::recommended().remove(0).to_json();
        old.as_object_mut().unwrap().remove("fonts");
        old["font"] = "r7qk2m".into();
        assert_eq!(Preset::from_json(&old).unwrap().look.fonts, ["r7qk2m"]);
    }

    #[test]
    fn glass_settings_do_not_tell_themes_without_a_scene_apart() {
        let mut one = Preset::recommended().remove(0);
        one.scene = Scene::None;
        one.clear = 10;
        let mut other = one.clone();
        other.clear = 20;
        assert!(one.same_look(&other));
    }
}
