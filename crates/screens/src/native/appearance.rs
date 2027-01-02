use super::{invalid, Form, Result, Store, Value, Values};
use crate::screen::look::scene_named;
use malakt_core::appearance::{fonts_text, parse_fonts, scene_colors, Theme, STOCK_FONT, THEMES};
use malakt_core::palette::Color;
use malakt_core::settings::{self, Density, Feel, Mode, TextZoom, BLUR, CLEAR, COLORS};
use malakt_core::themes::{Look, Preset, Scene};
use malakt_words::{say, tell};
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

fn worn(s: &Store) -> Result<Preset> {
    let text = |key: &str| s.setting(key);
    let color = |i: usize| -> Result<Option<Color>> {
        Ok(text(COLORS[i].1)?.as_deref().and_then(Color::parse))
    };
    Ok(Preset {
        name: String::new(),
        mode: Some(Mode::from_key(&text(settings::MODE)?.unwrap_or_default())),
        scene: Scene::from_key(&text(settings::SCENE)?.unwrap_or_default()),
        look: Look {
            fonts: s.fonts()?,
            accent: color(0)?,
            light: color(1)?,
            dark: color(2)?,
        },
        clear: CLEAR.of(text(CLEAR.key)?.as_deref()),
        blur: BLUR.of(text(BLUR.key)?.as_deref()),
        cards: settings::CARDS.read(s)?,
        floating: settings::FLOAT.read(s)?,
        density: Density::from_key(text(settings::DENSITY)?.as_deref()),
        feel: Feel::from_key(text(settings::FEEL)?.as_deref()),
    })
}

fn selected(now: &Preset) -> Option<&'static Theme> {
    let stock = Preset::recommended_with(&now.look.fonts);
    let mut themes = THEMES.iter().zip(&stock);
    themes
        .find(|(_, theme)| theme.same_look(now))
        .map(|(theme, _)| theme)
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

pub fn field(s: &Store, form: &mut Form) -> Result<()> {
    let current = read(s)?;
    let active = selected(&worn(s)?);
    let value =
        |key: &str, default: &str| current.get(key).cloned().unwrap_or_else(|| default.into());
    let choices = |list: &[(&str, &str)]| {
        list.iter()
            .map(|(id, name)| super::option(id, name))
            .collect::<Vec<_>>()
    };
    let scenes = [
        ("", say!("なし")),
        ("sky", say!("青い空")),
        ("forest", say!("森")),
        ("dusk", say!("夕暮れ")),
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
    let layout = if super::cards_switch().read(s)? {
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
            ("overlay", say!("重ねる詳細")),
            ("split", say!("一覧と詳細")),
            ("three", say!("3 カラム")),
            ("cards", say!("カード")),
            ("float", say!("浮いたパネル")),
        ]),
    );
    let mut options = Vec::new();
    if active.is_none() {
        options.push(json!({"id":"custom","name":say!("カスタム"),"palette":palette(&current)}));
    }
    for t in THEMES {
        options.push(json!({
            "id":t.id,"name":tell(t.name),"palette":palette(&themed(&t)),
            "values":{
            "theme":t.mode.unwrap_or("system"),"density":if t.compact { "compact" } else { "standard" },
            "Scene":t.scene.unwrap_or_default(),"Clear":t.clear.to_string(),"Blur":t.blur.to_string(),
            "Accent":t.accent.unwrap_or_default(),"Light":t.light.unwrap_or_default(),"Dark":t.dark.unwrap_or_default(),
            "Font":"","Float":t.scene.is_some().to_string(),"Feel":t.feel.unwrap_or_default(),"Cards":"false",
            "Layouts":if t.scene.is_some(){"float"}else{"overlay"}
            }
        }));
    }
    for (index, theme) in s.own_themes()?.into_iter().enumerate() {
        let hex = |color: Option<Color>| color.map(Color::hex).unwrap_or_default();
        let look = &theme.look;
        let scene = theme.scene.key().unwrap_or_default();
        if !scene.is_empty() && !scene_named(&scene) {
            continue;
        }
        let (accent, light, dark) = (hex(look.accent), hex(look.light), hex(look.dark));
        let (clear, blur) = (theme.clear.to_string(), theme.blur.to_string());
        let mut data = Values::new();
        for (key, value) in [
            (settings::SCENE, &scene),
            (COLORS[0].1, &accent),
            (COLORS[1].1, &light),
            (COLORS[2].1, &dark),
            (CLEAR.key, &clear),
            (BLUR.key, &blur),
        ] {
            if !value.is_empty() {
                data.insert(key.into(), value.clone());
            }
        }
        options.push(json!({
            "id":format!("saved-{index}"),"name":theme.name,"palette":palette(&data),
            "values":{"theme":theme.mode.unwrap_or_default().key(),
                "density":theme.density.key().unwrap_or("standard"),
                "Scene":scene,"Clear":clear,"Blur":blur,"Accent":accent,"Dark":dark,"Light":light,
                "Font":fonts_text(&look.fonts, STOCK_FONT).unwrap_or_default(),
                "Float":theme.floating.to_string(),"Cards":theme.cards.to_string(),
                "Feel":theme.feel.key().unwrap_or_default(),
                "Layouts":if theme.cards {"cards"} else if theme.floating {"float"} else {"overlay"}}
        }));
    }
    form.values.insert("presetName".into(), String::new());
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

