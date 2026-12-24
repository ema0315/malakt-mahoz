use anyhow::Result;
use base64::Engine;
use malakt_core::{appearance::scene_colors, drift, glyph, icon, palette, Store, WORKSPACE_COLORS};
use serde_json::{json, Map, Value};

use super::DEFAULT_WORKSPACE_ICON;
use crate::native;

pub const OWN_SCENE: &str = "file:";

pub const SETTLE: u64 = 600;
pub const CHECK: u64 = 3000;

pub fn scene_named(name: &str) -> bool {
    scene_colors(name).is_some() || name.starts_with(OWN_SCENE)
}

fn scene(s: &Store) -> Result<Option<String>> {
    Ok(s.setting("scene")?.filter(|name| scene_named(name)))
}

pub fn tokens(s: &Store) -> Result<[Value; 2]> {
    let colors = palette::Colors {
        accent: color(s, "color.accent")?,
        light: color(s, "color.background.light")?,
        dark: color(s, "color.background.dark")?,
    }
    .with_scene(scene(s)?.as_deref());
    let mut themes = palette::overlaid(None, &colors);
    Ok([0, 1].map(|at| themes["themes"][at]["colors"].take()))
}

pub fn look(s: &Store) -> Result<Value> {
    let [light, dark] = tokens(s)?;
    let number = |key: &str, fallback: u32| -> Result<u32> {
        Ok(s.setting(key)?
            .and_then(|v| v.parse().ok())
            .unwrap_or(fallback))
    };
    let on = |key: &str| -> Result<bool> { Ok(s.setting(key)?.as_deref() == Some("1")) };
    let (rows, cards) = match s.setting("density")?.as_deref() {
        Some("roomy") => (1.2, 1.15),
        Some("compact") => (0.75, 0.85),
        _ => (1., 1.),
    };
    let name = s
        .setting("app.name")?
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty());
    let icon = s.setting("app.icon")?;
    let tint = s
        .setting("app.icon_color")?
        .as_deref()
        .and_then(palette::tint);
    Ok(json!({
        "light":light,"dark":dark,"settle":SETTLE,"check":CHECK,
        "theme":s.setting("theme")?.unwrap_or_else(|| "system".into()),
        "zoom":number("text.zoom", 100)?,
        "fonts":s.fonts()?,
        "monos":native::mono_fonts(s)?,
        "scene":scene(s)?,
        "clear":number("scene.clear", 40)?.min(70),
        "blur":number("scene.blur", 30)?.min(100),
        "floating":on("panels.float")?,
        "cards":on("list.cards")?,
        "beside":s.setting("panel.overlay")?.as_deref() == Some("0"),
        "columns":number("mobile.columns", 2)?,
        "feel":s.setting("feel")?.unwrap_or_default(),
        "rows":rows,
        "cardRows":cards,
        "appName":name.unwrap_or_else(|| "Malakt Mahoz".into()),
        "appNamed":s.setting("app.name_hidden")?.is_none(),
        "homeIcon":icon.as_deref().and_then(|icon| home(icon, tint)),
        "appIcon":icon,
        "appTint":tint
    }))
}

pub fn home(icon: &str, tint: Option<&str>) -> Option<String> {
    let color = WORKSPACE_COLORS
        .into_iter()
        .find(|name| tint.is_some() && palette::tint(name) == tint);
    glyph::home_icon(icon, color)
}

fn color(s: &Store, key: &str) -> Result<Option<palette::Color>> {
    Ok(s.setting(key)?.as_deref().and_then(palette::Color::parse))
}

pub fn draw(s: &Store, names: &[String]) -> Result<Value> {
    let mut out = Map::new();
    for name in names {
        let drawing = match picture(s, name)? {
            Some(image) => json!({"image":image}),
            None => {
                let svg = name
                    .strip_prefix("backdrop/")
                    .and_then(drift::svg)
                    .map(|svg| svg.as_bytes().to_vec())
                    .or_else(|| glyph::drawing(name))
                    .or_else(|| glyph::drawing(DEFAULT_WORKSPACE_ICON))
                    .unwrap_or_default();
                let outline = malakt_ai::picture::outline(&svg).map_err(anyhow::Error::msg)?;
                let lines: Vec<Value> = outline
                    .shapes
                    .iter()
                    .map(|s| json!({"path":s.path,"fill":s.fill,"stroke":s.stroke}))
                    .collect();
                json!({"box":outline.width.max(outline.height),"outlines":lines})
            }
        };
        out.insert(name.clone(), drawing);
    }
    Ok(Value::Object(out))
}

fn picture(s: &Store, name: &str) -> Result<Option<String>> {
    if !icon::is_custom(name) {
        return Ok(None);
    }
    Ok(s.custom_icon(name)?
        .and_then(|bytes| malakt_ai::picture::badge_png(&bytes))
        .map(|png| base64::engine::general_purpose::STANDARD.encode(png)))
}
