use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use malakt_core::bots::{
    AiBot, Backdrop, BackdropStyle, Effect, Fit, Layer, Scene, Tuning, BUILT_IN_SHAPES,
};
use malakt_core::drift::{self, Mote};
use std::f32::consts::TAU;
use std::sync::Arc;

const EFFECT_FPS: f32 = 20.;
const SVG_DIR: &str = "backdrop/";
const BACKDROP_PX: u32 = 2560;

pub fn svg_asset(path: &str) -> Option<&'static str> {
    drift::svg(path.strip_prefix(SVG_DIR)?.strip_suffix(".svg")?)
}

fn hue(custom: Option<u32>, bot: &AiBot, cx: &App) -> Hsla {
    custom
        .map(|hex| rgb(hex).into())
        .or_else(|| crate::render::workspace_color(bot.color.as_deref()))
        .unwrap_or(cx.theme().foreground)
}

fn colors(hues: &[u32], bot: &AiBot, cx: &App) -> Vec<Hsla> {
    match hues {
        [] => vec![hue(None, bot, cx)],
        hues => hues.iter().map(|h| hue(Some(*h), bot, cx)).collect(),
    }
}

fn blend(colors: &[Hsla], alpha: f32) -> Div {
    match colors {
        [] => div().size_full(),
        [one] => div().size_full().bg(one.opacity(alpha)),
        many => div()
            .size_full()
            .flex()
            .flex_col()
            .children(many.windows(2).map(|pair| {
                div().w_full().flex_1().bg(linear_gradient(
                    180.,
                    linear_color_stop(pair[0].opacity(alpha), 0.),
                    linear_color_stop(pair[1].opacity(alpha), 1.),
                ))
            })),
    }
}

pub fn paint(backdrop: &Backdrop, style: BackdropStyle, bot: &AiBot, cx: &App) -> Div {
    paint_tuned(backdrop, &Tuning::default(), style.vivid, bot, cx)
}

fn blend_toward(colors: &[Hsla], alpha: f32, angle: f32) -> Div {
    if colors.len() < 2 {
        return blend(colors, alpha);
    }
    let (dx, dy) = drift::toward(angle);
    let across = dx.abs() > dy.abs();
    let backward = if across { dx < 0. } else { dy < 0. };
    let mut stops: Vec<Hsla> = colors.to_vec();
    if backward {
        stops.reverse();
    }
    let segments = stops.windows(2).map(|pair| {
        let (from, to) = if backward {
            (pair[1], pair[0])
        } else {
            (pair[0], pair[1])
        };
        let piece = div().flex_1().bg(linear_gradient(
            angle,
            linear_color_stop(from.opacity(alpha), 0.),
            linear_color_stop(to.opacity(alpha), 1.),
        ));
        if across {
            piece.h_full()
        } else {
            piece.w_full()
        }
    });
    let strip = div().size_full().flex();
    if across {
        strip.flex_row().children(segments)
    } else {
        strip.flex_col().children(segments)
    }
}

fn fit_of(fit: Option<Fit>) -> ObjectFit {
    match fit {
        None | Some(Fit::Cover) => ObjectFit::Cover,
        Some(Fit::Contain) => ObjectFit::Contain,
        Some(Fit::Fill) => ObjectFit::Fill,
        Some(Fit::None) => ObjectFit::None,
    }
}