pub fn save_presets(s: &mut Store, v: &mut Values, old: &Values) -> Result<()> {
    let name = v.get("presetName").map_or("", |x| x.trim()).to_owned();
    let editing = v
        .keys()
        .any(|key| key.starts_with("rename.saved-") || key.starts_with("remove.saved-"));
    if name.is_empty() && !editing {
        return Ok(());
    }
    let entries = s.own_themes()?;
    let mut presets = Vec::new();
    let mut changed_names = vec![];
    for (index, mut entry) in entries.into_iter().enumerate() {
        let rename = v.remove(&format!("rename.saved-{index}"));
        if let Some(expected) = v.remove(&format!("remove.saved-{index}")) {
            if entry.name != expected {
                return Err(invalid(say!("削除するテーマを確認してください")));
            }
            continue;
        }
        if let Some(new_name) = rename {
            let next = new_name.trim();
            if next.is_empty() {
                return Err(invalid(say!("テーマの名前を入力してください")));
            }
            if entry.name != next {
                entry.name = next.to_owned();
                changed_names.push(presets.len());
            }
        }
        presets.push(entry);
    }
    if old.keys().ne(v.keys()) {
        return Err(invalid(say!("項目が変わりました。開き直してください")));
    }
    if !name.is_empty() {
        changed_names.push(presets.len());
        let color = |id: &str| Color::parse(&v[id]);
        presets.push(Preset {
            name,
            mode: Some(Mode::from_key(&v["theme"])),
            scene: Scene::from_key(v["Scene"].trim()),
            look: Look {
                fonts: parse_fonts(&v["Font"]),
                accent: color("Accent"),
                light: color("Light"),
                dark: color("Dark"),
            },
            clear: CLEAR.of(Some(&v["Clear"])),
            blur: BLUR.of(Some(&v["Blur"])),
            cards: v["Cards"] == "true",
            floating: v["Float"] == "true",
            density: Density::from_key(Some(&v["density"])),
            feel: Feel::from_key(Some(v["Feel"].trim())),
        });
    }
    for index in changed_names {
        let name = &presets[index].name;
        if presets
            .iter()
            .enumerate()
            .any(|(i, p)| i != index && &p.name == name)
        {
            return Err(invalid(say!(
                "同じ名前のテーマがあります。別の名前で保存してください"
            )));
        }
    }
    s.set_own_themes(&presets)
}

