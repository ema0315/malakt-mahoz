use gpui_kit::prelude::FluentBuilder;
use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use malakt_core::bots::{AiBot, Backdrop, BackdropStyle, Effect};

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

const STAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 0C12.9 7.6 16.4 11.1 24 12C16.4 12.9 12.9 16.4 12 24C11.1 16.4 7.6 12.9 0 12C7.6 11.1 11.1 7.6 12 0Z" fill="currentColor"/></svg>"#;
const DOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="12" fill="currentColor"/></svg>"#;
const RAYS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-50 -50 100 100"><g fill="currentColor"><path d="M0 0L-4.2 -50H4.2Z"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(30)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(60)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(90)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(120)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(150)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(180)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(210)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(240)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(270)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(300)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(330)"/></g></svg>"#;

const STARS: [(f32, f32, f32, u64); 14] = [
    (0.08, 0.12, 18., 1700),
    (0.27, 0.06, 12., 2300),
    (0.46, 0.18, 22., 1900),
    (0.71, 0.09, 14., 2700),
    (0.9, 0.2, 20., 1500),
    (0.15, 0.38, 14., 2900),
    (0.62, 0.33, 12., 2100),
    (0.84, 0.47, 24., 1800),
    (0.33, 0.55, 18., 2500),
    (0.06, 0.66, 22., 2000),
    (0.52, 0.7, 14., 1600),
    (0.76, 0.78, 18., 2400),
    (0.24, 0.86, 12., 2200),
    (0.93, 0.9, 16., 2800),
];

const BUBBLES: [(f32, f32, f32, f32, u64); 5] = [
    (0.1, 0.15, 180., 50., 9000),
    (0.65, 0.05, 240., -60., 11000),
    (0.35, 0.5, 140., 70., 7000),
    (0.8, 0.6, 220., -40., 10000),
    (0.05, 0.8, 200., 60., 8000),
];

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
    let fill = div().size_full().overflow_hidden();
    let power = strength(style.vivid);
    match backdrop {
        Backdrop::Tint(hues) => fill.child(blend(&colors(hues, bot, cx), power.tint)),
        Backdrop::Fade(hues) => match colors(hues, bot, cx).as_slice() {
            [one] => fill.bg(linear_gradient(
                180.,
                linear_color_stop(one.opacity(power.fade), 0.),
                linear_color_stop(one.opacity(0.), 0.7),
            )),
            many => fill.child(blend(many, power.fade)),
        },
        Backdrop::Lines(hues) => {
            let all = colors(hues, bot, cx);
            let ground = if all.len() > 1 { &all[1..] } else { &all[..] };
            fill.relative()
                .child(blend(ground, power.lines_base).absolute().inset_0())
                .child(div().absolute().inset_0().bg(pattern_slash(
                    all[0].opacity(power.lines),
                    1.5,
                    10.,
                )))
        }
        Backdrop::Image(name) => fill
            .relative()
            .children(crate::icons::custom_image(name, cx).map(|image| {
                img(image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
            }))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(cx.theme().background.opacity(power.veil)),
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

fn shape(name: &str, size: f32, color: Hsla, motion: TimedTransformation) -> Svg {
    svg()
        .path(format!("{SVG_DIR}{name}.svg"))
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

fn effect_layer(
    effect: Effect,
    backdrop: Option<&Backdrop>,
    style: BackdropStyle,
    bot: &AiBot,
    cx: &App,
) -> Div {
    let color = accent(backdrop, bot, cx);
    let layer = div().absolute().inset_0().overflow_hidden();
    match effect {
        Effect::Sparkle => {
            let color = if style.vivid { white() } else { color };
            layer.children(STARS.iter().map(|&(x, y, size, ms)| {
                let small = Transformation::scale(size_from(0.25)).with_alpha(0.1);
                let big = Transformation::scale(size_from(1.)).with_alpha(0.95);
                let twinkle = TimedTransformation::new(Duration::from_millis(ms))
                    .from(small)
                    .to(big)
                    .with_easing(Easing::EaseInOut)
                    .alternate();
                at(x, y, size, shape("star", size, color, twinkle))
            }))
        }
        Effect::Float => {
            let alpha = if style.vivid { 0.3 } else { 0.14 };
            layer.children(BUBBLES.iter().map(|&(x, y, size, reach, ms)| {
                let here = Transformation::translate(point(px(0.), px(0.))).with_alpha(alpha);
                let there =
                    Transformation::translate(point(px(reach), px(-reach.abs()))).with_alpha(alpha);
                let drift = TimedTransformation::new(Duration::from_millis(ms))
                    .from(here)
                    .to(there)
                    .with_easing(Easing::EaseInOut)
                    .alternate();
                at(x, y, size, shape("dot", size, color, drift))
            }))
        }
        Effect::Spin => {
            let alpha = if style.vivid { 0.22 } else { 0.08 };
            let size = 900.;
            let turn = TimedTransformation::rotation(
                Duration::from_secs(60),
                Transformation::scale(size_from(1.8)).with_alpha(alpha),
            );
            layer.child(at(0.5, 0.35, size, shape("rays", size, color, turn)))
        }
    }
}

fn size_from(factor: f32) -> Size<f32> {
    size(factor, factor)
}

pub fn layer(bot: &AiBot, cx: &App) -> Option<Div> {
    if !bot.has_backdrop() {
        return None;
    }
    let backdrop = bot.backdrop();
    let style = bot.backdrop_style();
    let moving = !style.effects.is_empty() && !cx.reduce_motion();
    Some(
        div()
            .absolute()
            .inset_0()
            .children(
                backdrop
                    .as_ref()
                    .map(|backdrop| paint(backdrop, style, bot, cx).absolute().inset_0()),
            )
            .when(moving, |this| {
                this.child(
                    div()
                        .id("ai-backdrop-effect")
                        .absolute()
                        .inset_0()
                        .children(
                            style.effects.iter().map(|effect| {
                                effect_layer(effect, backdrop.as_ref(), style, bot, cx)
                            }),
                        )
                        .test_support(),
                )
            }),
    )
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
