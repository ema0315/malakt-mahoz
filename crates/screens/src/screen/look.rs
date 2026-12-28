use anyhow::Result;
use base64::Engine;
use malakt_core::settings::{self, Density, Feel, Mode, TextZoom};
use malakt_core::{appearance::scene_colors, drift, glyph, icon, palette, Store, WORKSPACE_COLORS};
use serde_json::{json, Map, Value};

use super::DEFAULT_WORKSPACE_ICON;

pub const OWN_SCENE: &str = "file:";

pub const SETTLE: u64 = 600;
pub const CHECK: u64 = 3000;

pub fn scene_named(name: &str) -> bool {
    scene_colors(name).is_some() || name.starts_with(OWN_SCENE)
}

fn scene(s: &Store) -> Result<Option<String>> {
    Ok(s.setting(settings::SCENE)?.filter(|name| scene_named(name)))
}

pub fn tokens(s: &Store) -> Result<[Value; 2]> {
    let colors = palette::Colors {
        accent: color(s, settings::COLORS[0].1)?,
        light: color(s, settings::COLORS[1].1)?,
        dark: color(s, settings::COLORS[2].1)?,
    }
    .with_scene(scene(s)?.as_deref());
    let mut themes = palette::overlaid(None, &colors);
    Ok([0, 1].map(|at| themes["themes"][at]["colors"].take()))
}

pub fn look(s: &Store) -> Result<Value> {
    let [light, dark] = tokens(s)?;
    let density = Density::from_key(s.setting(settings::DENSITY)?.as_deref());
    let share = |of: f32| (f64::from(of) * 100.).round() / 100.;
    let columns = s.setting("mobile.columns")?;
    let name = s
        .setting(settings::APP_NAME)?
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty());
    let icon = s.setting(settings::APP_ICON)?;
    let tint = s
        .setting("app.icon_color")?
        .as_deref()
        .and_then(palette::tint);
    Ok(json!({
        "light":light,"dark":dark,"settle":SETTLE,"check":CHECK,
        "theme":Mode::from_key(&s.setting(settings::MODE)?.unwrap_or_default()).key(),
        "zoom":TextZoom::from_key(s.setting(settings::TEXT_ZOOM)?.as_deref()).percent(),
        "fonts":s.fonts()?,
        "monos":s.mono_fonts()?,
        "scene":scene(s)?,
        "clear":settings::CLEAR.read(s)?,
        "blur":settings::BLUR.read(s)?,
        "floating":settings::FLOAT.read(s)?,
        "cards":settings::CARDS.read(s)?,
        "beside":!settings::OVERLAY.read(s)?,
        "columns":columns.and_then(|n| n.parse::<u32>().ok()).unwrap_or(2),
        "feel":Feel::from_key(s.setting(settings::FEEL)?.as_deref()).key().unwrap_or_default(),
        "rows":share(density.rows()),
        "cardRows":share(density.cards()),
        "appName":name.unwrap_or_else(|| "Malakt Mahoz".into()),
        "appNamed":!settings::NAME_HIDDEN.read(s)?,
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

pub fn greeter(s: &Store) -> Result<Value> {
    if !malakt_core::lock::shows_bot(s)? {
        return Ok(json!({"shows":false}));
    }
    let Ok(bot) = s.main_ai_bot() else {
        return Ok(json!({"shows":true,"face":{}}));
    };
    let icon = bot.icon_name().to_owned();
    Ok(json!({
        "shows":true,
        "face":{"icon":icon,"tint":bot.color.as_deref().and_then(palette::tint)},
        "art":draw(s, &[icon])?
    }))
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
                outlined(&svg)?
            }
        };
        out.insert(name.clone(), drawing);
    }
    Ok(Value::Object(out))
}

pub fn outlined(svg: &[u8]) -> Result<Value> {
    let outline = malakt_ai::picture::outline(svg).map_err(anyhow::Error::msg)?;
    let lines: Vec<Value> = outline
        .shapes
        .iter()
        .map(|s| json!({"path":s.path,"fill":s.fill,"stroke":s.stroke}))
        .collect();
    Ok(json!({"box":outline.width.max(outline.height),"outlines":lines}))
}

fn picture(s: &Store, name: &str) -> Result<Option<String>> {
    if !icon::is_custom(name) {
        return Ok(None);
    }
    Ok(s.custom_icon(name)?
        .and_then(|bytes| malakt_ai::picture::badge_png(&bytes))
        .map(|png| base64::engine::general_purpose::STANDARD.encode(png)))
}