fn paint_tuned(backdrop: &Backdrop, tuning: &Tuning, vivid: bool, bot: &AiBot, cx: &App) -> Div {
    let fill = div().size_full().overflow_hidden();
    let power = drift::strength(vivid);
    match backdrop {
        Backdrop::Tint(hues) => fill.child(blend(
            &colors(hues, bot, cx),
            tuning.alpha.unwrap_or(power.tint),
        )),
        Backdrop::Fade(hues) => {
            let alpha = tuning.alpha.unwrap_or(power.fade);
            let angle = tuning.angle.unwrap_or(drift::DOWN);
            match colors(hues, bot, cx).as_slice() {
                [one] => fill.bg(linear_gradient(
                    angle,
                    linear_color_stop(one.opacity(alpha), 0.),
                    linear_color_stop(one.opacity(0.), 0.7),
                )),
                many => fill.child(blend_toward(many, alpha, angle)),
            }
        }
        Backdrop::Lines(hues) => {
            let all = colors(hues, bot, cx);
            let ground = if all.len() > 1 { &all[1..] } else { &all[..] };
            let line = tuning.alpha.unwrap_or(power.lines);
            let base = line * power.lines_base / power.lines;
            fill.relative()
                .child(blend(ground, base).absolute().inset_0())
                .child(div().absolute().inset_0().bg(pattern_slash(
                    all[0].opacity(line),
                    tuning.width.unwrap_or(drift::LINE_WIDTH),
                    tuning.gap.unwrap_or(drift::LINE_GAP),
                )))
        }
        Backdrop::Plugin(key) => {
            fill.children(crate::studio::material(key, &plugin(key, cx), vivid, cx))
        }
        Backdrop::Image(name) => fill
            .relative()
            .children(
                crate::icons::custom_picture(name, BACKDROP_PX, cx).map(|image| {
                    img(image)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(fit_of(tuning.fit))
                        .opacity(tuning.alpha.unwrap_or(1.).clamp(0., 1.))
                }),
            )
            .child(
                div().absolute().inset_0().bg(cx
                    .theme()
                    .background
                    .opacity(tuning.veil.unwrap_or(power.veil))),
            ),
    }
}

fn accent(backdrop: Option<&Backdrop>, bot: &AiBot, cx: &App) -> Hsla {
    match backdrop {
        Some(Backdrop::Tint(hues) | Backdrop::Lines(hues)) => hue(hues.first().copied(), bot, cx),
        Some(Backdrop::Fade(hues)) => hue(hues.last().copied(), bot, cx),
        Some(Backdrop::Plugin(key)) => hue(plugin(key, cx).accent, bot, cx),
        Some(Backdrop::Image(_)) | None => hue(None, bot, cx),
    }
}

enum Shape {
    Asset(String),
    Drawn(Arc<[u8]>),
}

fn shape_of(name: &str, cx: &App) -> Shape {
    if BUILT_IN_SHAPES.contains(&name) {
        return Shape::Asset(format!("{SVG_DIR}{name}.svg"));
    }
    if malakt_core::icon::is_custom(name) {
        let drawn = crate::db::shared(cx).read(cx).store.custom_icon(name);
        if let Ok(Some(bytes)) = drawn {
            return Shape::Drawn(bytes.into());
        }
    }
    if crate::icons::svg(name).is_some() {
        return Shape::Asset(crate::state::icon_path(name));
    }
    Shape::Asset(format!("{SVG_DIR}dot.svg"))
}

fn shape(drawn: &Shape, size: f32, color: Hsla, motion: TimedTransformation) -> Svg {
    let picture = match drawn {
        Shape::Asset(path) => svg().path(path.clone()),
        Shape::Drawn(bytes) => svg().data(bytes),
    };
    picture
        .size(px(size))
        .flex_none()
        .text_color(color)
        .with_timed_transformation(motion.with_max_fps(EFFECT_FPS))
}

fn at(x: f32, y: f32, size: f32, shape: Svg) -> Div {
    div()
        .absolute()
        .left(relative(x))
        .top(relative(y))
        .ml(px(-size / 2.))
        .mt(px(-size / 2.))
        .child(shape)
}

fn timed(seconds: f32) -> TimedTransformation {
    let seconds = if seconds.is_finite() {
        seconds.abs()
    } else {
        0.
    };
    TimedTransformation::new(Duration::from_secs_f32(seconds.min(86_400.)))
}

