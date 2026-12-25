use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{ensure, Context, Result};
use base64::Engine;
use malakt_core::{
    clock_style::{hex, Paint, Style, FONTS},
    face::Owner,
    new_id, Store,
};
use serde_json::{json, Value};

use crate::manifest::{Manifest, Resource};
use crate::plugins;
use crate::screen::menus::{heading, item, line, Entry};
use malakt_plugins::discover::Assets;

const DRAWING_PX: u32 = 2048;
const SOUND_MOST: u64 = 32 * 1024 * 1024;
const TURN: f32 = 145.;
const LOCAL: &str = "local";

const BACKS: [(&str, &str); 4] = [
    ("", "盤面の標準"),
    ("plain", "背景なし"),
    ("progress", "進捗の塗り"),
    ("jacket", "再生中のジャケット"),
];
const ACCENTS: [(&str, &str); 9] = [
    ("", "標準"),
    ("#128BA8", "青磁"),
    ("#4378DC", "瑠璃"),
    ("#855BD4", "藤"),
    ("#DA4775", "木苺"),
    ("#EC693C", "柿"),
    ("#DDA520", "琥珀"),
    ("#249561", "若葉"),
    ("#8494AA", "銀鼠"),
];

pub static PACK: LazyLock<Manifest> = LazyLock::new(|| {
    Manifest::parse(include_str!("../../app/plugins/studio/plugin.toml")).expect("標準の素材")
});

macro_rules! clips {
    ($($name:literal)*) => {
        pub fn clip(file: &str) -> Option<&'static [u8]> {
            Some(match file {
                $($name => include_bytes!(concat!("../../app/plugins/studio/", $name)),)*
                _ => return None,
            })
        }
    };
}

clips! {
    "beep.wav" "bell.wav" "bird.wav" "bubble.wav" "camera.wav" "coin.wav" "cork.wav" "drop.wav"
    "glass.wav" "gong.wav" "keys.wav" "knock.wav" "page.wav" "pop.wav" "porcelain.wav" "rain.wav"
    "shimmer.wav" "sweep.wav" "triangle.wav" "wood.wav"
}

fn packs(s: &Store) -> Result<Vec<(Manifest, Option<Assets>)>> {
    let active = plugins::packs(s)?;
    let mut all = Vec::new();
    if !active.iter().any(|(m, _)| m.id == PACK.id) {
        all.push((PACK.clone(), None));
    }
    all.extend(active.into_iter().map(|(m, assets)| (m, Some(assets))));
    Ok(all)
}

fn items(pack: &Manifest, sound: bool) -> &[Resource] {
    if sound {
        &pack.sounds
    } else {
        &pack.styles
    }
}

pub(crate) fn choices(s: &Store, sound: bool) -> Result<Vec<(String, String)>> {
    let mut all = Vec::new();
    for (pack, _) in packs(s)? {
        for item in items(&pack, sound) {
            all.push((
                format!("plugin:{}/{}", pack.id, item.id),
                item.title.clone(),
            ));
        }
    }
    Ok(all)
}

fn lookup(s: &Store, key: &str, sound: bool) -> Result<Option<(Resource, Option<Vec<u8>>)>> {
    let Some((id, name)) = key.strip_prefix("plugin:").and_then(|k| k.split_once('/')) else {
        return Ok(None);
    };
    for (pack, assets) in packs(s)? {
        if pack.id != id {
            continue;
        }
        let Some(item) = items(&pack, sound).iter().find(|item| item.id == name) else {
            continue;
        };
        let data = match assets {
            Some(assets) => assets.get(&item.file).map(|data| data.to_vec()),
            None => clip(&item.file).map(<[u8]>::to_vec),
        };
        return Ok(Some((item.clone(), data)));
    }
    Ok(None)
}

pub(crate) fn paint(s: &Store, style: &Style) -> Result<Paint> {
    let mut paint = Paint::default();
    if let Some((item, _)) = lookup(s, &style.background, false)? {
        paint.apply(&item.css)?;
    }
    paint.apply(&style.css)?;
    if let Some(accent) = hex(&style.accent) {
        paint.accent = Some(accent);
    }
    if !style.font.is_empty() {
        paint.font = Some(style.font.clone());
    }
    Ok(paint)
}

pub(crate) fn paint_of(s: &Store, key: &str) -> Result<Paint> {
    paint(
        s,
        &Style {
            background: key.to_owned(),
            ..Style::default()
        },
    )
}

fn color(hue: u32) -> String {
    format!("#{hue:06x}")
}

