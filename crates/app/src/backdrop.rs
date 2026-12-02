use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use malakt_core::bots::{AiBot, Backdrop};

const TINT: f32 = 0.09;
const FADE: f32 = 0.22;
const LINES_BASE: f32 = 0.05;
const LINES: f32 = 0.14;
const VEIL: f32 = 0.62;

fn hue(custom: Option<u32>, bot: &AiBot, cx: &App) -> Hsla {
    custom
        .map(|hex| rgb(hex).into())
        .or_else(|| crate::render::workspace_color(bot.color.as_deref()))
        .unwrap_or(cx.theme().foreground)
}

pub fn paint(backdrop: &Backdrop, bot: &AiBot, cx: &App) -> Div {
    let fill = div().size_full().overflow_hidden();
    match backdrop {
        Backdrop::Tint(custom) => fill.bg(hue(*custom, bot, cx).opacity(TINT)),
        Backdrop::Fade(top, bottom) => {
            let top = hue(*top, bot, cx);
            let end = match bottom {
                Some(bottom) => linear_color_stop(hue(Some(*bottom), bot, cx).opacity(FADE), 1.),
                None => linear_color_stop(top.opacity(0.), 0.7),
            };
            fill.bg(linear_gradient(
                180.,
                linear_color_stop(top.opacity(FADE), 0.),
                end,
            ))
        }
        Backdrop::Lines(custom) => {
            let hue = hue(*custom, bot, cx);
            fill.bg(hue.opacity(LINES_BASE))
                .child(
                    div()
                        .size_full()
                        .bg(pattern_slash(hue.opacity(LINES), 1.5, 10.)),
                )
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
                    .bg(cx.theme().background.opacity(VEIL)),
            ),
    }
}

pub fn layer(bot: &AiBot, cx: &App) -> Option<Div> {
    bot.backdrop()
        .map(|backdrop| paint(&backdrop, bot, cx).absolute().inset_0())
}

#[cfg(test)]
mod tests {
    use super::{FADE, LINES, LINES_BASE, TINT, VEIL};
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