fn place(effect: Effect, mote: &Mote, drawn: &Shape, color: Hsla, reach: f32) -> Div {
    let Mote {
        size,
        period,
        alpha,
        turn,
        dx,
        dy,
        ..
    } = *mote;
    let still = mote.is_still();
    let moved =
        |far: f32| Transformation::translate(point(px(dx * far), px(dy * far))).with_alpha(alpha);
    let motion = match effect {
        Effect::Sparkle => {
            let small = Transformation::scale(size_from(0.25))
                .with_rotation(radians(turn))
                .with_alpha(alpha * 0.1);
            let big = Transformation::scale(size_from(1.))
                .with_rotation(radians(turn))
                .with_alpha(alpha);
            timed(period)
                .from(if still { big } else { small })
                .to(big)
                .with_easing(Easing::EaseInOut)
                .alternate()
        }
        Effect::Float => timed(period)
            .from(moved(0.))
            .to(moved(if still { 0. } else { 1. }))
            .with_easing(Easing::EaseInOut)
            .alternate(),
        Effect::Spin => {
            let pose = Transformation::scale(size_from(1.8))
                .with_rotation(radians(turn))
                .with_alpha(alpha);
            if still {
                timed(0.).from(pose).to(pose)
            } else if period < 0. {
                timed(period)
                    .from(pose.with_rotation(radians(turn + TAU)))
                    .to(pose)
            } else {
                TimedTransformation::rotation(Duration::from_secs_f32(period.min(86_400.)), pose)
            }
        }
        Effect::Fall => {
            timed(period)
                .from(moved(0.))
                .to(moved(if still { 0. } else { reach + size }))
        }
    };
    at(mote.x, mote.y, size, shape(drawn, size, color, motion))
}

fn effect_layer(
    index: usize,
    (effect, hues, tuning): (Effect, &[u32], &Tuning),
    scene: &Scene,
    bot: &AiBot,
    reach: f32,
    cx: &App,
) -> Div {
    let palette: Vec<Hsla> = match hues {
        [] if effect == Effect::Sparkle && scene.vivid => vec![white()],
        [] => vec![accent(scene.backdrop().as_ref(), bot, cx)],
        hues => hues.iter().map(|h| rgb(*h).into()).collect(),
    };
    let drawn = shape_of(
        tuning
            .shape
            .as_deref()
            .unwrap_or(drift::defaults(effect, scene.vivid).shape),
        cx,
    );
    let motes = drift::motes(effect, tuning, scene.vivid, index as u32);
    div().absolute().inset_0().overflow_hidden().children(
        motes
            .iter()
            .zip(palette.iter().cycle())
            .map(|(mote, color)| place(effect, mote, &drawn, *color, reach)),
    )
}

fn size_from(factor: f32) -> Size<f32> {
    size(factor, factor)
}

pub use malakt_core::bots::{opposite, SHADOW_ALPHA, SHADOW_BLUR, SHADOW_WIDTH};

pub fn outlined(bot: &AiBot) -> bool {
    let scene = bot.scene();
    !scene.layers.is_empty() && scene.shadow.unwrap_or_default().strength() > 0.
}

pub fn halo(bot: &AiBot, cx: &App) -> Option<TextHalo> {
    let scene = bot.scene();
    let shadow = scene.shadow.unwrap_or_default();
    let color = shadow
        .color
        .or(scene.text.map(opposite))
        .map_or(cx.theme().background, |hex| rgb(hex).into());
    let alpha = shadow.strength();
    (alpha > 0.).then(|| TextHalo {
        color: color.alpha(alpha),
        solid: shadow.width.unwrap_or(SHADOW_WIDTH).max(0.),
        blur: shadow.blur.unwrap_or(SHADOW_BLUR).max(0.),
    })
}

fn plugin(key: &str, cx: &App) -> malakt_core::clock_style::Paint {
    crate::studio::paint(
        &malakt_core::clock_style::Style {
            background: key.to_owned(),
            ..Default::default()
        },
        cx,
    )
}

pub fn ink(bot: &AiBot, cx: &App) -> Option<TextInk> {
    let theme = cx.theme();
    let scene = bot.scene();
    scene
        .text
        .or_else(|| match scene.backdrop() {
            Some(Backdrop::Plugin(key)) => plugin(&key, cx).ink,
            _ => None,
        })
        .map(|hex| TextInk {
            color: rgb(hex).into(),
            ground: theme.background,
            text: theme.foreground,
        })
}