pub(crate) fn layers(s: &Store, key: &str, paint: &Paint, vivid: bool) -> Result<Vec<Value>> {
    let picture = match key.strip_prefix("image:") {
        Some(name) => s.custom_icon(name)?,
        None => lookup(s, key, false)?.and_then(|(_, data)| data),
    };
    let mut layers = Vec::new();
    if let Some(start) = paint.start.or(paint.end) {
        layers.push(json!({
            "kind":"fade","colors":[color(start), color(paint.end.unwrap_or(start))],
            "alpha":1,"angle":TURN
        }));
    }
    if let Some(mut data) = picture {
        if malakt_core::icon::is_svg(&data) {
            data = malakt_ai::picture::shrink_to(&data, DRAWING_PX).map_err(anyhow::Error::msg)?;
        }
        layers.push(json!({
            "kind":"image","bitmap":base64::engine::general_purpose::STANDARD.encode(data),
            "alpha":1,"veil":0,"fit":"cover"
        }));
    }
    if !layers.is_empty() && !vivid {
        let (light, dark) = match paint.ink {
            Some(_) => (0.12, 0.12),
            None => (0.48, 0.62),
        };
        layers.push(json!({"kind":"veil","light":light,"dark":dark}));
    }
    Ok(layers)
}

pub(crate) fn look(s: &Store, owner: Owner) -> Result<Value> {
    let style = s.clock_style(owner)?;
    let paint = paint(s, &style)?;
    let key = style.background.as_str();
    let drawn = paint.start.or(paint.end).is_some() || key.starts_with("image:") || {
        lookup(s, key, false)?.is_some_and(|(_, data)| data.is_some())
    };
    Ok(json!({
        "back":if drawn { "scene" } else { key },
        "accent":paint.accent.map(color),"ink":paint.ink.map(color),"font":paint.font
    }))
}

pub(crate) fn back(s: &Store, owner: Owner) -> Result<Value> {
    let style = s.clock_style(owner)?;
    let paint = paint(s, &style)?;
    Ok(json!({"layers":layers(s, &style.background, &paint, false)?}))
}

fn path_key(owner: Owner, field: &str) -> String {
    format!("{}.{field}.path", owner.key())
}

fn folder(s: &Store) -> Result<PathBuf> {
    Ok(s.path()
        .context("プロファイルを開いてください")?
        .with_extension("sounds"))
}

fn keep_sound(s: &mut Store, owner: Owner, field: &str, path: &Path) -> Result<()> {
    let size = path.metadata()?.len();
    ensure!(
        size <= SOUND_MOST,
        "音声は32 MBまでのファイルを選んでください"
    );
    let dir = folder(s)?.join(new_id());
    std::fs::create_dir_all(&dir)?;
    let name = path.file_name().context("音声ファイルを選んでください")?;
    let kept = dir.join(name);
    std::fs::copy(path, &kept)?;
    let shown = match crate::native::on_desktop() {
        true => kept.as_path(),
        false => kept.strip_prefix(folder(s)?)?,
    };
    s.set_setting(&path_key(owner, field), Some(&shown.to_string_lossy()))?;
    s.patch_clock_style(owner, &[(field, LOCAL)])?;
    Ok(())
}

pub(crate) fn keep(s: &mut Store, owner: Owner, field: &str, path: &Path) -> Result<()> {
    if field != "background" {
        return keep_sound(s, owner, field, path);
    }
    let picture = malakt_ai::picture::keep_file(path).map_err(anyhow::Error::msg)?;
    let name = s.add_custom_icon(&picture)?;
    s.patch_clock_style(owner, &[(field, &format!("image:{name}"))])?;
    Ok(())
}

pub(crate) fn sound_name(s: &Store, owner: Owner, field: &str) -> Result<String> {
    use sha2::{Digest, Sha256};
    let key = crate::native::end_sound(s, owner, field)?;
    if key.is_empty() {
        return Ok(key);
    }
    let path = match key == LOCAL {
        true => s.setting(&path_key(owner, field))?.unwrap_or_default(),
        false => String::new(),
    };
    Ok(format!("{:x}", Sha256::digest(format!("{key}\n{path}"))))
}

pub(crate) fn sound(s: &Store, owner: Owner, field: &str) -> Result<Vec<u8>> {
    let key = crate::native::end_sound(s, owner, field)?;
    if key == LOCAL {
        let path = s
            .setting(&path_key(owner, field))?
            .context("音声ファイルを選んでください")?;
        return Ok(std::fs::read(folder(s)?.join(path))?);
    }
    lookup(s, &key, true)?
        .and_then(|(_, data)| data)
        .context("通知音がありません。プラグインを確認してください")
}

