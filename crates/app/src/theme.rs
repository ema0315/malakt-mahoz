use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use crate::page_tone::Tone;
use gpui_kit::component::{Theme, ThemeMode, ThemeSet};
use gpui_kit::{App, Global, Hsla, RenderImage, Rgba, Window, WindowAppearance};
use malakt_core::appearance::{fonts_text, FONT, FONTS};
pub use malakt_core::appearance::{tidy_fonts, STOCK_FONT as DEFAULT_FONT};
pub use malakt_core::palette::{Color, Colors};
use malakt_core::settings::{
    self, Switch, BLUR, CARDS, CLEAR, DENSITY, DUE_FORMAT, FEEL, FLOAT, MODE, OVERLAY, PRESETS,
    SCENE, TEXT_ZOOM,
};
pub use malakt_core::settings::{Density, Feel, Mode as Choice, TextZoom};

use crate::db;

pub const SYMBOL_FONT: &str = "JetBrainsMono Nerd Font Mono";

const MONO_SIZE: f32 = 13.;
pub const DEFAULT_CLEAR: u8 = CLEAR.standard;
pub const DEFAULT_BLUR: u8 = BLUR.standard;
pub const MAX_CLEAR: u8 = CLEAR.max;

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
            Scene::None => "なし".into(),
            Scene::Sky => "青い空".into(),
            Scene::Forest => "森".into(),
            Scene::Dusk => "夕暮れ".into(),
            Scene::File(path) => path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into(),
            ),
        }
    }

    fn key(&self) -> Option<String> {
        match self {
            Scene::None => None,
            Scene::Sky => Some("sky".into()),
            Scene::Forest => Some("forest".into()),
            Scene::Dusk => Some("dusk".into()),
            Scene::File(path) => Some(format!("file:{}", path.display())),
        }
    }

    fn from_key(key: &str) -> Self {
        match key {
            "sky" => Scene::Sky,
            "forest" => Scene::Forest,
            "dusk" => Scene::Dusk,
            _ => key
                .strip_prefix("file:")
                .map_or(Scene::None, |path| Scene::File(path.into())),
        }
    }

    pub fn bundled(&self, dark: bool) -> Option<&'static [u8]> {
        Some(match (self, dark) {
            (Scene::Sky, false) => include_bytes!("../assets/scenes/sky-light.jpg"),
            (Scene::Sky, true) => include_bytes!("../assets/scenes/sky-dark.jpg"),
            (Scene::Forest, false) => include_bytes!("../assets/scenes/forest-light.jpg"),
            (Scene::Forest, true) => include_bytes!("../assets/scenes/forest-dark.jpg"),
            (Scene::Dusk, false) => include_bytes!("../assets/scenes/dusk-light.jpg"),
            (Scene::Dusk, true) => include_bytes!("../assets/scenes/dusk-dark.jpg"),
            _ => return None,
        })
    }

    pub fn colors(&self) -> Option<[Color; 3]> {
        let hex = malakt_core::appearance::scene_colors(&self.key()?)?;
        Some(hex.map(|hex| Color::parse(hex).expect("正しい色")))
    }
}

pub struct Backdrop {
    pub image: Arc<RenderImage>,
    pub frosted: Arc<RenderImage>,
    pub alpha: f32,
    made_from: (Scene, bool, u8),
}

const LOOK: [&str; 14] = [
    MODE,
    FONT,
    FONTS,
    settings::MONO_FONTS,
    SCENE,
    CLEAR.key,
    BLUR.key,
    CARDS.key,
    FLOAT.key,
    PRESETS,
    OVERLAY.key,
    DENSITY,
    FEEL,
    TEXT_ZOOM,
];

type Saved = Vec<Option<String>>;

#[derive(Default)]
struct Shown {
    saved: Saved,
    backdrop: Option<Backdrop>,
    failed: Option<String>,
}

impl Global for Shown {}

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
            Slot::Accent => "アクセント",
            Slot::Light => "背景（ライト）",
            Slot::Dark => "背景（ダーク）",
        }
    }

    fn key(self) -> &'static str {
        settings::COLORS[self as usize].1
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
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rows {
    pub density: Density,
    pub zoom: TextZoom,
}

