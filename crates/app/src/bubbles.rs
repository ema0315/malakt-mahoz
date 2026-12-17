use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use malakt_core::bots::{AiBot, BubbleLook, Speaker};

use crate::theme::Color;

pub const PALETTE: [u32; 8] = [
    0xe5484d, 0xf76b15, 0xd99a00, 0x30a46c, 0x12a594, 0x3e63dd, 0x8e4ec6, 0xd6409f,
];
const PALE: f32 = 0.2;
const READABLE: f32 = 4.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BubbleColors {
    pub fill: Hsla,
    pub text: Hsla,
    pub border: Option<Hsla>,
    pub halo: Option<Hsla>,
}

pub fn pale(hue: u32) -> u32 {
    let mix = |shift: u32| {
        let channel = ((hue >> shift) & 0xff) as f32;
        ((channel * PALE + 255. * (1. - PALE)).round() as u32) << shift
    };
    mix(16) | mix(8) | mix(0)
}

pub fn choices() -> Vec<Option<u32>> {
    std::iter::once(None)
        .chain(PALETTE.into_iter().map(|hue| Some(pale(hue))))
        .chain(PALETTE.into_iter().map(Some))
        .collect()
}

fn under(color: Hsla, ground: Hsla) -> Hsla {
    let (top, bottom) = (Rgba::from(color), Rgba::from(ground));
    let mix = |a: f32, b: f32| b + (a - b) * top.a;
    Rgba {
        r: mix(top.r, bottom.r),
        g: mix(top.g, bottom.g),
        b: mix(top.b, bottom.b),
        a: 1.,
    }
    .into()
}

pub fn ink(fill: Hsla, cx: &App) -> Hsla {
    let theme = cx.theme();
    let solid = Color::from(under(fill, theme.background));
    let contrast = |text: Hsla| solid.contrast(Color::from(text));
    let best = |a: Hsla, b: Hsla| if contrast(a) >= contrast(b) { a } else { b };
    let themed = best(theme.foreground, theme.background.alpha(1.));
    if contrast(themed) >= READABLE {
        themed
    } else {
        best(black(), white())
    }
}

pub fn look(bot: &AiBot, speaker: Speaker, cx: &App) -> BubbleLook {
    bot.bubbles().look(speaker, cx.theme().mode.is_dark())
}

pub fn colors(bot: Option<&AiBot>, speaker: Speaker, cx: &App) -> BubbleColors {
    let theme = cx.theme();
    let (fill, text) = match speaker {
        Speaker::Bot => (theme.secondary, theme.foreground),
        Speaker::Me => (theme.primary, theme.primary_foreground),
    };
    let look = bot.map(|bot| look(bot, speaker, cx)).unwrap_or_default();
    painted(look, fill, text, cx)
}

pub fn painted(look: BubbleLook, fill: Hsla, text: Hsla, cx: &App) -> BubbleColors {
    let fill = match look.fill {
        Some(hex) => Hsla::from(rgb(hex)),
        None => fill,
    };
    let fill = match look.alpha {
        Some(alpha) => fill.alpha(alpha.clamp(0., 1.)),
        None => fill,
    };
    let text = match (look.text, look.fill.or(look.alpha.map(|_| 0))) {
        (Some(hex), _) => rgb(hex).into(),
        (None, Some(_)) => ink(fill, cx),
        (None, None) => text,
    };
    BubbleColors {
        fill,
        text,
        border: look.border.map(|hex| rgb(hex).into()),
        halo: (look.fill.is_some() || look.alpha.is_some())
            .then(|| under(fill, cx.theme().background).alpha(1.)),
    }
}

pub fn outline(colors: BubbleColors, radius: Pixels) -> Option<Div> {
    colors.border.map(|border| {
        div()
            .absolute()
            .inset_0()
            .rounded(radius)
            .border_1()
            .border_color(border)
    })
}

pub trait Bubble: Styled + Sized {
    fn bubble(self, colors: BubbleColors) -> Self {
        let mut this = self
            .bg(colors.fill)
            .text_color(colors.text)
            .text_ink(TextInk::none());
        if let Some(halo) = colors.halo {
            this = this.text_halo(TextHalo {
                color: halo,
                solid: crate::backdrop::SHADOW_WIDTH,
                blur: crate::backdrop::SHADOW_BLUR,
            });
        }
        this
    }
}

impl<T: Styled + Sized> Bubble for T {}