pub fn layer(bot: &AiBot, viewport: Size<Pixels>, cx: &App) -> Option<AnyElement> {
    let scene = bot.scene();
    if scene.layers.is_empty() {
        return None;
    }
    let moving = !cx.reduce_motion();
    let reach = match f32::from(viewport.width).hypot(f32::from(viewport.height)) {
        reach if reach > 0. => reach,
        _ => 1600.,
    };
    let mut stack = div().absolute().inset_0();
    for (index, layer) in scene.layers.iter().enumerate() {
        stack = match layer {
            Layer::Paint(backdrop, tuning) => stack.child(
                paint_tuned(backdrop, tuning, scene.vivid, bot, cx)
                    .absolute()
                    .inset_0(),
            ),
            Layer::Motion(..) if !moving => stack,
            Layer::Motion(effect, hues, tuning) => stack.child(effect_layer(
                index,
                (*effect, hues, tuning),
                &scene,
                bot,
                reach,
                cx,
            )),
        };
    }
    if moving && !scene.style().effects.is_empty() {
        stack = div()
            .absolute()
            .inset_0()
            .child(stack.id("ai-backdrop-effect").test_support());
    }
    Some(stack.into_any_element())
}

#[cfg(test)]
mod tests {
    use gpui_kit::rgb;
    use malakt_core::drift::{Strength, PLAIN, VIVID};

    fn light(channel: f32) -> f32 {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }

    fn brightness(color: [f32; 3]) -> f32 {
        0.2126 * light(color[0]) + 0.7152 * light(color[1]) + 0.0722 * light(color[2])
    }

    fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
        let (a, b) = (brightness(a), brightness(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn strongest(s: &Strength) -> f32 {
        [s.tint, s.fade, s.lines_base + s.lines, 1. - s.veil]
            .into_iter()
            .fold(0., f32::max)
    }

    fn laid(hue: u32, strength: f32, ground: f32) -> [f32; 3] {
        let hue = rgb(hue);
        [hue.r, hue.g, hue.b].map(|channel| ground + (channel - ground) * strength)
    }

    #[test]
    fn text_stays_readable_over_every_vivid_background_in_light_and_dark() {
        let strongest = strongest(&VIVID);
        assert!(
            strongest
                > PLAIN
                    .tint
                    .max(PLAIN.fade)
                    .max(PLAIN.lines_base + PLAIN.lines)
        );
        for hue in [
            0xe5484d, 0xf76b15, 0xd99a00, 0x30a46c, 0x12a594, 0x3e63dd, 0x8e4ec6, 0xd6409f,
        ] {
            for (ground, text) in [(1., 0.), (0., 1.)] {
                let behind = laid(hue, strongest, ground);
                assert!(contrast(behind, [text; 3]) >= 4.5, "{hue:06x} {ground}");
            }
        }
    }

    #[test]
    fn every_moving_shape_is_an_svg_the_app_can_load() {
        for name in ["star", "dot", "rays"] {
            let svg = super::svg_asset(&format!("{}{name}.svg", super::SVG_DIR)).unwrap();
            assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"), "{name}");
        }
        assert!(super::svg_asset("backdrop/q7xk2mvp.svg").is_none());
    }

    #[test]
    fn text_stays_readable_over_every_background_in_light_and_dark() {
        let strongest = strongest(&PLAIN);
        for hue in [
            0xe5484d, 0xf76b15, 0xd99a00, 0x30a46c, 0x12a594, 0x3e63dd, 0x8e4ec6, 0xd6409f,
        ] {
            for (ground, text) in [(1., 0.), (0., 1.)] {
                let behind = laid(hue, strongest, ground);
                assert!(contrast(behind, [text; 3]) >= 7., "{hue:06x} {ground}");
            }
        }
    }
}