pub fn save(s: &mut Store, v: &Values, old: &Values) -> Result<()> {
    let changed = |id: &str| v[id] != old[id];
    if changed("preset") && !v["preset"].starts_with("saved-") {
        let theme = THEMES
            .iter()
            .find(|p| p.id == v["preset"])
            .ok_or_else(|| invalid(say!("テーマを選んでください")))?;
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
                "TextZoom" => say!("文字の大きさは 50〜200% の範囲で指定してください"),
                "Accent" | "Dark" | "Light" => say!("色を選び直すか、標準に戻してください"),
                _ => say!("背景と表示の設定を確認してください"),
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
        if !super::on_desktop() {
            settings::PHONE_CARDS.write(s, value == "cards")?;
        }
        s.set_setting("mobile.columns", (value == "three").then_some("3"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_shows_cards_until_they_are_turned_off() {
        let mut s = Store::open_in_memory().unwrap();
        let shown = |s: &Store| crate::screen::look::look(s).unwrap()["cards"].clone();
        assert_eq!(shown(&s), true);
        for on in [false, true] {
            settings::PHONE_CARDS.write(&mut s, on).unwrap();
            assert_eq!(shown(&s), on);
        }
        assert_eq!(s.setting(settings::CARDS.key).unwrap(), None);
    }

    #[test]
    fn the_layout_shown_as_chosen_follows_the_cards_of_the_device() {
        let mut s = Store::open_in_memory().unwrap();
        let layout = |s: &Store| {
            let mut form = Form {
                values: Values::new(),
                fields: Vec::new(),
                files: Vec::new(),
            };
            field(s, &mut form).unwrap();
            form.values["Layouts"].clone()
        };
        assert_eq!(layout(&s), "cards");
        settings::PHONE_CARDS.write(&mut s, false).unwrap();
        assert_ne!(layout(&s), "cards");
        crate::native::as_desktop(|| {
            assert_ne!(layout(&s), "cards");
            settings::CARDS.write(&mut s, true).unwrap();
            assert_eq!(layout(&s), "cards");
        });
    }

    #[test]
    fn the_pc_shows_no_cards_until_they_are_turned_on() {
        let mut s = Store::open_in_memory().unwrap();
        let shown = |s: &Store| crate::screen::look::look(s).unwrap()["cards"].clone();
        crate::native::as_desktop(|| {
            assert_eq!(shown(&s), false);
            settings::CARDS.write(&mut s, true).unwrap();
            assert_eq!(shown(&s), true);
        });
    }

    #[test]
    fn a_stock_theme_is_chosen_until_its_font_or_density_changes() {
        let mut s = Store::open_in_memory().unwrap();
        let chosen = |s: &Store| selected(&worn(s).unwrap()).map(|theme| theme.id);
        for theme in THEMES {
            crate::native::change_settings(&mut s, "preset", theme.id.into()).unwrap();
            assert_eq!(chosen(&s), Some(theme.id));
        }
        let first = THEMES[0].id;
        crate::native::change_settings(&mut s, "preset", first.into()).unwrap();
        s.set_fonts(&["r7qk2m".into()]).unwrap();
        assert_eq!(chosen(&s), None);
        s.set_fonts(&[]).unwrap();
        assert_eq!(chosen(&s), Some(first));
        s.set_setting(settings::DENSITY, Some("roomy")).unwrap();
        assert_eq!(chosen(&s), None);
    }

    #[test]
    fn a_saved_theme_takes_the_new_name() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_own_themes(&[Preset {
            name: "q7xk2m".into(),
            mode: None,
            scene: Scene::from_key(""),
            look: Look {
                fonts: parse_fonts(""),
                accent: None,
                light: None,
                dark: None,
            },
            clear: CLEAR.of(None),
            blur: BLUR.of(None),
            cards: false,
            floating: false,
            density: Density::from_key(None),
            feel: Feel::from_key(None),
        }])
        .unwrap();
        let mut values = Values::from([("rename.saved-0".into(), "t4hz9w".into())]);
        save_presets(&mut s, &mut values, &Values::new()).unwrap();
        assert_eq!(s.own_themes().unwrap()[0].name, "t4hz9w");
    }

    #[test]
    fn the_phone_is_told_the_row_height_and_the_chosen_name() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_setting(malakt_core::settings::APP_NAME, Some("q7xk2mvp"))
            .unwrap();
        let look = crate::screen::look::look(&s).unwrap();
        assert_eq!(look["rows"], serde_json::json!(1.0));
        assert_eq!(look["appName"], "q7xk2mvp");
    }
}
