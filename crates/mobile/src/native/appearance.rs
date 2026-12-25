use super::{invalid, Form, Result, Store, Value, Values};
use crate::screen::look::scene_named;
use malakt_core::appearance::{fonts_text, parse_fonts, scene_colors, Theme, STOCK_FONT, THEMES};
use malakt_core::settings::{self, Feel, TextZoom, BLUR, CLEAR, COLORS};
use serde_json::json;

const KEYS: [&str; 8] = [
    settings::SCENE,
    CLEAR.key,
    BLUR.key,
    COLORS[0].1,
    COLORS[1].1,
    COLORS[2].1,
    settings::FEEL,
    settings::FLOAT.key,
];

fn themed(t: &Theme) -> Values {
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
        let expected = themed(theme);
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
    let number = |row: settings::Percent| row.of(data.get(row.key).map(String::as_str));
    json!({
        "scene":Some(name).filter(|name| scene_named(name)),
        "accent":color("color.accent",0),
        "light":color("color.background.light",1),
        "dark":color("color.background.dark",2),
        "clear":number(CLEAR),
        "blur":number(BLUR)
    })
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
    form.choice("Scene", value("scene", ""), choices(&scenes));
    for row in [CLEAR, BLUR] {
        form.add(
            row.id,
            value(row.key, &row.standard.to_string()),
            "range",
            vec![json!({"max":row.max})],
        );
    }
    for (index, (id, key)) in COLORS.into_iter().enumerate() {
        let defaults = scenes
            .iter()
            .filter_map(|(scene, _)| {
                scene_colors(scene).map(|colors| super::option(scene, colors[index]))
            })
            .collect();
        form.add(id, value(key, ""), "color", defaults);
    }
    form.choice(
        "Feel",
        value("feel", ""),
        Feel::ALL
            .map(|feel| super::option(feel.key().unwrap_or_default(), feel.label()))
            .into(),
    );
    form.choice(
        "TextZoom",
        TextZoom::from_key(s.setting(settings::TEXT_ZOOM)?.as_deref()).percent(),
        TextZoom::LEVELS
            .map(|n| super::option(&n.to_string(), &TextZoom::new(n).label()))
            .into(),
    );
    let layout = if settings::CARDS.read(s)? {
        "cards"
    } else if settings::FLOAT.read(s)? {
        "float"
    } else if settings::OVERLAY.read(s)? {
        "overlay"
    } else if s.setting("mobile.columns")?.as_deref() == Some("3") {
        "three"
    } else {
        "split"
    };
    form.choice(
        "Layouts",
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
            "id":t.id,"name":t.name,"palette":palette(&themed(&t)),
            "values":{
            "theme":t.mode.unwrap_or("system"),"density":if t.compact { "compact" } else { "standard" },
            "Scene":t.scene.unwrap_or_default(),"Clear":t.clear.to_string(),"Blur":t.blur.to_string(),
            "Accent":t.accent.unwrap_or_default(),"Light":t.light.unwrap_or_default(),"Dark":t.dark.unwrap_or_default(),
            "Float":t.scene.is_some().to_string(),"Feel":t.feel.unwrap_or_default(),"Cards":"false",
            "Layouts":if t.scene.is_some(){"float"}else{"overlay"}
            }
        }));
    }
    let saved = s.setting(settings::PRESETS)?.unwrap_or_else(|| "[]".into());
    let presets: Vec<Value> =
        serde_json::from_str(&saved).map_err(|_| invalid("保存したテーマを読めません"))?;
    for (index, theme) in presets.iter().enumerate() {
        let get = |key: &str| theme[key].as_str().unwrap_or_default();
        let field = |key: &str, default: &str| theme[key].as_str().unwrap_or(default).to_owned();
        let scene = get("scene");
        if !scene.is_empty() && !scene_named(scene) {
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
        let fonts = match theme["fonts"].as_array() {
            Some(names) => names
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            None => vec![get("font").to_owned()],
        };
        let clear = theme["clear"].as_u64().unwrap_or(40).min(70).to_string();
        let blur = theme["blur"].as_u64().unwrap_or(30).min(100).to_string();
        data.insert("scene.clear".into(), clear.clone());
        data.insert("scene.blur".into(), blur.clone());
        options.push(json!({
            "id":format!("saved-{index}"),"name":get("name"),"palette":palette(&data),
            "values":{"theme":field("mode","system"),"density":field("density","standard"),
                "Scene":scene,"Clear":clear,"Blur":blur,"Accent":get("accent"),"Dark":get("dark"),"Light":get("light"),
                "Font":fonts_text(&fonts, STOCK_FONT).unwrap_or_default(),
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
        presets.push(json!({"name":name,"mode":v["theme"],"scene":text("Scene"),"fonts":parse_fonts(&v["Font"]),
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
    s.set_setting(settings::PRESETS, saved.as_deref())?;
    Ok(())
}

pub(super) fn save(s: &mut Store, v: &Values, old: &Values) -> Result<()> {
    let changed = |id: &str| v[id] != old[id];
    if changed("preset") && !v["preset"].starts_with("saved-") {
        let theme = THEMES
            .iter()
            .find(|p| p.id == v["preset"])
            .ok_or_else(|| invalid("テーマを選んでください"))?;
        let values = themed(theme);
        for key in KEYS {
            s.set_setting(key, values.get(key).map(String::as_str))?;
        }
    }
    for (id, key) in [
        ("Scene", settings::SCENE),
        ("Clear", CLEAR.key),
        ("Blur", BLUR.key),
        ("Feel", settings::FEEL),
        ("Accent", "color.accent"),
        ("Dark", "color.background.dark"),
        ("Light", "color.background.light"),
        ("TextZoom", settings::TEXT_ZOOM),
    ] {
        if !changed(id) {
            continue;
        }
        let text = v[id].trim();
        let valid = match id {
            "Scene" => text.is_empty() || scene_named(text),
            "Clear" => text.parse::<u8>().is_ok_and(|n| n <= CLEAR.max),
            "Blur" => text.parse::<u8>().is_ok_and(|n| n <= BLUR.max),
            "TextZoom" => text
                .parse::<u16>()
                .is_ok_and(|n| (TextZoom::MIN..=TextZoom::MAX).contains(&n)),
            "Feel" => Feel::ALL
                .iter()
                .any(|feel| feel.key().unwrap_or_default() == text),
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
        let kept = match id {
            "TextZoom" => TextZoom::from_key(Some(text)).key(),
            _ => super::optional(text),
        };
        s.set_setting(key, kept.as_deref())?;
    }
    if changed("Layouts") {
        let value = v["Layouts"].as_str();
        let beside = matches!(value, "split" | "three");
        s.set_layout(!beside, value == "cards", value == "float")?;
        s.set_setting("mobile.columns", (value == "three").then_some("3"))?;
    }
    Ok(())
}
