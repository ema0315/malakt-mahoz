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
    name: "標準",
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
    glass("sky", "ガラスと青い空", "sky", "light", 50, 30),
    glass("forest", "ダークフォレスト", "forest", "dark", 45, 25),
    glass("dusk", "夕暮れ", "dusk", "light", 45, 30),
    glass("stars", "星空", "sky", "dark", 50, 10),
    glass("morning", "朝の森", "forest", "light", 40, 30),
    glass("twilight", "宵の空", "dusk", "dark", 50, 20),
    tinted("sakura", "さくら", false, "#c2477a", "#fdf1f5"),
    tinted("paper", "紙とインク", false, "#7a4a1e", "#f6f0e2"),
    tinted("midnight", "ミッドナイト", true, "#6aa7ff", "#0d1424"),
    dense(
        tinted("note", "ノート風", true, "#8f7bf0", "#1e1e1e"),
        false,
    ),
    dense(
        tinted("editor", "エディタ風", true, "#2f8fe0", "#1f1f1f"),
        true,
    ),
    dense(
        tinted(
            "editor-light",
            "明るいエディタ風",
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

#[cfg(test)]
mod tests {
    use super::{scene_colors, THEMES};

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
}
