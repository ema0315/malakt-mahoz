use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use malakt_core::bots::{
    AiBot, Backdrop, BackdropStyle, Effect, Fit, Layer, Scene, Tuning, BUILT_IN_SHAPES,
};
use std::f32::consts::TAU;
use std::sync::Arc;

const TINT: f32 = 0.09;
const FADE: f32 = 0.22;
const LINES_BASE: f32 = 0.05;
const LINES: f32 = 0.14;
const VEIL: f32 = 0.62;
const VIVID_TINT: f32 = 0.35;
const VIVID_FADE: f32 = 0.6;
const VIVID_LINES_BASE: f32 = 0.2;
const VIVID_LINES: f32 = 0.4;
const VIVID_VEIL: f32 = 0.3;
const EFFECT_FPS: f32 = 20.;
const SVG_DIR: &str = "backdrop/";
const BACKDROP_PX: u32 = 2560;

const STAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 0C12.9 7.6 16.4 11.1 24 12C16.4 12.9 12.9 16.4 12 24C11.1 16.4 7.6 12.9 0 12C7.6 11.1 11.1 7.6 12 0Z" fill="currentColor"/></svg>"#;
const DOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="12" fill="currentColor"/></svg>"#;
const RAYS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-50 -50 100 100"><g fill="currentColor"><path d="M0 0L-4.2 -50H4.2Z"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(30)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(60)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(90)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(120)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(150)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(180)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(210)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(240)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(270)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(300)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(330)"/></g></svg>"#;

pub fn svg_asset(path: &str) -> Option<&'static str> {
    match path.strip_prefix(SVG_DIR)? {
        "star.svg" => Some(STAR),
        "dot.svg" => Some(DOT),
        "rays.svg" => Some(RAYS),
        _ => None,
    }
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

struct Strength {
    tint: f32,
    fade: f32,
    lines_base: f32,
    lines: f32,
    veil: f32,
}

fn strength(vivid: bool) -> Strength {
    if vivid {
        Strength {
            tint: VIVID_TINT,
            fade: VIVID_FADE,
            lines_base: VIVID_LINES_BASE,
            lines: VIVID_LINES,
            veil: VIVID_VEIL,
        }
    } else {
        Strength {
            tint: TINT,
            fade: FADE,
            lines_base: LINES_BASE,
            lines: LINES,
            veil: VEIL,
        }
    }
}

pub fn paint(backdrop: &Backdrop, style: BackdropStyle, bot: &AiBot, cx: &App) -> Div {
    paint_tuned(backdrop, &Tuning::default(), style.vivid, bot, cx)
}

fn toward(angle: f32) -> (f32, f32) {
    let turn = angle.to_radians();
    (turn.sin(), -turn.cos())
}

fn blend_toward(colors: &[Hsla], alpha: f32, angle: f32) -> Div {
    if colors.len() < 2 {
        return blend(colors, alpha);
    }
    let (dx, dy) = toward(angle);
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
    let power = strength(vivid);
    match backdrop {
        Backdrop::Tint(hues) => fill.child(blend(
            &colors(hues, bot, cx),
            tuning.alpha.unwrap_or(power.tint),
        )),
        Backdrop::Fade(hues) => {
            let alpha = tuning.alpha.unwrap_or(power.fade);
            let angle = tuning.angle.unwrap_or(180.);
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
                    tuning.width.unwrap_or(1.5),
                    tuning.gap.unwrap_or(10.),
                )))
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