pub(crate) fn menu(s: &Store, owner: Owner) -> Result<Vec<Entry>> {
    let style = s.clock_style(owner)?;
    let put = |field: &str, value: &str, title: &str, now: &str| {
        item(title)
            .checked(value == now)
            .set(json!({"set":{field:value}}))
    };
    let mut backs = vec![item("画像ファイルを選択…").set(json!({"pick":"background"}))];
    backs.extend(BACKS.map(|(key, title)| put("background", key, title, &style.background)));
    for (key, title) in choices(s, false)? {
        backs.push(put("background", &key, &title, &style.background));
    }
    let accents = ACCENTS.map(|(key, title)| put("accent", key, title, &style.accent));
    let mut fonts = vec![put("font", "", "標準", &style.font)];
    fonts.extend(FONTS.map(|(key, title)| put("font", key, title, &style.font)));
    let mut menu = vec![
        heading("装飾"),
        item("背景").menu(backs),
        item("配色").menu(accents.into()),
        item("フォント").menu(fonts),
    ];
    let ends = match owner {
        Owner::Timer => vec![("sound", "終了音", &style.sound)],
        Owner::Pomodoro => vec![
            ("sound", "作業終了音", &style.sound),
            ("break_sound", "休憩終了音", &style.break_sound),
        ],
    };
    for (field, title, now) in ends {
        let mut sounds = vec![
            put(field, "", "無音", now),
            item("音声ファイルを選択…").set(json!({ "pick": field })),
        ];
        if let Some(path) = s.setting(&path_key(owner, field))? {
            let file = Path::new(&path).file_name().unwrap_or_default();
            let short: String = file.to_string_lossy().chars().take(22).collect();
            sounds.push(put(field, LOCAL, &short, now));
        }
        for (key, title) in choices(s, true)? {
            sounds.push(put(field, &key, &title, now));
        }
        menu.push(item(title).menu(sounds));
    }
    menu.push(line());
    menu.push(item("装飾を標準に戻す").set(json!({
        "set":{"background":"","accent":"","font":"","css":""}
    })));
    Ok(menu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_and_style_of_the_pack_is_offered_and_can_be_played() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(choices(&s, false).unwrap().len(), PACK.styles.len());
        for (key, _) in choices(&s, true).unwrap() {
            s.patch_clock_style(Owner::Pomodoro, &[("break_sound", &key)])
                .unwrap();
            let data = sound(&s, Owner::Pomodoro, "break_sound").unwrap();
            assert!(data.starts_with(b"RIFF"));
        }
    }

    #[test]
    fn the_background_of_a_clock_is_drawn_from_the_pack_with_its_color() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(look(&s, Owner::Timer).unwrap()["back"], "");
        s.patch_clock_style(Owner::Timer, &[("background", "plugin:studio/mist")])
            .unwrap();
        let shown = look(&s, Owner::Timer).unwrap();
        assert_eq!(
            (&shown["back"], &shown["accent"]),
            (&json!("scene"), &json!("#3264be"))
        );
        let layers = back(&s, Owner::Timer).unwrap()["layers"].clone();
        assert_eq!(layers[0]["colors"], json!(["#91c9e8", "#ebddfb"]));
        assert_eq!(layers[1]["kind"], "veil");
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("b3nq8r.png");
        image::RgbaImage::new(8, 8).save(&file).unwrap();
        keep(&mut s, Owner::Timer, "background", &file).unwrap();
        assert_eq!(look(&s, Owner::Timer).unwrap()["back"], "scene");
        let layers = back(&s, Owner::Timer).unwrap()["layers"].clone();
        assert_eq!(
            (&layers[0]["kind"], &layers[1]["dark"]),
            (&json!("image"), &json!(0.62))
        );
        s.patch_clock_style(Owner::Timer, &[("background", "progress")])
            .unwrap();
        assert_eq!(look(&s, Owner::Timer).unwrap()["back"], "progress");
    }

    #[test]
    fn a_bot_background_from_the_pack_is_painted_with_its_colors() {
        let s = Store::open_in_memory().unwrap();
        let key = "plugin:studio/mist";
        let paint = paint_of(&s, key).unwrap();
        let vivid = layers(&s, key, &paint, true).unwrap();
        assert_eq!((vivid.len(), &vivid[0]["kind"]), (1, &json!("fade")));
        assert_eq!(layers(&s, key, &paint, false).unwrap().len(), 2);
    }

    #[test]
    fn a_sound_file_is_kept_with_the_profile_and_played() {
        let folder = tempfile::tempdir().unwrap();
        let mut s = Store::open(folder.path().join("q7xk2m.db")).unwrap();
        let file = folder.path().join("t4hz9w.wav");
        std::fs::write(&file, clip("bell.wav").unwrap()).unwrap();
        keep_sound(&mut s, Owner::Timer, "sound", &file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(
            sound(&s, Owner::Timer, "sound").unwrap(),
            clip("bell.wav").unwrap()
        );
        let menu = json!(menu(&s, Owner::Timer).unwrap());
        assert!(menu.to_string().contains("t4hz9w.wav"));
    }
}
