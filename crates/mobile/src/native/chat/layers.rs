use base64::Engine;
use malakt_core::{
    bots::{Backdrop, Layer, Scene},
    Store,
};
use serde_json::{json, Value};

pub(in crate::native) fn badge(s: &Store, icon: Option<&str>) -> Option<String> {
    let name = icon.filter(|id| malakt_core::icon::is_custom(id))?;
    let bytes = s.custom_icon(name).ok()??;
    let png = malakt_ai::picture::badge_png(&bytes)?;
    Some(base64::engine::general_purpose::STANDARD.encode(png))
}

pub(in crate::native) fn save_badge(
    s: &mut Store,
    icon: &str,
) -> malakt_core::Result<Option<String>> {
    let Some(body) = icon.strip_prefix("data:image/png;base64,") else {
        return Ok(super::super::optional(icon));
    };
    let invalid = || malakt_core::Error::Invalid("アイコンの画像を選び直してください".into());
    if body.len() > malakt_core::icon::MAX_CUSTOM_ICON_BYTES * 2 {
        return Err(invalid());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(body)
        .map_err(|_| invalid())?;
    if bytes.len() > malakt_core::icon::MAX_CUSTOM_ICON_BYTES
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || malakt_ai::picture::badge_png(&bytes).is_none()
    {
        return Err(invalid());
    }
    s.add_custom_icon(&bytes).map(Some)
}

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

pub(super) fn render(s: &Store, scene: &Scene) -> Vec<Value> {
    let mut bytes = 0;
    scene.layers.iter().take(16).filter_map(|layer| {
        let t=layer.tuning();
        let (kind,colors,bitmap):(&str,&[u32],_)=match layer {
            Layer::Motion(effect,c,_) => (effect.as_str(),c,None),
            Layer::Paint(Backdrop::Image(name),_) => {
                let data=s.custom_icon(name).ok()??;
                bytes+=data.len();
                if bytes>2*1024*1024 || malakt_core::icon::is_svg(&data){return None;}
                ("image",&[],Some(base64::engine::general_purpose::STANDARD.encode(data)))
            }
            Layer::Paint(Backdrop::Tint(c),_) => ("tint",c,None),
            Layer::Paint(Backdrop::Fade(c),_) => ("fade",c,None),
            Layer::Paint(Backdrop::Lines(c),_) => ("lines",c,None),
        };
        let (low,high)=t.size.unwrap_or((6.,16.));
        let opacity=if matches!(layer,Layer::Motion(..)){0.45}else{1.};
        Some(json!({"kind":kind,"colors":colors.iter().take(16).map(|c|format!("#{c:06x}")).collect::<Vec<_>>(),
          "bitmap":bitmap,"alpha":t.alpha.unwrap_or(opacity).clamp(0.,1.),"fit":t.fit.map(|f|f.as_str()).unwrap_or("cover"),
          "veil":t.veil.unwrap_or(0.).clamp(0.,1.),"angle":t.angle.unwrap_or(45.)%360.,
          "count":t.count.unwrap_or(24).min(96),"min":low.clamp(1.,80.),"max":high.clamp(1.,80.),
          "shape":t.shape.as_deref().unwrap_or("dot"),"speed":t.speed.unwrap_or(1.).clamp(0.,8.),
          "width":t.width.unwrap_or(1.).clamp(0.5,32.),"gap":t.gap.unwrap_or(20.).clamp(4.,128.),"seed":t.seed.unwrap_or(0)%97}))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_backdrop_is_sent_to_the_phone_unless_it_is_an_svg() {
        let mut s = Store::open_in_memory().unwrap();
        let photo = s.add_custom_icon(wallpaper("sky").unwrap()).unwrap();
        let drawing = s
            .add_custom_icon(br#"<svg xmlns="http://www.w3.org/2000/svg"/>"#)
            .unwrap();
        let shown = |name: String| {
            let scene = Scene {
                vivid: false,
                layers: vec![Layer::Paint(Backdrop::Image(name), Default::default())],
                text: None,
                shadow: None,
            };
            render(&s, &scene).len()
        };
        assert_eq!(shown(photo), 1);
        assert_eq!(shown(drawing), 0);
    }
}
