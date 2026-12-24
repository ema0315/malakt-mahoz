use base64::Engine;
use malakt_core::{
    bots::{
        opposite, AiBot, Backdrop, Effect, Layer, Scene, Tuning, SHADOW_ALPHA, SHADOW_BLUR,
        SHADOW_WIDTH,
    },
    drift, palette, Store,
};
use serde_json::{json, Value};

use crate::studio;

const DRAWING_PX: u32 = 2048;

fn wallpaper(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "sky" => include_bytes!("../../../../app/assets/scenes/sky-light.jpg"),
        "forest" => include_bytes!("../../../../app/assets/scenes/forest-light.jpg"),
        "dusk" => include_bytes!("../../../../app/assets/scenes/dusk-dark.jpg"),
        _ => return None,
    })
}

pub(super) fn permitted(scene: &Scene) -> bool {
    !scene.layers.is_empty()
        && scene.layers.len() <= 8
        && scene.layers.iter().all(|l| match l {
            Layer::Paint(Backdrop::Plugin(_), _) => false,
            Layer::Paint(Backdrop::Image(n), _) => wallpaper(n).is_some(),
            Layer::Motion(_, _, t) => {
                matches!(t.shape.as_deref(), None | Some("star" | "dot" | "rays"))
            }
            _ => true,
        })
}

pub(in crate::native) fn resolve(s: &mut Store, raw: &str) -> malakt_core::Result<Option<String>> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let scene = Scene::parse(raw).map_err(malakt_core::Error::Invalid)?;
    let mut scene = scene;
    for layer in &mut scene.layers {
        if let Layer::Paint(Backdrop::Image(name), _) = layer {
            if let Some(data) = wallpaper(name) {
                *name = s.add_custom_icon(data)?;
            }
        }
    }
    Ok(scene.key())
}

fn rgb(hues: &[u32]) -> Vec<String> {
    hues.iter().map(|hue| format!("#{hue:06x}")).collect()
}

fn drawn(s: &Store, bot: &AiBot, scene: &Scene, at: usize, layer: &Layer) -> Option<Value> {
    let power = drift::strength(scene.vivid);
    let own = || {
        bot.color
            .as_deref()
            .and_then(palette::tint)
            .unwrap_or_default()
            .to_owned()
    };
    let colors = |hues: &[u32]| match hues {
        [] => vec![own()],
        hues => rgb(hues),
    };
    let tuning = layer.tuning();
    Some(match layer {
        Layer::Paint(Backdrop::Plugin(_), _) => return None,
        Layer::Paint(Backdrop::Tint(hues), _) => json!({
            "kind":"tint","colors":colors(hues),"alpha":tuning.alpha.unwrap_or(power.tint)
        }),
        Layer::Paint(Backdrop::Fade(hues), _) => json!({
            "kind":"fade","colors":colors(hues),"alpha":tuning.alpha.unwrap_or(power.fade),
            "angle":tuning.angle.unwrap_or(drift::DOWN)
        }),
        Layer::Paint(Backdrop::Lines(hues), _) => {
            let alpha = tuning.alpha.unwrap_or(power.lines);
            json!({
                "kind":"lines","colors":colors(hues),"alpha":alpha,
                "base":alpha * power.lines_base / power.lines,
                "width":tuning.width.unwrap_or(drift::LINE_WIDTH),
                "gap":tuning.gap.unwrap_or(drift::LINE_GAP)
            })
        }
        Layer::Paint(Backdrop::Image(name), _) => {
            let mut data = s.custom_icon(name).ok()??;
            if malakt_core::icon::is_svg(&data) {
                data = malakt_ai::picture::shrink_to(&data, DRAWING_PX).ok()?;
            }
            json!({
                "kind":"image","bitmap":base64::engine::general_purpose::STANDARD.encode(data),
                "alpha":tuning.alpha.unwrap_or(1.),"veil":tuning.veil.unwrap_or(power.veil),
                "fit":tuning.fit.map_or("cover", |fit| fit.as_str())
            })
        }
        Layer::Motion(effect, hues, _) => {
            let colors = match hues.as_slice() {
                [] if *effect == Effect::Sparkle && scene.vivid => vec!["#ffffff".into()],
                [] => match scene.backdrop() {
                    Some(Backdrop::Tint(hues) | Backdrop::Lines(hues)) if !hues.is_empty() => {
                        rgb(&hues[..1])
                    }
                    Some(Backdrop::Fade(hues)) if !hues.is_empty() => rgb(&hues[hues.len() - 1..]),
                    _ => vec![own()],
                },
                hues => rgb(hues),
            };
            let shape = tuning
                .shape
                .as_deref()
                .unwrap_or(drift::defaults(*effect, scene.vivid).shape);
            json!({
                "kind":effect.as_str(),"colors":colors,
                "shape":if drift::svg(shape).is_some() { format!("backdrop/{shape}") } else { shape.into() },
                "motes":drift::motes(*effect, tuning, scene.vivid, at as u32)
                    .iter()
                    .map(|m| json!({
                        "x":m.x,"y":m.y,"size":m.size,"period":m.period,"alpha":m.alpha,
                        "turn":m.turn,"dx":m.dx,"dy":m.dy
                    }))
                    .collect::<Vec<_>>()
            })
        }
    })
}

