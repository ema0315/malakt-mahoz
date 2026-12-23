use std::error::Error;
use std::fmt::Write as _;
use std::path::Path;

use malakt_core::glyph::{self, WORKSPACE_ICONS};
use malakt_core::{palette, WORKSPACE_COLORS};
use resvg::{tiny_skia, usvg};
use serde_json::{json, Map, Value};

const STANDARD: &str = "#17223b";
const IOS_GLYPH: f32 = 0.58;
const ANDROID_GLYPH: f32 = 0.39;
const IOS_SIZES: [(&str, u32); 3] = [("60x60@2x", 120), ("60x60@3x", 180), ("76x76@2x~ipad", 152)];

type Done<T = ()> = Result<T, Box<dyn Error>>;

fn main() -> Done {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["ios", out] => ios(Path::new(out)),
        ["android", out] => android(Path::new(out)),
        _ => Err("malakt-home-icons ios|android <フォルダ>".into()),
    }
}

fn colors() -> impl Iterator<Item = (Option<&'static str>, &'static str)> {
    let named = WORKSPACE_COLORS
        .into_iter()
        .filter_map(|name| Some((Some(name), palette::tint(name)?)));
    std::iter::once((None, STANDARD)).chain(named)
}

fn looks() -> impl Iterator<Item = (&'static str, &'static str, String)> {
    WORKSPACE_ICONS.into_iter().flat_map(|icon| {
        colors().filter_map(move |(name, hex)| Some((icon, hex, glyph::home_icon(icon, name)?)))
    })
}

fn draw(icon: &str, back: Option<&str>, size: u32, part: f32) -> Done<Vec<u8>> {
    let svg = String::from_utf8(glyph::drawing(icon).ok_or(icon)?)?;
    let tree = usvg::Tree::from_str(
        &svg.replace("currentColor", "#ffffff"),
        &usvg::Options::default(),
    )?;
    let mut image = tiny_skia::Pixmap::new(size, size).ok_or("size")?;
    if let Some(color) = back.and_then(palette::Color::parse) {
        let [r, g, b] = color.rgb();
        image.fill(tiny_skia::Color::from_rgba(r, g, b, 1.).ok_or("color")?);
    }
    let side = size as f32 * part;
    let scale = side / tree.size().width().max(tree.size().height());
    let edge = (size as f32 - side) / 2.;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale).post_translate(edge, edge),
        &mut image.as_mut(),
    );
    Ok(image.encode_png()?)
}

fn ios(out: &Path) -> Done {
    let (mut phone, mut pad) = (Map::new(), Map::new());
    for (icon, hex, name) in looks() {
        for (suffix, size) in IOS_SIZES {
            let image = draw(icon, Some(hex), size, IOS_GLYPH)?;
            std::fs::write(out.join(format!("{name}_{suffix}.png")), image)?;
        }
        let small = format!("{name}_60x60");
        let large = format!("{name}_76x76");
        phone.insert(name.clone(), json!({"CFBundleIconFiles":[small]}));
        pad.insert(name, json!({"CFBundleIconFiles":[small, large]}));
    }
    std::fs::write(
        out.with_extension("phone.json"),
        Value::Object(phone).to_string(),
    )?;
    std::fs::write(
        out.with_extension("pad.json"),
        Value::Object(pad).to_string(),
    )?;
    Ok(())
}

fn android(out: &Path) -> Done {
    let (pictures, layers) = (
        out.join("res/drawable-xxxhdpi"),
        out.join("res/drawable-anydpi-v26"),
    );
    let values = out.join("res/values");
    for folder in [&pictures, &layers, &values] {
        std::fs::create_dir_all(folder)?;
    }
    for icon in WORKSPACE_ICONS {
        let file = format!("glyph_{}.png", icon.replace('-', "_"));
        std::fs::write(pictures.join(file), draw(icon, None, 432, ANDROID_GLYPH)?)?;
    }
    let mut tones = String::new();
    for (name, hex) in colors() {
        let name = name.unwrap_or("standard");
        write!(tones, r#"<color name="home_{name}">{hex}</color>"#)?;
    }
    std::fs::write(
        values.join("home.xml"),
        format!("<resources>{tones}</resources>"),
    )?;
    let mut doors = String::new();
    for (icon, hex, name) in looks() {
        let tone = colors()
            .find(|(_, other)| *other == hex)
            .and_then(|(name, _)| name)
            .unwrap_or("standard");
        let glyph = icon.replace('-', "_");
        std::fs::write(
            layers.join(format!("{name}.xml")),
            format!(
                r#"<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android"><background android:drawable="@color/home_{tone}"/><foreground android:drawable="@drawable/glyph_{glyph}"/></adaptive-icon>"#
            ),
        )?;
        write!(
            doors,
            r#"<activity-alias android:name="app.malakt.mobile.{name}" android:targetActivity="app.malakt.mobile.Main" android:icon="@drawable/{name}" android:enabled="false" android:exported="true"><intent-filter><action android:name="android.intent.action.MAIN"/><category android:name="android.intent.category.LAUNCHER"/></intent-filter></activity-alias>"#
        )?;
    }
    std::fs::write(
        out.join("home.xml"),
        format!(
            r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android"><application>{doors}</application></manifest>"#
        ),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_in_every_color_has_pictures_for_iphone_and_ipad() {
        let folder = tempfile::tempdir().unwrap();
        let out = folder.path().join("q7xk2m.app");
        std::fs::create_dir(&out).unwrap();
        ios(&out).unwrap();
        for file in ["q7xk2m.phone.json", "q7xk2m.pad.json"] {
            let text = std::fs::read_to_string(folder.path().join(file)).unwrap();
            let names: Map<String, Value> = serde_json::from_str(&text).unwrap();
            assert_eq!(names.len(), 48 * 9);
        }
        let bytes = std::fs::read(out.join("home_star_teal_60x60@3x.png")).unwrap();
        let image = tiny_skia::Pixmap::decode_png(&bytes).unwrap();
        assert_eq!((image.width(), image.height()), (180, 180));
        let corner = image.pixel(0, 0).unwrap();
        assert_eq!(
            [corner.red(), corner.green(), corner.blue(), corner.alpha()],
            [0x12, 0xa5, 0x94, 255]
        );
        assert!(image.pixels().iter().any(|p| p.red() == 255));
    }

    #[test]
    fn every_icon_in_every_color_has_an_entrance_on_android() {
        let folder = tempfile::tempdir().unwrap();
        android(folder.path()).unwrap();
        let doors = std::fs::read_to_string(folder.path().join("home.xml")).unwrap();
        assert_eq!(doors.matches("<activity-alias").count(), 48 * 9);
        for (icon, _, name) in looks() {
            let layers = folder
                .path()
                .join(format!("res/drawable-anydpi-v26/{name}.xml"));
            assert!(layers.exists(), "{name}");
            let glyph = format!("glyph_{}.png", icon.replace('-', "_"));
            assert!(folder
                .path()
                .join("res/drawable-xxxhdpi")
                .join(glyph)
                .exists());
        }
    }
}
