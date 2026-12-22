use super::{invalid, Form, Result, Store, Value, Values};
use crate::screen::look::scene_named;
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
        "scene":Some(name).filter(|name| scene_named(name)),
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
    for key in [
        "list.cards",
        "panels.float",
        "panel.overlay",
        "font.family",
        "font.mono",
        "feel",
        "text.zoom",
        "app.name",
        "app.name_hidden",
        "app.icon",
        "due.format",
        "mobile.columns",
    ] {
        look[key] = json!(s.setting(key)?);
    }
    Ok(look)
}

pub(super) fn field(s: &Store, form: &mut Form) -> Result<()> {
    let current = read(s)?;
    let active = selected(&current);
    let value =
        |key: &str, default: &str| current.get(key).cloned().unwrap_or_else(|| default.into());
    let choices = |list: &[(&str, &str)]| {
        list.iter()
            .map(|(id, name)| super::option(id, name))
            .collect::<Vec<_>>()
    };
    let scenes = [
        ("", "なし"),
        ("sky", "青い空"),
        ("forest", "森"),
        ("dusk", "夕暮れ"),
    ];
    form.choice("Scene", "背景の画像", value("scene", ""), choices(&scenes));
    for (key, label, n, default, max) in [
        ("Clear", "透明度", "scene.clear", "40", 70),
        ("Blur", "ぼかし", "scene.blur", "30", 100),
    ] {
        form.add(
            key,
            label,
            value(n, default),
            "range",
            vec![json!({"max":max})],
        );
    }
    for (index, (id, key)) in [
        ("Accent", "color.accent"),
        ("Light", "color.background.light"),
        ("Dark", "color.background.dark"),
    ]
    .into_iter()
    .enumerate()
    {
        let defaults = scenes
            .iter()
            .filter_map(|(scene, _)| {
                scene_colors(scene).map(|colors| super::option(scene, colors[index]))
            })
            .collect();
        form.add(id, id, value(key, ""), "color", defaults);
    }
    form.choice(
        "Feel",
        "ホバー",
        value("feel", ""),
        choices(&[
            ("", "標準"),
            ("glass", "ガラス"),
            ("crisp", "くっきり"),
            ("tint", "色づく"),
        ]),
    );
    form.choice(
        "TextZoom",
        "文字の大きさ",
        s.setting("text.zoom")?.unwrap_or_else(|| "100".into()),
        [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200]
            .into_iter()
            .map(|n| super::option(&n.to_string(), &format!("{n}%")))
            .collect(),
    );
    let layout = if s.setting("list.cards")?.as_deref() == Some("1") {
        "cards"
    } else if value("panels.float", "") == "1" {
        "float"
    } else if s.setting("panel.overlay")?.as_deref() != Some("0") {
        "overlay"
    } else if s.setting("mobile.columns")?.as_deref() == Some("3") {
        "three"
    } else {
        "split"
    };
    form.choice(
        "Layouts",
        "レイアウト",
        layout,
        choices(&[
            ("overlay", "重ねる詳細"),
            ("split", "一覧と詳細"),
            ("three", "3 カラム"),
            ("cards", "カード"),
            ("float", "浮いたパネル"),
        ]),
    );
    let mut options = Vec::new();
    if active.is_none() {
        options.push(json!({"id":"custom","name":"カスタム","palette":palette(&current)}));
    }
    for t in THEMES {
        options.push(json!({
            "id":t.id,"name":t.name,"palette":palette(&settings(&t)),
            "values":{
            "theme":t.mode.unwrap_or("system"),"density":if t.compact { "compact" } else { "standard" },
            "Scene":t.scene.unwrap_or_default(),"Clear":t.clear.to_string(),"Blur":t.blur.to_string(),
            "Accent":t.accent.unwrap_or_default(),"Light":t.light.unwrap_or_default(),"Dark":t.dark.unwrap_or_default(),
            "Float":t.scene.is_some().to_string(),"Feel":t.feel.unwrap_or_default(),"Cards":"false",
            "Layouts":if t.scene.is_some(){"float"}else{"overlay"}
            }
        }));
    }
    let saved = s.setting("presets")?.unwrap_or_else(|| "[]".into());
    let presets: Vec<Value> =
        serde_json::from_str(&saved).map_err(|_| invalid("保存したテーマを読めません"))?;
    for (index, theme) in presets.iter().enumerate() {
        let get = |key: &str| theme[key].as_str().unwrap_or_default();
        let field = |key: &str, default: &str| theme[key].as_str().unwrap_or(default).to_owned();
        let scene = get("scene");
        if !scene.is_empty() && scene_colors(scene).is_none() {
            continue;
        }
        let floating = theme["floating"].as_bool().unwrap_or(false);
        let cards = theme["cards"].as_bool().unwrap_or(false);
        let mut data = Values::new();
        for (key, name) in [
            ("scene", "scene"),
            ("color.accent", "accent"),
            ("color.background.light", "light"),
            ("color.background.dark", "dark"),
        ] {
            if !get(name).is_empty() {
                data.insert(key.into(), get(name).into());
            }
        }
        let clear = theme["clear"].as_u64().unwrap_or(40).min(70).to_string();
        let blur = theme["blur"].as_u64().unwrap_or(30).min(100).to_string();
        data.insert("scene.clear".into(), clear.clone());
        data.insert("scene.blur".into(), blur.clone());
        options.push(json!({
            "id":format!("saved-{index}"),"name":get("name"),"palette":palette(&data),
            "values":{"theme":field("mode","system"),"density":field("density","standard"),
                "Scene":scene,"Clear":clear,"Blur":blur,"Accent":get("accent"),"Dark":get("dark"),"Light":get("light"),
                "Font":theme["fonts"][0].as_str().unwrap_or(get("font")),
                "Float":floating.to_string(),"Cards":cards.to_string(),"Feel":get("feel"),
                "Layouts":if cards {"cards"} else if floating {"float"} else {"overlay"}}
        }));
    }
    form.values.insert("presetName".into(), String::new());
    form.values.insert("savedThemes".into(), saved);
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

pub(super) fn save_presets(s: &mut Store, v: &mut Values, old: &Values) -> Result<()> {
    let name = v.get("presetName").map_or("", |x| x.trim()).to_owned();
    let editing = v
        .keys()
        .any(|key| key.starts_with("rename.saved-") || key.starts_with("remove.saved-"));
    if name.is_empty() && !editing {
        return Ok(());
    }
    let entries: Vec<Value> = serde_json::from_str(&old["savedThemes"])
        .map_err(|_| invalid("保存したテーマを読めません"))?;
    let mut presets = Vec::new();
    let mut changed_names = vec![];
    for (index, mut entry) in entries.into_iter().enumerate() {
        let rename = v.remove(&format!("rename.saved-{index}"));
        if let Some(expected) = v.remove(&format!("remove.saved-{index}")) {
            if entry["name"] != expected {
                return Err(invalid("削除するテーマを確認してください"));
            }
            continue;
        }
        if let Some(new_name) = rename {
            let next = new_name.trim();
            if next.is_empty() || !entry["name"].is_string() {
                return Err(invalid("テーマの名前を入力してください"));
            }
            if entry["name"] != next {
                entry["name"] = json!(next);
                changed_names.push(presets.len());
            }
        }
        presets.push(entry);
    }
    if old.keys().ne(v.keys()) {
        return Err(invalid("項目が変わりました。開き直してください"));
    }
    if !name.is_empty() {
        changed_names.push(presets.len());
        let text = |id: &str| super::optional(v[id].trim());
        presets.push(json!({"name":name,"mode":v["theme"],"scene":text("Scene"),"fonts":text("Font").into_iter().collect::<Vec<_>>(),
            "accent":text("Accent"),"light":text("Light"),"dark":text("Dark"),"clear":v["Clear"].parse::<u8>().unwrap_or(40),
            "blur":v["Blur"].parse::<u8>().unwrap_or(30),"density":v["density"],"feel":text("Feel"),
            "cards":v["Cards"]=="true","floating":v["Float"]=="true"}));
    }
    for index in changed_names {
        let name = presets[index]["name"].as_str().unwrap_or_default();
        if presets
            .iter()
            .enumerate()
            .any(|(i, p)| i != index && p["name"] == name)
            || name == "カスタム"
            || THEMES.iter().any(|t| t.name == name)
        {
            return Err(invalid(
                "同じ名前のテーマがあります。別の名前で保存してください",
            ));
        }
    }
    let saved = (!presets.is_empty()).then(|| json!(presets).to_string());
    s.set_setting("presets", saved.as_deref())?;
    Ok(())
}

pub(super) fn save(s: &mut Store, v: &Values, old: &Values) -> Result<()> {
    let changed = |id: &str| v[id] != old[id];
    if changed("preset") && !v["preset"].starts_with("saved-") {
        let theme = THEMES
            .iter()
            .find(|p| p.id == v["preset"])
            .ok_or_else(|| invalid("テーマを選んでください"))?;
        let values = settings(theme);
        for key in KEYS {
            s.set_setting(key, values.get(key).map(String::as_str))?;
        }
    }
    for (id, key) in [
        ("Scene", "scene"),
        ("Clear", "scene.clear"),
        ("Blur", "scene.blur"),
        ("Feel", "feel"),
        ("Accent", "color.accent"),
        ("Dark", "color.background.dark"),
        ("Light", "color.background.light"),
        ("TextZoom", "text.zoom"),
    ] {
        if !changed(id) {
            continue;
        }
        let text = v[id].trim();
        let valid = match id {
            "Scene" => text.is_empty() || scene_named(text),
            "Clear" => text.parse::<u8>().is_ok_and(|n| n <= 70),
            "Blur" => text.parse::<u8>().is_ok_and(|n| n <= 100),
            "TextZoom" => text.parse::<u16>().is_ok_and(|n| (50..=200).contains(&n)),
            "Feel" => matches!(text, "" | "glass" | "crisp" | "tint"),
            _ => {
                text.is_empty()
                    || (text.len() == 7
                        && text.starts_with('#')
                        && text[1..].bytes().all(|b| b.is_ascii_hexdigit()))
            }
        };
        if !valid {
            return Err(invalid(match id {
                "TextZoom" => "文字の大きさは 50〜200% の範囲で指定してください",
                "Accent" | "Dark" | "Light" => "色を選び直すか、標準に戻してください",
                _ => "背景と表示の設定を確認してください",
            }));
        }
        s.set_setting(key, super::optional(text).as_deref())?;
    }
    if changed("Layouts") {
        let value = v["Layouts"].as_str();
        s.set_setting(
            "panel.overlay",
            matches!(value, "split" | "three").then_some("0"),
        )?;
        s.set_setting("mobile.columns", (value == "three").then_some("3"))?;
        s.set_setting("list.cards", (value == "cards").then_some("1"))?;
        s.set_setting("panels.float", (value == "float").then_some("1"))?;
    }
    Ok(())
}
