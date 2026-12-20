use super::{invalid, Form, Result, Store, Value, Values};
use malakt_core::appearance::{scene_colors, Theme, THEMES};
use serde_json::json;

const KEYS: [&str; 8] = [
    "scene",
    "scene.clear",
    "scene.blur",
    "color.accent",
    "color.background.light",
    "color.background.dark",
    "feel",
    "panels.float",
];

fn settings(t: &Theme) -> Values {
    let mut colors = Values::new();
    for (key, value) in [
        ("scene", t.scene),
        ("color.accent", t.accent),
        ("color.background.light", t.light),
        ("color.background.dark", t.dark),
        ("feel", t.feel),
        ("panels.float", t.scene.map(|_| "1")),
    ] {
        if let Some(v) = value {
            colors.insert(key.into(), v.into());
        }
    }
    colors.insert("scene.clear".into(), t.clear.to_string());
    colors.insert("scene.blur".into(), t.blur.to_string());
    colors
}

fn read(s: &Store) -> Result<Values> {
    let mut result = Values::new();
    for key in KEYS {
        if let Some(v) = s.setting(key)? {
            result.insert(key.into(), v);
        }
    }
    Ok(result)
}

fn selected(current: &Values) -> Option<&'static Theme> {
    THEMES.iter().find(|theme| {
        let expected = settings(theme);
        KEYS.iter().all(|&key| {
            (theme.scene.is_none() && matches!(key, "scene.clear" | "scene.blur"))
                || current.get(key) == expected.get(key)
        })
    })
}

fn palette(data: &Values) -> Value {
    let name = data.get("scene").map(String::as_str).unwrap_or_default();
    let defaults = scene_colors(name);
    let color = |key: &str, i: usize| {
        data.get(key)
            .map(String::as_str)
            .or_else(|| defaults.map(|c| c[i]))
    };
    let number = |key: &str, fallback: u8, max| {
        data.get(key)
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(fallback)
            .min(max)
    };
    json!({
        "scene":defaults.map(|_|name),
        "accent":color("color.accent",0),
        "light":color("color.background.light",1),
        "dark":color("color.background.dark",2),
        "clear":number("scene.clear",40,70),
        "blur":number("scene.blur",30,100)
    })
}

pub(super) fn home(s: &Store) -> Result<Value> {
    let data = read(s)?;
    let mut look = palette(&data);
    let active = selected(&data);
    look["id"] = json!(active.map_or("custom", |p| p.id));
    look["mono"] = json!(active.is_some_and(|p| p.mono));
    Ok(look)
}

pub(super) fn field(s: &Store, form: &mut Form) -> Result<()> {
    let current = read(s)?;
    let active = selected(&current);
    let mut options = Vec::new();
    if active.is_none() {
        options.push(json!({"id":"custom","name":"カスタム","palette":palette(&current)}));
    }
    for t in THEMES {
        options.push(json!({
            "id":t.id,"name":t.name,"palette":palette(&settings(&t)),
            "mode":t.mode,"density":if t.compact { "compact" } else { "standard" }
        }));
    }
    form.values
        .insert("appearance".into(), serde_json::to_string(&current)?);
    form.add(
        "preset",
        "テーマ",
        active.map_or("custom", |p| p.id),
        "preset",
        options,
    );
    Ok(())
}

pub(super) fn save(s: &mut Store, id: &str) -> Result<()> {
    if selected(&read(s)?).map_or("custom", |p| p.id) == id {
        return Ok(());
    }
    let theme = THEMES
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| invalid("テーマを選んでください"))?;
    let values = settings(theme);
    for key in KEYS {
        s.set_setting(key, values.get(key).map(String::as_str))?;
    }
    Ok(())
}