fn painted(s: &Store, bot: &AiBot, scene: &Scene, at: usize, layer: &Layer) -> Vec<Value> {
    match layer {
        Layer::Paint(Backdrop::Plugin(key), _) => studio::paint_of(s, key)
            .and_then(|paint| studio::layers(s, key, &paint, scene.vivid))
            .unwrap_or_default(),
        _ => drawn(s, bot, scene, at, layer).into_iter().collect(),
    }
}

fn ink(s: &Store, scene: &Scene) -> Option<u32> {
    scene.text.or_else(|| match scene.backdrop() {
        Some(Backdrop::Plugin(key)) => studio::paint_of(s, &key).ok()?.ink,
        _ => None,
    })
}

pub(crate) fn preview(s: &Store, bot: &AiBot, backdrop: &Backdrop) -> Value {
    let layer = Layer::Paint(backdrop.clone(), Tuning::default());
    json!({"layers":painted(s, bot, &bot.scene(), 0, &layer)})
}

pub(super) fn render(s: &Store, bot: &AiBot) -> Value {
    let scene = bot.scene();
    if scene.layers.is_empty() {
        return Value::Null;
    }
    let shadow = scene.shadow.clone().unwrap_or_default();
    let halo = shadow.color.or(scene.text.map(opposite));
    let hex = |color: Option<u32>| color.map(|color| format!("#{color:06x}"));
    json!({
        "layers":scene
            .layers
            .iter()
            .enumerate()
            .flat_map(|(at, layer)| painted(s, bot, &scene, at, layer))
            .collect::<Vec<_>>(),
        "ink":hex(ink(s, &scene)),
        "halo":{
            "color":hex(halo),"alpha":shadow.alpha.unwrap_or(SHADOW_ALPHA).clamp(0., 1.),
            "width":shadow.width.unwrap_or(SHADOW_WIDTH).max(0.),
            "blur":shadow.blur.unwrap_or(SHADOW_BLUR).max(0.)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_backdrop_reaches_the_phone_as_it_is_and_a_drawing_as_pixels() {
        let mut s = Store::open_in_memory().unwrap();
        let photo = wallpaper("sky").unwrap().to_vec();
        let drawing = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2"/>"#.to_vec();
        let bot = s.main_ai_bot().unwrap();
        let mut sent = |bytes: &[u8]| {
            let name = s.add_custom_icon(bytes).unwrap();
            let shown = preview(&s, &bot, &Backdrop::Image(name));
            base64::engine::general_purpose::STANDARD
                .decode(shown["layers"][0]["bitmap"].as_str().unwrap())
                .unwrap()
        };
        assert_eq!(sent(&photo), photo);
        assert!(sent(&drawing).starts_with(b"\x89PNG"));
    }
}