fn unit(seed: u32, index: u32, salt: u32) -> f32 {
    let mut z = ((seed as u64) << 40) ^ ((index as u64) << 8) ^ salt as u64;
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

struct Defaults {
    count: u32,
    size: (f32, f32),
    alpha: f32,
    shape: &'static str,
    period: (f32, f32),
}

fn defaults(effect: Effect, vivid: bool) -> Defaults {
    match effect {
        Effect::Sparkle => Defaults {
            count: 14,
            size: (12., 24.),
            alpha: 0.95,
            shape: "star",
            period: (1.5, 2.9),
        },
        Effect::Float => Defaults {
            count: 5,
            size: (140., 240.),
            alpha: if vivid { 0.3 } else { 0.14 },
            shape: "dot",
            period: (7., 11.),
        },
        Effect::Spin => Defaults {
            count: 1,
            size: (900., 900.),
            alpha: if vivid { 0.22 } else { 0.08 },
            shape: "rays",
            period: (60., 60.),
        },
        Effect::Fall => Defaults {
            count: 40,
            size: (6., 14.),
            alpha: if vivid { 0.8 } else { 0.4 },
            shape: "dot",
            period: (5., 9.),
        },
    }
}

fn timed(seconds: f32) -> TimedTransformation {
    let seconds = if seconds.is_finite() {
        seconds.abs()
    } else {
        0.
    };
    TimedTransformation::new(Duration::from_secs_f32(seconds.min(86_400.)))
}

struct Mover<'a> {
    effect: Effect,
    tuning: &'a Tuning,
    vivid: bool,
    seed: u32,
    reach: f32,
}

fn entry((dx, dy): (f32, f32), along: f32) -> (f32, f32) {
    if dy.abs() >= dx.abs() {
        (along, if dy >= 0. { 0. } else { 1. })
    } else {
        (if dx >= 0. { 0. } else { 1. }, along)
    }
}

impl Mover<'_> {
    fn flow(&self, speed: f32) -> (f32, f32) {
        let (dx, dy) = toward(self.tuning.angle.unwrap_or(180.));
        if speed < 0. {
            (-dx, -dy)
        } else {
            (dx, dy)
        }
    }

    fn place(&self, i: u32, drawn: &Shape, palette: &[Hsla]) -> Div {
        let d = defaults(self.effect, self.vivid);
        let r = |salt| unit(self.seed, i, salt);
        let (low, high) = self.tuning.size.unwrap_or(d.size);
        let size = (low + (high - low) * r(0)).max(0.);
        let speed = self.tuning.speed.unwrap_or(1.);
        let (x, y) = match (self.effect, self.tuning.count) {
            (Effect::Spin, None) => (0.5, 0.35),
            (Effect::Fall, _) => entry(self.flow(speed), r(1)),
            _ => (r(1), r(2)),
        };
        let still = speed == 0.;
        let period = (d.period.0 + (d.period.1 - d.period.0) * r(3)) / speed;
        let alpha = self.tuning.alpha.unwrap_or(d.alpha);
        let tilt = self.tuning.angle.unwrap_or(0.).to_radians();
        let color = palette[i as usize % palette.len()];
        let motion = match self.effect {
            Effect::Sparkle => {
                let small = Transformation::scale(size_from(0.25))
                    .with_rotation(radians(tilt))
                    .with_alpha(alpha * 0.1);
                let big = Transformation::scale(size_from(1.))
                    .with_rotation(radians(tilt))
                    .with_alpha(alpha);
                timed(period)
                    .from(if still { big } else { small })
                    .to(big)
                    .with_easing(Easing::EaseInOut)
                    .alternate()
            }
            Effect::Float => {
                let (dx, dy) = match self.tuning.angle {
                    Some(angle) => toward(angle),
                    None if i.is_multiple_of(2) => toward(45.),
                    None => toward(315.),
                };
                let reach = 40. + 30. * r(4);
                let here = Transformation::translate(point(px(0.), px(0.))).with_alpha(alpha);
                let there = Transformation::translate(point(px(dx * reach), px(dy * reach)))
                    .with_alpha(alpha);
                timed(period)
                    .from(here)
                    .to(if still { here } else { there })
                    .with_easing(Easing::EaseInOut)
                    .alternate()
            }
            Effect::Spin => {
                let pose = Transformation::scale(size_from(1.8))
                    .with_rotation(radians(tilt))
                    .with_alpha(alpha);
                if still {
                    timed(0.).from(pose).to(pose)
                } else if speed < 0. {
                    timed(period)
                        .from(pose.with_rotation(radians(tilt + TAU)))
                        .to(pose)
                } else {
                    TimedTransformation::rotation(
                        Duration::from_secs_f32(period.abs().min(86_400.)),
                        pose,
                    )
                }
            }
            Effect::Fall => {
                let (dx, dy) = self.flow(speed);
                let here = Transformation::translate(point(px(0.), px(0.))).with_alpha(alpha);
                let away = self.reach + size;
                let gone = Transformation::translate(point(px(dx * away), px(dy * away)))
                    .with_alpha(alpha);
                timed(period).from(here).to(if still { here } else { gone })
            }
        };
        at(x, y, size, shape(drawn, size, color, motion))
    }
}