impl Rows {
    pub fn rows(self) -> f32 {
        self.density.rows() * self.zoom.factor()
    }

    pub fn cards(self) -> f32 {
        self.density.cards() * self.zoom.factor()
    }
}

pub fn rows(cx: &App) -> Rows {
    Rows {
        density: density(cx),
        zoom: ZOOM_NOW.get(),
    }
}

thread_local! {
    static FEEL_NOW: std::cell::Cell<Feel> = const { std::cell::Cell::new(Feel::Standard) };
}

thread_local! {
    static ZOOM_NOW: std::cell::Cell<TextZoom> = std::cell::Cell::new(TextZoom::default());
}

thread_local! {
    static FLOAT_NOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn floating_now() -> bool {
    FLOAT_NOW.get()
}

fn sync_corners(cx: &mut App) {
    let on = floating(cx);
    FLOAT_NOW.set(on);
    if on {
        Theme::update(cx, |theme| {
            theme.radius = gpui_kit::px(FLOAT_RADIUS);
            theme.radius_lg = gpui_kit::px(FLOAT_RADIUS_LG);
        });
    }
}

pub(crate) const FLOAT_RADIUS: f32 = 12.;
pub(crate) const FLOAT_RADIUS_LG: f32 = 14.;

pub fn feel(_cx: &App) -> Feel {
    feel_now()
}

pub(crate) fn feel_now() -> Feel {
    FEEL_NOW.get()
}

fn saved_feel(cx: &App) -> Feel {
    let store = &db::shared(cx).read(cx).store;
    Feel::from_key(store.setting(FEEL).ok().flatten().as_deref())
}

pub fn set_feel(feel: Feel, cx: &mut App) -> malakt_core::Result<()> {
    db::shared(cx).update(cx, |db, _| db.store.set_setting(FEEL, feel.key()))?;
    FEEL_NOW.set(feel);
    cx.refresh_windows();
    tell_others(cx);
    Ok(())
}

pub fn density(cx: &App) -> Density {
    let store = &db::shared(cx).read(cx).store;
    Density::from_key(store.setting(DENSITY).ok().flatten().as_deref())
}

pub fn set_density(density: Density, cx: &mut App) -> malakt_core::Result<()> {
    db::shared(cx).update(cx, |db, _| db.store.set_setting(DENSITY, density.key()))?;
    cx.refresh_windows();
    tell_others(cx);
    Ok(())
}

pub fn text_zoom(cx: &App) -> TextZoom {
    let store = &db::shared(cx).read(cx).store;
    TextZoom::from_key(store.setting(TEXT_ZOOM).ok().flatten().as_deref())
}

pub fn set_text_zoom(zoom: TextZoom, cx: &mut App) -> malakt_core::Result<()> {
    db::shared(cx).update(cx, |db, _| {
        db.store.set_setting(TEXT_ZOOM, zoom.key().as_deref())
    })?;
    apply(choice(cx), None, cx);
    cx.refresh_windows();
    tell_others(cx);
    Ok(())
}

pub fn due_format(cx: &App) -> malakt_core::view::DueFormat {
    let store = &db::shared(cx).read(cx).store;
    malakt_core::view::DueFormat::from_key(store.setting(DUE_FORMAT).ok().flatten().as_deref())
}

pub fn set_due_format(
    format: malakt_core::view::DueFormat,
    cx: &mut App,
) -> malakt_core::Result<()> {
    let saved = (format != malakt_core::view::DueFormat::default()).then(|| format.key());
    db::shared(cx).update(cx, |db, _| db.store.set_setting(DUE_FORMAT, saved))?;
    cx.refresh_windows();
    tell_others(cx);
    Ok(())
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
    pub mode: Option<Choice>,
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
        malakt_core::appearance::THEMES
            .iter()
            .map(|p| Preset {
                name: p.name.into(),
                mode: p.mode.map(Choice::from_key),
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
            Some(Choice::Dark) => true,
            Some(Choice::Light) => false,
            _ => fallback,
        }
    }

    pub fn swatch(&self, dark: bool) -> (Color, Color) {
        let look = with_scene(self.look.clone(), &self.scene);
        let accent = look
            .accent
            .unwrap_or_else(|| malakt_core::palette::stock_color(dark, "primary.background"));
        let page = if dark { look.dark } else { look.light };
        (
            accent,
            page.unwrap_or_else(|| malakt_core::palette::stock_color(dark, "background")),
        )
    }

    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "mode": self.mode.map(Choice::key),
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

    fn from_json(value: &serde_json::Value) -> Option<Self> {
        let text = |key: &str| value[key].as_str();
        let color = |key: &str| text(key).and_then(Color::parse);
        let number = |key: &str, max: u8| value[key].as_u64().map(|n| n.min(u64::from(max)) as u8);
        Some(Preset {
            name: text("name")?.to_owned(),
            mode: text("mode").map(Choice::from_key),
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
            clear: number("clear", MAX_CLEAR)?,
            blur: number("blur", 100)?,
            cards: value["cards"].as_bool()?,
            floating: value["floating"].as_bool()?,
            density: Density::from_key(text("density")),
            feel: Feel::from_key(text("feel")),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub name: &'static str,
    pub overlay: bool,
    pub cards: bool,
    pub floating: bool,
    pub chat: Option<bool>,
}

impl Layout {
    pub const PATTERNS: [Layout; 5] = [
        Layout::new("重ねる詳細", true, false, false, None),
        Layout::new("一覧と詳細", false, false, false, Some(false)),
        Layout::new("3 カラム", false, false, false, Some(true)),
        Layout::new("カード", true, true, false, None),
        Layout::new("浮いたパネル", true, false, true, None),
    ];

    const fn new(
        name: &'static str,
        overlay: bool,
        cards: bool,
        floating: bool,
        chat: Option<bool>,
    ) -> Self {
        Layout {
            name,
            overlay,
            cards,
            floating,
            chat,
        }
    }

    pub fn shown(&self, chat: bool, cx: &App) -> bool {
        (self.overlay, self.cards, self.floating) == (overlay(cx), cards(cx), floating(cx))
            && self.chat.is_none_or(|wanted| wanted == chat)
    }
}

pub fn overlay(cx: &App) -> bool {
    switched(OVERLAY, cx)
}

pub fn set_overlay(on: bool, cx: &mut App) -> malakt_core::Result<()> {
    db::shared(cx).update(cx, |db, _| OVERLAY.write(&mut db.store, on))?;
    cx.refresh_windows();
    tell_others(cx);
    Ok(())
}

pub fn apply_layout(layout: &Layout, cx: &mut App) -> malakt_core::Result<()> {
    let saved = db::shared(cx).update(cx, |db, _| {
        db.store
            .set_layout(layout.overlay, layout.cards, layout.floating)
    });
    cx.refresh_windows();
    tell_others(cx);
    saved
}

pub fn color_of(shown: Hsla) -> Color {
    let rgb = Rgba::from(shown);
    Color::from([rgb.r, rgb.g, rgb.b])
}

pub fn hsla_of(color: Color) -> Hsla {
    let [r, g, b] = color.rgb();
    Rgba { r, g, b, a: 1. }.into()
}

pub fn choice(cx: &App) -> Choice {
    db::shared(cx)
        .read(cx)
        .store
        .setting(MODE)
        .ok()
        .flatten()
        .map(|key| Choice::from_key(&key))
        .unwrap_or_default()
}

pub fn look(cx: &App) -> Look {
    let store = &db::shared(cx).read(cx).store;
    let read = |key: &str| store.setting(key).ok().flatten();
    let color = |slot: Slot| read(slot.key()).and_then(|hex| Color::parse(&hex));
    Look {
        fonts: store.fonts().unwrap_or_default(),
        accent: color(Slot::Accent),
        light: color(Slot::Light),
        dark: color(Slot::Dark),
    }
}

fn switched(switch: Switch, cx: &App) -> bool {
    let store = &db::shared(cx).read(cx).store;
    switch.read(store).unwrap_or(switch.standard)
}

pub fn scene(cx: &App) -> Scene {
    let key = db::shared(cx).read(cx).store.setting(SCENE).ok().flatten();
    key.map_or(Scene::None, |key| Scene::from_key(&key))
}

pub fn clear(cx: &App) -> u8 {
    let store = &db::shared(cx).read(cx).store;
    CLEAR.read(store).unwrap_or(DEFAULT_CLEAR)
}

pub fn blur(cx: &App) -> u8 {
    let store = &db::shared(cx).read(cx).store;
    BLUR.read(store).unwrap_or(DEFAULT_BLUR)
}

pub fn cards(cx: &App) -> bool {
    switched(CARDS, cx)
}

pub fn floating(cx: &App) -> bool {
    switched(FLOAT, cx)
}

pub fn set_floating(on: bool, cx: &mut App) -> malakt_core::Result<()> {
    db::shared(cx).update(cx, |db, _| FLOAT.write(&mut db.store, on))?;
    let mode = Theme::global(cx).mode;
    repaint(mode, cx);
    cx.refresh_windows();
    tell_others(cx);
    Ok(())
}

pub fn current(name: &str, cx: &App) -> Preset {
    Preset {
        name: name.into(),
        mode: Some(choice(cx)),
        scene: scene(cx),
        look: look(cx),
        clear: clear(cx),
        blur: blur(cx),
        cards: cards(cx),
        floating: floating(cx),
        density: density(cx),
        feel: feel(cx),
    }
}

pub fn own_presets(cx: &App) -> Result<Vec<Preset>, String> {
    let store = &db::shared(cx).read(cx).store;
    let saved = store
        .setting(PRESETS)
        .map_err(|error| format!("保存したテーマを読めませんでした。{error}"))?;
    let Some(saved) = saved else {
        return Ok(Vec::new());
    };
    let broken = || "保存したテーマを読めませんでした（中身が壊れています）。".to_owned();
    let list: Vec<serde_json::Value> = serde_json::from_str(&saved).map_err(|_| broken())?;
    list.iter()
        .map(|value| Preset::from_json(value).ok_or_else(broken))
        .collect()
}

pub fn set_own_presets(presets: &[Preset], cx: &mut App) -> Result<(), String> {
    let list: Vec<_> = presets.iter().map(Preset::to_json).collect();
    let text = (!list.is_empty()).then(|| serde_json::Value::from(list).to_string());
    db::shared(cx)
        .update(cx, |db, _| db.store.set_setting(PRESETS, text.as_deref()))
        .map_err(|error| format!("テーマを保存できませんでした。{error}"))
}

pub fn apply_preset(preset: &Preset, window: &mut Window, cx: &mut App) -> Result<(), String> {
    let mode = preset.mode.unwrap_or_else(|| choice(cx));
    render(&preset.scene, false, 0)
        .map_err(|error| format!("テーマ「{}」を使えませんでした。{error}", preset.name))?;
    let hex = |color: Option<Color>| color.map(Color::hex);
    let flag = |row: Switch, on: bool| (row.key, row.saved(on).map(str::to_owned));
    let look = &preset.look;
    let values = [
        (MODE, Some(mode.key().to_owned())),
        (SCENE, preset.scene.key()),
        (FONTS, fonts_text(&look.fonts, DEFAULT_FONT)),
        (FONT, None),
        (Slot::Accent.key(), hex(look.accent)),
        (Slot::Light.key(), hex(look.light)),
        (Slot::Dark.key(), hex(look.dark)),
        (CLEAR.key, Some(preset.clear.min(MAX_CLEAR).to_string())),
        (BLUR.key, Some(preset.blur.min(100).to_string())),
        flag(CARDS, preset.cards),
        flag(FLOAT, preset.floating),
        (DENSITY, preset.density.key().map(str::to_owned)),
        (FEEL, preset.feel.key().map(str::to_owned)),
    ];
    let saved = db::shared(cx).update(cx, |db, _| {
        values
            .iter()
            .try_for_each(|(key, value)| db.store.set_setting(key, value.as_deref()))
    });
    install(&with_scene(self::look(cx), &scene(cx)), cx);
    apply(choice(cx), Some(window), cx);
    FEEL_NOW.set(saved_feel(cx));
    let alpha = 1. - f32::from(clear(cx)) / 100.;
    if let Some(backdrop) = cx.global_mut::<Shown>().backdrop.as_mut() {
        backdrop.alpha = alpha;
    }
    cx.refresh_windows();
    tell_others(cx);
    saved.map_err(|error| format!("テーマ「{}」を保存できませんでした。{error}", preset.name))?;
    match take_failure(cx) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

pub fn backdrop(cx: &App) -> Option<&Backdrop> {
    cx.try_global::<Shown>()?.backdrop.as_ref()
}

pub fn take_failure(cx: &mut App) -> Option<String> {
    cx.try_global::<Shown>()?;
    cx.global_mut::<Shown>().failed.take()
}

pub fn set_scene(scene: Scene, cx: &mut App) -> Result<(), String> {
    let dark = Theme::global(cx).mode.is_dark();
    let alpha = 1. - f32::from(clear(cx)) / 100.;
    let made = make((scene.clone(), dark, blur(cx)), alpha)?;
    let key = scene.key();
    db::shared(cx)
        .update(cx, |db, _| db.store.set_setting(SCENE, key.as_deref()))
        .map_err(|error| format!("背景の画像の選択を保存できませんでした。{error}"))?;
    cx.global_mut::<Shown>().backdrop = made;
    reload(cx);
    Ok(())
}

pub fn set_clear(value: u8, cx: &mut App) -> malakt_core::Result<()> {
    let value = value.min(MAX_CLEAR);
    db::shared(cx).update(cx, |db, _| CLEAR.write(&mut db.store, value))?;
    if let Some(backdrop) = cx.global_mut::<Shown>().backdrop.as_mut() {
        backdrop.alpha = 1. - f32::from(value) / 100.;
    }
    cx.refresh_windows();
    tell_others(cx);
    Ok(())
}

pub fn set_blur(value: u8, cx: &mut App) -> Result<(), String> {
    let value = value.min(100);
    db::shared(cx)
        .update(cx, |db, _| BLUR.write(&mut db.store, value))
        .map_err(|error| format!("ぼかしを保存できませんでした。{error}"))?;
    sync_backdrop(cx)?;
    cx.refresh_windows();
    tell_others(cx);
    Ok(())
}

pub fn set_cards(on: bool, cx: &mut App) -> malakt_core::Result<()> {
    db::shared(cx).update(cx, |db, _| CARDS.write(&mut db.store, on))?;
    cx.refresh_windows();
    tell_others(cx);
    Ok(())
}

fn sync_backdrop(cx: &mut App) -> Result<(), String> {
    let wanted = (scene(cx), Theme::global(cx).mode.is_dark(), blur(cx));
    if backdrop(cx).is_some_and(|b| b.made_from == wanted) {
        return Ok(());
    }
    let alpha = 1. - f32::from(clear(cx)) / 100.;
    let made = make(wanted, alpha);
    let shown = cx.global_mut::<Shown>();
    match made {
        Ok(backdrop) => {
            shown.backdrop = backdrop;
            Ok(())
        }
        Err(error) => {
            shown.backdrop = None;
            Err(error)
        }
    }
}

const FROST_BLUR: u8 = 70;

fn make(made_from: (Scene, bool, u8), alpha: f32) -> Result<Option<Backdrop>, String> {
    let (scene, dark, blur) = &made_from;
    let Some(image) = render(scene, *dark, *blur)? else {
        return Ok(None);
    };
    let frosted = render(scene, *dark, (*blur).max(FROST_BLUR))?.unwrap_or_else(|| image.clone());
    Ok(Some(Backdrop {
        image,
        frosted,
        alpha,
        made_from,
    }))
}

fn render(scene: &Scene, dark: bool, blur: u8) -> Result<Option<Arc<RenderImage>>, String> {
    let decoded = match scene {
        Scene::None => return Ok(None),
        Scene::File(path) => {
            let name = path.display();
            let bytes = std::fs::read(path)
                .map_err(|error| format!("背景の画像 {name} を読めませんでした。{error}"))?;
            image::load_from_memory(&bytes).map_err(|error| {
                format!(
                    "背景の画像 {name} を開けませんでした（PNG か JPEG を選んでください）。{error}"
                )
            })?
        }
        bundled => image::load_from_memory(bundled.bundled(dark).expect("同梱の画像"))
            .expect("同梱の画像は正しい JPEG"),
    };
    let width = if blur == 0 { 1920 } else { 480 };
    let small = if decoded.width() > width {
        decoded.resize(width, u32::MAX, image::imageops::FilterType::Triangle)
    } else {
        decoded
    };
    let mut pixels = small.into_rgba8();
    if blur > 0 {
        let sigma = f32::from(blur) * 0.12 * pixels.width() as f32 / 480.;
        pixels = image::imageops::blur(&pixels, sigma);
    }
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Some(Arc::new(RenderImage::new(vec![image::Frame::new(
        pixels,
    )]))))
}

fn with_scene(mut look: Look, scene: &Scene) -> Look {
    let colors = look.colors().with_scene(scene.key().as_deref());
    look.accent = colors.accent;
    look.light = colors.light;
    look.dark = colors.dark;
    look
}

pub fn shown(slot: Slot, cx: &App) -> Color {
    if let Some(color) = with_scene(look(cx), &scene(cx)).color(slot) {
        return color;
    }
    let theme = Theme::global(cx);
    let config = match slot {
        Slot::Accent if theme.mode.is_dark() => &theme.dark_theme,
        Slot::Accent | Slot::Light => &theme.light_theme,
        Slot::Dark => &theme.dark_theme,
    };
    let key = match slot {
        Slot::Accent => "primary.background",
        Slot::Light | Slot::Dark => "background",
    };
    malakt_core::palette::stock_color(config.mode.is_dark(), key)
}

pub fn strong_border(cx: &App) -> Hsla {
    use gpui_kit::component::theme::Colorize as _;
    let theme = Theme::global(cx);
    theme.border.mix_oklab(theme.foreground, 0.65)
}

pub fn fonts(cx: &App) -> Vec<String> {
    let mut names = cx.text_system().all_font_names();
    names.retain(|name| !name.starts_with('.') && name != DEFAULT_FONT);
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names.insert(0, DEFAULT_FONT.to_owned());
    names
}

pub fn init(cx: &mut App) {
    crate::fonts::init(cx);
    cx.set_global(Shown::default());
    FEEL_NOW.set(saved_feel(cx));
    install(&with_scene(look(cx), &scene(cx)), cx);
    apply(choice(cx), None, cx);
    Theme::update(cx, |theme| theme.cursor_blink = cursor_blink());
    crate::ipc::on_note(CHANGED, |_, _, cx| follow_others(cx), cx);
    cx.global_mut::<Shown>().saved = saved(cx);
    cx.observe(&db::shared(cx), |_, cx| follow_saved(cx))
        .detach();
}

pub const BLINK_IDLE: std::time::Duration = std::time::Duration::from_secs(10);

pub fn cursor_blink() -> gpui_kit::component::input::CursorBlink {
    gpui_kit::component::input::CursorBlink::default().with_idle_timeout(BLINK_IDLE)
}

pub fn set(choice: Choice, window: &mut Window, cx: &mut App) -> malakt_core::Result<()> {
    apply(choice, Some(window), cx);
    let saved = db::shared(cx).update(cx, |db, _| db.store.set_setting(MODE, Some(choice.key())));
    tell_others(cx);
    saved
}

pub fn set_fonts(fonts: &[String], cx: &mut App) -> malakt_core::Result<()> {
    db::shared(cx).update(cx, |db, _| db.store.set_fonts(fonts))?;
    reload(cx);
    Ok(())
}

pub fn mono_fonts(cx: &App) -> Option<Vec<String>> {
    let fonts = db::shared(cx).read(cx).store.mono_fonts().ok()?;
    Some(fonts).filter(|fonts| !fonts.is_empty())
}

pub fn set_mono_fonts(fonts: Option<&[String]>, cx: &mut App) -> malakt_core::Result<()> {
    let fonts = fonts.unwrap_or_default();
    db::shared(cx).update(cx, |db, _| db.store.set_mono_fonts(fonts))?;
    reload(cx);
    Ok(())
}

pub fn set_color(slot: Slot, color: Option<Color>, cx: &mut App) -> malakt_core::Result<()> {
    let hex = color.map(Color::hex);
    db::shared(cx).update(cx, |db, _| db.store.set_setting(slot.key(), hex.as_deref()))?;
    reload(cx);
    Ok(())
}

fn reload(cx: &mut App) {
    install(&with_scene(look(cx), &scene(cx)), cx);
    let mode = Theme::global(cx).mode;
    repaint(mode, cx);
    tell_others(cx);
}

const CHANGED: &str = "theme.changed";

fn saved(cx: &App) -> Saved {
    let store = &db::shared(cx).read(cx).store;
    let slots = Slot::ALL.map(Slot::key);
    let keys = LOOK.into_iter().chain(slots);
    keys.map(|key| store.setting(key).ok().flatten()).collect()
}

fn follow_saved(cx: &mut App) {
    if cx.global::<Shown>().saved != saved(cx) {
        follow_others(cx);
    }
}

fn tell_others(cx: &mut App) {
    cx.global_mut::<Shown>().saved = saved(cx);
    crate::ipc::send_note(None, CHANGED, serde_json::Value::Null, cx);
}

fn follow_others(cx: &mut App) {
    cx.global_mut::<Shown>().saved = saved(cx);
    FEEL_NOW.set(saved_feel(cx));
    install(&with_scene(look(cx), &scene(cx)), cx);
    apply(choice(cx), None, cx);
    let alpha = 1. - f32::from(clear(cx)) / 100.;
    if let Some(backdrop) = cx.global_mut::<Shown>().backdrop.as_mut() {
        backdrop.alpha = alpha;
    }
    cx.refresh_windows();
}

pub fn system_changed(window: &mut Window, cx: &mut App) {
    crate::page_tone::follow_device(is_dark(window.appearance()));
    if choice(cx) == Choice::System {
        apply(Choice::System, Some(window), cx);
    }
}

fn themes(look: &Look) -> ThemeSet {
    serde_json::from_value(overlaid(look)).expect("重ねたあとも正しい配色")
}

fn overlaid(look: &Look) -> serde_json::Value {
    malakt_core::palette::overlaid(look.fonts.first().map(String::as_str), &look.colors())
}

fn install(look: &Look, cx: &mut App) {
    let theme = Theme::global_mut(cx);
    for config in themes(look).themes {
        if config.mode.is_dark() {
            theme.dark_theme = Rc::new(config);
        } else {
            theme.light_theme = Rc::new(config);
        }
    }
}

fn is_dark(appearance: WindowAppearance) -> bool {
    match appearance {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => true,
        WindowAppearance::Light | WindowAppearance::VibrantLight => false,
    }
}

fn apply(choice: Choice, window: Option<&mut Window>, cx: &mut App) {
    let mode = match choice {
        Choice::Light => ThemeMode::Light,
        Choice::Dark => ThemeMode::Dark,
        Choice::System => {
            let appearance = window
                .as_ref()
                .map(|window| window.appearance())
                .unwrap_or_else(|| cx.window_appearance());
            if is_dark(appearance) {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            }
        }
    };
    crate::page_tone::choose(match choice {
        Choice::System => None,
        Choice::Light => Some(Tone::Light),
        Choice::Dark => Some(Tone::Dark),
    });
    repaint(mode, cx);
}

fn repaint(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
    if let Err(error) = sync_backdrop(cx) {
        cx.global_mut::<Shown>().failed = Some(error);
    }
    let zoom = text_zoom(cx);
    ZOOM_NOW.set(zoom);
    let zoom = zoom.factor();
    Theme::update(cx, |theme| {
        theme.font_size *= crate::TEXT_SCALE * zoom;
        theme.mono_font_size = gpui_kit::px(MONO_SIZE * zoom);
        theme.scrollbar_mode = gpui_kit::component::scroll::ScrollbarMode::Always;
        theme.focus_ring = false;
    });
    crate::fonts::refresh(cx);
    sync_corners(cx);
}

#[cfg(test)]
mod tests {
    use super::{make, overlaid, themes, Color, Look, Scene, BLINK_IDLE};

    #[test]
    fn the_text_size_steps_through_the_levels_and_is_saved_as_a_percent() {
        use super::TextZoom;
        let standard = TextZoom::default();
        assert_eq!(standard.percent(), 100);
        assert_eq!(standard.key(), None);
        assert_eq!(standard.larger().percent(), 110);
        assert_eq!(standard.smaller().percent(), 90);
        assert_eq!(TextZoom::new(200).larger().percent(), 200);
        assert_eq!(TextZoom::new(50).smaller().percent(), 50);
        assert_eq!(TextZoom::new(130).larger().percent(), 150);
        assert_eq!(TextZoom::new(130).smaller().percent(), 125);
        assert_eq!(TextZoom::new(125).label(), "125%");
        assert_eq!(TextZoom::new(125).key().as_deref(), Some("125"));
        assert_eq!(TextZoom::from_key(Some("150")).percent(), 150);
        assert_eq!(TextZoom::from_key(None), standard);
        assert_eq!(TextZoom::new(150).factor(), 1.5);
    }

    #[test]
    fn the_caret_stops_blinking_when_idle() {
        let blink = super::cursor_blink();
        assert!(!blink.is_steady());
        assert_eq!(blink.idle_timeout(), Some(BLINK_IDLE));
    }

    fn roughness(image: &gpui_kit::RenderImage) -> f64 {
        let width = image.size(0).width.0 as usize * 4;
        let bytes = image.as_bytes(0).unwrap();
        let mut total = 0u64;
        let mut count = 0u64;
        for line in bytes.chunks(width) {
            for (a, b) in line.iter().zip(&line[4..]) {
                total += u64::from(a.abs_diff(*b));
                count += 1;
            }
        }
        total as f64 / count as f64
    }

    #[test]
    fn panels_over_the_list_get_a_more_blurred_backdrop() {
        let backdrop = make((Scene::Sky, true, 10), 0.5).unwrap().unwrap();
        assert!(roughness(&backdrop.frosted) < roughness(&backdrop.image));
        assert!(make((Scene::None, true, 10), 0.5).unwrap().is_none());
    }

    #[test]
    fn layout_patterns_keep_their_name_and_flags() {
        let made = super::Layout::new("一覧と詳細", false, false, false, Some(false));
        assert_eq!(made, super::Layout::PATTERNS[1]);
        assert_eq!(
            (
                made.name,
                made.overlay,
                made.cards,
                made.floating,
                made.chat
            ),
            ("一覧と詳細", false, false, false, Some(false))
        );
    }

    #[test]
    fn chosen_fonts_and_colors_make_a_light_and_a_dark_theme() {
        let look = Look {
            fonts: vec!["Noto Sans".into(), "Noto Sans SC".into()],
            accent: Color::parse("#ffee00"),
            light: Color::parse("#fdf6e3"),
            dark: Color::parse("#002b36"),
        };
        let made = themes(&look).themes;
        assert_eq!(made.len(), 2);
        let set = overlaid(&look);
        for theme in set["themes"].as_array().unwrap() {
            assert_eq!(theme["font.family"], "Noto Sans");
        }
        assert_eq!(set["themes"][0]["colors"]["background"], "#fdf6e3");
        assert_eq!(set["themes"][1]["colors"]["background"], "#002b36");
    }

    #[test]
    fn presets_round_trip_and_stay_readable() {
        use super::{Preset, Scene};
        let mut names = std::collections::HashSet::new();
        for mut preset in Preset::recommended() {
            assert!(
                names.insert(preset.name.clone()),
                "{} が 2 つある",
                preset.name
            );
            themes(&super::with_scene(preset.look.clone(), &preset.scene));
            preset.look.fonts = vec!["Noto Serif".into(), "Noto Sans SC".into()];
            assert_eq!(Preset::from_json(&preset.to_json()), Some(preset.clone()));
            if preset.scene != Scene::None {
                assert!(
                    preset.scene.bundled(false).is_some() && preset.scene.bundled(true).is_some()
                );
            }
        }
        let own = Preset {
            scene: Scene::File("/絵/海.png".into()),
            ..Preset::recommended().remove(1)
        };
        assert_eq!(Preset::from_json(&own.to_json()), Some(own));
        assert_eq!(Preset::from_json(&serde_json::json!({ "name": "x" })), None);
    }

    #[test]
    fn old_presets_keep_their_font() {
        use super::Preset;
        let mut old = Preset::recommended().remove(0).to_json();
        old.as_object_mut().unwrap().remove("fonts");
        old["font"] = "Noto Serif".into();
        let read = Preset::from_json(&old).unwrap();
        assert_eq!(read.look.fonts, ["Noto Serif"]);
    }
}