fn effect_layer(
    index: usize,
    (effect, hues, tuning): (Effect, &[u32], &Tuning),
    scene: &Scene,
    bot: &AiBot,
    reach: f32,
    cx: &App,
) -> Div {
    let d = defaults(effect, scene.vivid);
    let palette: Vec<Hsla> = match hues {
        [] if effect == Effect::Sparkle && scene.vivid => vec![white()],
        [] => vec![accent(scene.backdrop().as_ref(), bot, cx)],
        hues => hues.iter().map(|h| rgb(*h).into()).collect(),
    };
    let drawn = shape_of(tuning.shape.as_deref().unwrap_or(d.shape), cx);
    let mover = Mover {
        effect,
        tuning,
        vivid: scene.vivid,
        seed: tuning.seed.unwrap_or(index as u32),
        reach,
    };
    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .children((0..tuning.count.unwrap_or(d.count)).map(|i| mover.place(i, &drawn, &palette)))
}

fn size_from(factor: f32) -> Size<f32> {
    size(factor, factor)
}

pub const SHADOW_ALPHA: f32 = 1.;
pub const SHADOW_WIDTH: f32 = 1.5;
pub const SHADOW_BLUR: f32 = 1.5;

pub fn halo(bot: &AiBot, cx: &App) -> TextHalo {
    let scene = bot.scene();
    let shadow = scene.shadow.unwrap_or_default();
    let color = shadow
        .color
        .or(scene.text.map(opposite))
        .map_or(cx.theme().background, |hex| rgb(hex).into());
    TextHalo {
        color: color.alpha(shadow.alpha.unwrap_or(SHADOW_ALPHA).clamp(0., 1.)),
        solid: shadow.width.unwrap_or(SHADOW_WIDTH).max(0.),
        blur: shadow.blur.unwrap_or(SHADOW_BLUR).max(0.),
    }
}

pub fn opposite(text: u32) -> u32 {
    if Hsla::from(rgb(text)).l > 0.5 {
        0x000000
    } else {
        0xffffff
    }
}

pub fn ink(bot: &AiBot, cx: &App) -> Option<TextInk> {
    let theme = cx.theme();
    bot.scene().text.map(|hex| TextInk {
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
    use super::{
        FADE, LINES, LINES_BASE, TINT, VEIL, VIVID_FADE, VIVID_LINES, VIVID_LINES_BASE, VIVID_TINT,
        VIVID_VEIL,
    };
    use gpui_kit::rgb;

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

    fn laid(hue: u32, strength: f32, ground: f32) -> [f32; 3] {
        let hue = rgb(hue);
        [hue.r, hue.g, hue.b].map(|channel| ground + (channel - ground) * strength)
    }

    #[test]
    fn text_stays_readable_over_every_vivid_background_in_light_and_dark() {
        let strongest = [
            VIVID_TINT,
            VIVID_FADE,
            VIVID_LINES_BASE + VIVID_LINES,
            1. - VIVID_VEIL,
        ]
        .into_iter()
        .fold(0., f32::max);
        assert!(strongest > TINT.max(FADE).max(LINES_BASE + LINES));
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
        let strongest = [TINT, FADE, LINES_BASE + LINES, 1. - VEIL]
            .into_iter()
            .fold(0., f32::max);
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
