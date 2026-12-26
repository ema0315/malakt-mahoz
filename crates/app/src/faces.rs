use malakt_words::say;
use std::cell::RefCell;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{ActiveTheme, Placement, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::face::{kanji, roman, split};
pub use malakt_core::face::{Face, Owner};

use crate::clock::{self, px, FLASH, RING};
use crate::press::button;
use crate::render::{app_icon, col, row};
use crate::UI_SCALE;

const APPEAR: Duration = Duration::from_millis(220);
const FLIP: Duration = Duration::from_millis(420);

const fn rgb_of(hex: u32, a: f32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.,
        g: ((hex >> 8) & 0xff) as f32 / 255.,
        b: (hex & 0xff) as f32 / 255.,
        a,
    }
}

const PANEL: Rgba = rgb_of(0x0b0b0e, 1.);
const LAMP_WORK: Rgba = rgb_of(0xffb224, 1.);
const LAMP_REST: Rgba = rgb_of(0x4ade80, 1.);
const CARD_TOP: Rgba = rgb_of(0x2b2b30, 1.);
const CARD_BOTTOM: Rgba = rgb_of(0x1f1f23, 1.);
const CARD_INK: Rgba = rgb_of(0xf4f4f5, 1.);
const TOMATO: Rgba = rgb_of(0xe5432e, 1.);
const UNRIPE: Rgba = rgb_of(0x5fb04a, 1.);
const LEAF: Rgba = rgb_of(0x2f7d3a, 1.);
const VERMILION: Rgba = rgb_of(0xd9412b, 1.);

const SERIF: [&str; 7] = [
    "Times New Roman",
    "Georgia",
    "Baskerville",
    "Liberation Serif",
    "Noto Serif",
    "DejaVu Serif",
    "FreeSerif",
];
const MINCHO: [&str; 8] = [
    "Yu Mincho",
    "游明朝",
    "Hiragino Mincho ProN",
    "BIZ UDMincho",
    "Noto Serif CJK JP",
    "Noto Serif JP",
    "IPAMincho",
    "IPA明朝",
];

fn family(names: &[&str], cx: &App) -> Option<SharedString> {
    names
        .iter()
        .find(|name| crate::fonts::is_installed(name, cx))
        .map(|name| SharedString::from(*name))
}

#[derive(Clone)]
pub struct Reading {
    pub paint: malakt_core::clock_style::Paint,
    pub background: String,
    pub label: SharedString,
    pub prev: SharedString,
    pub secs: i64,
    pub countdown: bool,
    pub progress: f32,
    pub color: Hsla,
    pub work: bool,
    pub dim: bool,
    pub running: bool,
    pub area: Size<Pixels>,
}

impl Reading {
    pub fn ink(&self, face: Face, fallback: Hsla) -> Hsla {
        let ink = match face {
            Face::Minimal | Face::Jacket | Face::Tomato => self.paint.ink.or(self.paint.accent),
            _ => self.paint.ink,
        };
        ink.map_or(fallback, |n| rgb(n).into())
    }

    fn lamp(&self) -> Hsla {
        let lamp: Hsla = if self.work { LAMP_WORK } else { LAMP_REST }.into();
        let lamp = self.paint.accent.map_or(lamp, |n| rgb(n).into());
        if self.dim {
            lamp.opacity(0.45)
        } else {
            lamp
        }
    }

    fn w(&self) -> f32 {
        f32::from(self.area.width)
    }

    fn h(&self) -> f32 {
        f32::from(self.area.height)
    }
}

#[derive(Clone, Copy)]
pub struct TimeStyle {
    pub width: Option<Pixels>,
    pub height: Option<Pixels>,
    pub grow: bool,
    pub font: Pixels,
    pub line: Pixels,
    pub mono: bool,
}

impl TimeStyle {
    pub fn apply<E: Styled + FluentBuilder>(&self, d: E) -> E {
        d.map(|d| match self.width {
            Some(w) => d.w(w),
            None => d.w_full(),
        })
        .when_some(self.height, |d, h| d.h(h))
        .when(self.grow, |d| d.flex_1().min_h_0())
        .text_size(self.font)
        .line_height(self.line)
    }
}

fn card_width(r: &Reading) -> f32 {
    let (digits, colons) =
        r.label.chars().fold(
            (0., 0.),
            |(d, c), ch| {
                if ch == ':' {
                    (d, c + 1.)
                } else {
                    (d + 1., c)
                }
            },
        );
    let units = digits + colons * 0.4 + (digits + colons - 1.) * 0.12;
    (0.86 * r.w() / units)
        .min(0.5 * r.h() / 1.45)
        .clamp(20., 140.)
}

pub fn time_style(face: Face, r: &Reading) -> TimeStyle {
    let chars = r.label.chars().count();
    let long = chars > 5;
    let fixed = |w: f32, h: f32, font: f32| TimeStyle {
        width: Some(px(w)),
        height: Some(px(h)),
        grow: false,
        font: px(font),
        line: px(font + 4.),
        mono: true,
    };
    match face {
        Face::Ring => fixed(176., 52., 40.),
        Face::Jacket if long => fixed(160., 44., 30.),
        Face::Jacket => fixed(160., 52., 42.),
        Face::Analog | Face::Roman | Face::Hourglass | Face::Tomato if long => {
            fixed(150., 34., 24.)
        }
        Face::Analog | Face::Roman | Face::Hourglass | Face::Tomato => fixed(150., 36., 28.),
        Face::Dots | Face::Segments => TimeStyle {
            width: None,
            height: None,
            grow: true,
            ..fixed(0., 0., 40.)
        },
        Face::Flip => {
            let w = card_width(r);
            TimeStyle {
                width: None,
                height: Some(gpui_kit::px(w * 1.45)),
                grow: false,
                font: gpui_kit::px(w * 1.05),
                line: gpui_kit::px(w * 1.45),
                mono: true,
            }
        }
        Face::Minimal => {
            let font = (0.84 * r.w() / (0.6 * chars as f32))
                .min(0.5 * r.h())
                .max(24.);
            TimeStyle {
                width: None,
                height: Some(gpui_kit::px(font * 1.1)),
                grow: false,
                font: gpui_kit::px(font),
                line: gpui_kit::px(font * 1.1),
                mono: true,
            }
        }
        Face::Kanji => TimeStyle {
            width: None,
            height: None,
            grow: false,
            mono: false,
            ..fixed(0., 0., 40.)
        },
    }
}

pub fn digits(face: Face, r: &Reading, id: &'static str, motion: bool, cx: &App) -> AnyElement {
    match face {
        Face::Dots => glyph_canvas(r.label.clone(), r.lamp(), Glyphs::Dots),
        Face::Segments => glyph_canvas(r.label.clone(), r.lamp(), Glyphs::Segments),
        Face::Flip => flip(r, id, motion),
        Face::Kanji => tategaki(r, cx),
        _ => r.label.clone().into_any_element(),
    }
}

pub fn typeface<T: Styled + FluentBuilder>(d: T, r: &Reading, cx: &App) -> T {
    use crate::fonts::MonoFont;
    match r.paint.font.as_deref() {
        Some("mono") => d.mono_font(cx),
        Some("serif") => d.when_some(family(&SERIF, cx), |d, name| d.font_family(name)),
        Some("sans") => d.font_family(crate::fonts::ui(cx).primary),
        Some("bold") => d.font_weight(FontWeight::BOLD),
        Some("light") => d.font_weight(FontWeight::LIGHT),
        _ => d,
    }
}

fn tategaki(r: &Reading, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (h, m, s) = split(r.secs);
    let big = if h > 0 {
        format!("{}時間{}分", kanji(h), kanji(m))
    } else {
        format!("{}分", kanji(m))
    };
    let small = format!("{}秒", kanji(s));
    let rows = big.chars().count().max(4) as f32;
    let font = (0.72 * r.h() / (rows * 1.12)).min(0.17 * r.w()).max(14.);
    let column = |text: &str, size: f32, color: Hsla| {
        col()
            .items_center()
            .text_size(gpui_kit::px(size))
            .line_height(gpui_kit::px(size * 1.12))
            .text_color(color)
            .children(text.chars().map(|c| div().child(c.to_string())))
    };
    let ink = if r.dim {
        theme.muted_foreground
    } else {
        theme.foreground
    };
    let ink = r.paint.ink.map_or(ink, |n| rgb(n).into());
    let accent = r
        .paint
        .accent
        .map_or(Hsla::from(VERMILION), |n| rgb(n).into());
    let tall = font * 1.12 * rows;
    row()
        .items_start()
        .justify_center()
        .gap(gpui_kit::px(font * 0.45))
        .when(r.paint.font.as_deref().is_none_or(|f| f == "serif"), |d| {
            d.when_some(family(&MINCHO, cx), |d, name| d.font_family(name))
        })
        .child(column(&small, font * 0.58, theme.muted_foreground))
        .child(
            div()
                .w(gpui_kit::px(2. * UI_SCALE))
                .h(gpui_kit::px(tall))
                .bg(accent.opacity(0.22))
                .child(
                    div()
                        .w_full()
                        .h(relative(r.progress.clamp(0., 1.)))
                        .bg(accent),
                ),
        )
        .child(column(&big, font, ink))
        .into_any_element()
}

fn flip(r: &Reading, id: &'static str, motion: bool) -> AnyElement {
    let w = card_width(r);
    let (h, font) = (w * 1.45, w * 1.05);
    let half = gpui_kit::px(h / 2.);
    let radius = gpui_kit::px(w * 0.12);
    let old: Vec<char> = r.prev.chars().collect();
    let same_length = old.len() == r.label.chars().count();
    let ink = r
        .paint
        .ink
        .or(r.paint.accent)
        .map_or(Hsla::from(CARD_INK), |n| rgb(n).into());
    let piece = move |c: char, top: bool| {
        div()
            .absolute()
            .left_0()
            .w(gpui_kit::px(w))
            .h(half)
            .overflow_hidden()
            .bg(if top { CARD_TOP } else { CARD_BOTTOM })
            .map(|d| {
                if top {
                    d.rounded_t(radius)
                } else {
                    d.rounded_b(radius)
                }
            })
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w(gpui_kit::px(w))
                    .h(gpui_kit::px(h))
                    .map(|d| if top { d.bottom(-half) } else { d.top(-half) })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(ink)
                    .child(c.to_string()),
            )
    };
    row()
        .gap(gpui_kit::px(w * 0.12))
        .items_center()
        .justify_center()
        .text_size(gpui_kit::px(font))
        .line_height(gpui_kit::px(h))
        .children(r.label.chars().enumerate().map(|(i, c)| {
            if c == ':' {
                let dot = || {
                    div()
                        .size(gpui_kit::px(w * 0.13))
                        .rounded_full()
                        .bg(CARD_TOP)
                };
                return col()
                    .w(gpui_kit::px(w * 0.4))
                    .items_center()
                    .gap(gpui_kit::px(h * 0.2))
                    .child(dot())
                    .child(dot())
                    .into_any_element();
            }
            let before = if same_length { old[i] } else { c };
            let card = div()
                .relative()
                .w(gpui_kit::px(w))
                .h(gpui_kit::px(h))
                .rounded(radius)
                .shadow_md()
                .child(piece(c, true).top_0())
                .child(piece(c, false).top(half));
            let card = if motion && before != c {
                let key = |n: u64| {
                    ElementId::NamedInteger(
                        id.into(),
                        ((i as u64) << 12) | ((c as u64 & 0xff) << 2) | n,
                    )
                };
                let turn = || Animation::new(FLIP);
                card.child(
                    piece(before, false)
                        .top(half)
                        .with_animation(key(0), turn(), |d, t| {
                            d.opacity(if t >= 1. { 0. } else { 1. })
                        }),
                )
                .child(piece(before, true).bottom(half).with_animation(
                    key(1),
                    turn(),
                    move |d, t| {
                        let fold = ease_in(t * 2.);
                        d.h(half * (1. - fold))
                            .bg(Hsla::from(CARD_TOP).blend(gpui_kit::black().opacity(0.35 * fold)))
                    },
                ))
                .child(
                    piece(c, false)
                        .top(half)
                        .with_animation(key(2), turn(), move |d, t| {
                            let fall = ease_out(t * 2. - 1.);
                            d.h(half * fall)
                        }),
                )
            } else {
                card
            };
            card.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(half - gpui_kit::px(0.5 * UI_SCALE))
                    .h(gpui_kit::px(UI_SCALE))
                    .bg(gpui_kit::black().opacity(0.55)),
            )
            .into_any_element()
        }))
        .into_any_element()
}

fn ease_in(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    1. - (1. - t) * (1. - t)
}

fn line(progress: f32, color: Hsla, track: Hsla) -> Div {
    div()
        .h(px(3.))
        .rounded_full()
        .bg(track)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(progress.clamp(0., 1.)))
                .rounded_full()
                .bg(color),
        )
}

fn flash(key: (&'static str, u64), color: Hsla, round: bool) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .map(|d| {
            if round {
                d.rounded_full()
            } else {
                d.rounded(px(14.))
            }
        })
        .border_4()
        .border_color(color)
        .with_animation(
            ElementId::NamedInteger(key.0.into(), key.1),
            Animation::new(FLASH / 3).repeat(),
            |glow, delta| glow.opacity(1. - delta).m(-px(10.) * delta),
        )
        .into_any_element()
}

fn disc(r: &Reading) -> f32 {
    (0.74 * r.w()).min(0.96 * r.h()).max(150.)
}

#[allow(clippy::too_many_arguments)]
pub fn frame(
    face: Face,
    id: &'static str,
    r: &Reading,
    status: AnyElement,
    time: AnyElement,
    extra: Option<AnyElement>,
    flashing: Option<(&'static str, u64)>,
    motion: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let (color, progress) = (r.color, r.progress);
    let status = |color: Hsla| div().text_color(color).child(status);
    let inner = div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1();
    let glow = |round: bool| flashing.map(|key| flash(key, color, round));
    let mut outer_glow = glow(false);
    let inner = match face {
        Face::Ring => {
            outer_glow = None;
            inner.child(
                col()
                    .relative()
                    .flex_none()
                    .size(RING)
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(clock::ring(progress, color, theme.muted))
                    .child(status(muted))
                    .child(time)
                    .children(extra)
                    .children(glow(true)),
            )
        }
        Face::Jacket => {
            outer_glow = None;
            let size = gpui_kit::px(disc(r));
            inner.child(
                col()
                    .relative()
                    .flex_none()
                    .size(size)
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .rounded_full()
                    .shadow_lg()
                    .child(glass(
                        progress,
                        theme.background,
                        theme.mode.is_dark(),
                        (r.background.is_empty() || r.background == "jacket")
                            && r.paint.start.is_none(),
                        cx,
                    ))
                    .child(status(theme.foreground.opacity(0.75)))
                    .child(time)
                    .children(extra)
                    .children(glow(true)),
            )
        }
        Face::Analog => inner
            .child(dial(r, theme.foreground, theme.muted, None))
            .child(time)
            .child(status(muted))
            .children(extra),
        Face::Roman => {
            let name = status(muted)
                .text_xs()
                .when_some(family(&SERIF, cx), |d, name| d.font_family(name));
            inner
                .child(dial(
                    r,
                    theme.foreground,
                    theme.muted,
                    Some(name.into_any_element()),
                ))
                .child(time)
                .children(extra)
        }
        Face::Hourglass => inner
            .child(hourglass(r, theme.foreground))
            .child(time)
            .child(status(muted)),
        Face::Tomato => inner
            .child(tomato(r))
            .child(time)
            .child(status(muted))
            .children(extra),
        Face::Dots | Face::Segments => {
            let lamp = r.lamp();
            inner
                .gap_2()
                .child(
                    col()
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .gap_2()
                        .p(px(14.))
                        .rounded(px(14.))
                        .bg(PANEL)
                        .border_1()
                        .border_color(gpui_kit::white().opacity(0.08))
                        .child(status(lamp.opacity(0.7)).text_xs())
                        .child(time)
                        .child(line(progress, lamp, lamp.opacity(0.14)).w_full()),
                )
                .children(extra)
        }
        Face::Kanji => inner
            .gap_3()
            .child(time)
            .child(status(muted))
            .children(extra),
        Face::Flip => inner
            .gap_3()
            .child(status(muted))
            .child(time)
            .child(line(progress, color, theme.muted).w(relative(0.5)))
            .children(extra),
        Face::Minimal => inner.child(status(muted)).child(time).children(extra),
    };
    let outer = div().id(id).relative().w_full().flex_1().min_h(px(150.));
    let outer = if motion {
        outer.child(inner.with_animation(
            ElementId::NamedInteger("face-in".into(), face as u64),
            Animation::new(APPEAR).with_easing(ease_out_quint()),
            |d, delta| d.opacity(delta),
        ))
    } else {
        outer.child(inner)
    };
    outer.children(outer_glow)
}

#[derive(Clone)]
struct Jacket {
    sharp: Arc<RenderImage>,
    frosted: Arc<RenderImage>,
}

thread_local! {
    static JACKET: RefCell<Option<(u64, Option<Jacket>)>> = const { RefCell::new(None) };
    static JACKET_AT: RefCell<Vec<(WindowId, Bounds<Pixels>)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn render_image(mut pixels: image::RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

fn jacket(cx: &App) -> Option<Jacket> {
    let art = crate::now_playing::shared(cx)
        .read(cx)
        .track
        .as_ref()
        .and_then(|t| t.artwork.clone())?;
    JACKET.with_borrow_mut(|made| {
        if let Some((id, jacket)) = made.as_ref() {
            if *id == art.id {
                return jacket.clone();
            }
        }
        let jacket = image::load_from_memory(art.bytes()).ok().map(|decoded| {
            let sharp = decoded
                .resize(900, 900, image::imageops::FilterType::Triangle)
                .into_rgba8();
            let small = decoded
                .resize(200, 200, image::imageops::FilterType::Triangle)
                .into_rgba8();
            let sigma = small.width() as f32 * 0.07;
            Jacket {
                sharp: render_image(sharp),
                frosted: render_image(image::imageops::blur(&small, sigma)),
            }
        });
        *made = Some((art.id, jacket.clone()));
        jacket
    })
}

pub fn backdrop(face: Face, r: &Reading, cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    if let Some(bg) = crate::studio::background(&r.background, &r.paint, cx) {
        return Some(
            bg.id("clock-style-background")
                .absolute()
                .inset_0()
                .test_support()
                .into_any_element(),
        );
    }
    let face = match r.background.as_str() {
        "plain" => return None,
        "progress" => Face::Minimal,
        "jacket" => Face::Jacket,
        _ => face,
    };
    match face {
        Face::Minimal => Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(relative(r.progress.clamp(0., 1.)))
                .bg(r
                    .paint
                    .accent
                    .map_or(r.color, |n| rgb(n).into())
                    .opacity(0.16))
                .into_any_element(),
        ),
        Face::Jacket => {
            let jacket = jacket(cx);
            let back = div()
                .id("face-backdrop")
                .absolute()
                .inset_0()
                .overflow_hidden()
                .aria_label(if jacket.is_some() {
                    say!("ジャケット")
                } else {
                    say!("曲なし")
                })
                .test_support();
            Some(match jacket {
                Some(jacket) => back
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                let id = window.window_handle().window_id();
                                JACKET_AT.with_borrow_mut(|at| {
                                    at.retain(|(other, _)| *other != id);
                                    at.push((id, bounds));
                                });
                                let fit = ObjectFit::Cover.get_bounds(bounds, jacket.sharp.size(0));
                                if let Err(error) = window.paint_image(
                                    bounds,
                                    fit,
                                    Corners::default(),
                                    jacket.sharp.clone(),
                                    0,
                                    false,
                                ) {
                                    eprintln!("ジャケットを描けませんでした: {error}");
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(div().absolute().inset_0().bg(linear_gradient(
                        180.,
                        linear_color_stop(theme.background.opacity(0.05), 0.35),
                        linear_color_stop(theme.background.opacity(0.78), 1.),
                    )))
                    .into_any_element(),
                None => back
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme.muted.opacity(0.5))
                    .text_color(theme.muted_foreground.opacity(0.14))
                    .child(app_icon("music").size(px(170.)))
                    .into_any_element(),
            })
        }
        _ => None,
    }
}

fn glass(progress: f32, tint: Hsla, dark: bool, art: bool, cx: &App) -> impl IntoElement {
    let jacket = art.then(|| jacket(cx)).flatten();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let u = UI_SCALE;
            let radius = f32::from(bounds.size.width.min(bounds.size.height)) / 2.;
            let corners = Corners::all(gpui_kit::px(radius));
            let center = bounds.center();
            if let Some(jacket) = &jacket {
                let id = window.window_handle().window_id();
                let under = JACKET_AT
                    .with_borrow(|at| at.iter().find(|(other, _)| *other == id).map(|(_, b)| *b))
                    .unwrap_or_else(|| Bounds::new(Point::default(), window.viewport_size()));
                let fit = ObjectFit::Cover.get_bounds(under, jacket.frosted.size(0));
                if let Err(error) =
                    window.paint_image(bounds, fit, corners, jacket.frosted.clone(), 0, false)
                {
                    eprintln!("ガラスの後ろのジャケットを描けませんでした: {error}");
                }
            }
            let (top, bottom) = if dark { (0.18, 0.5) } else { (0.3, 0.62) };
            window.paint_quad(
                fill(
                    bounds,
                    linear_gradient(
                        180.,
                        linear_color_stop(tint.opacity(top), 0.),
                        linear_color_stop(tint.opacity(bottom), 1.),
                    ),
                )
                .corner_radii(corners),
            );
            let white = gpui_kit::white();
            stroke(
                window,
                &circle(center, radius - 0.75 * u, 0., 1.),
                1.5 * u,
                white.opacity(if dark { 0.28 } else { 0.6 }),
            );
            stroke(
                window,
                &circle(center, radius - 3. * u, 0., 1.),
                1. * u,
                gpui_kit::black().opacity(0.1),
            );
            stroke(
                window,
                &circle(center, radius - 4.5 * u, 0.78, 0.97),
                3. * u,
                white.opacity(0.75),
            );
            stroke(
                window,
                &circle(center, radius - 4.5 * u, 0.3, 0.44),
                2. * u,
                white.opacity(0.35),
            );
            if progress > 0. {
                stroke(
                    window,
                    &circle(center, radius - 10. * u, 0., progress.min(1.)),
                    2.5 * u,
                    white.opacity(0.9),
                );
            }
        },
    )
    .absolute()
    .inset_0()
}

pub fn menu_button(
    id: &'static str,
    owner: Owner,
    current: Face,
    pick: fn(Face, &mut App),
) -> AnyElement {
    button(id)
        .icon(app_icon("palette"))
        .tooltip(say!("表示テーマ"))
        .tooltip_placement(Placement::Bottom)
        .ghost()
        .xsmall()
        .pop_menu(move |mut menu, window, cx| {
            menu = menu.max_h(px(360.).min(window.viewport_size().height - px(45.)));
            for &face in owner.faces() {
                menu = menu.item(
                    PopupMenuItem::new(face.label())
                        .checked(face == current)
                        .on_click(move |_, _, cx| pick(face, cx)),
                );
            }
            crate::studio::menu(menu, owner, window, cx)
        })
        .into_any_element()
}

fn at(center: Point<Pixels>, radius: f32, turn: f32) -> Point<Pixels> {
    let angle = TAU * turn - FRAC_PI_2;
    point(
        center.x + gpui_kit::px(radius * angle.cos()),
        center.y + gpui_kit::px(radius * angle.sin()),
    )
}

fn stroke(window: &mut Window, points: &[Point<Pixels>], width: f32, color: Hsla) {
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    let mut path = PathBuilder::stroke(gpui_kit::px(width));
    path.move_to(*first);
    for p in rest {
        path.line_to(*p);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn polygon(window: &mut Window, points: &[Point<Pixels>], color: Hsla) {
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    let mut path = PathBuilder::fill();
    path.move_to(*first);
    for p in rest {
        path.line_to(*p);
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn circle(center: Point<Pixels>, radius: f32, from: f32, to: f32) -> Vec<Point<Pixels>> {
    let steps = ((to - from).abs() * 120.).ceil().max(2.) as usize;
    (0..=steps)
        .map(|i| at(center, radius, from + (to - from) * i as f32 / steps as f32))
        .collect()
}

pub(crate) fn hands(secs: i64, countdown: bool) -> (f32, f32) {
    let secs = secs.max(0);
    let (minute, second) = ((secs % 3600) as f32 / 3600., (secs % 60) as f32 / 60.);
    if countdown {
        ((1. - minute) % 1., (1. - second) % 1.)
    } else {
        (minute, second)
    }
}

fn dial(r: &Reading, ink: Hsla, plate: Hsla, inside: Option<AnyElement>) -> impl IntoElement {
    let (secs, color, countdown) = (r.secs.max(0), r.color, r.countdown);
    let roman_face = inside.is_some();
    let below = if roman_face { 64. } else { 84. };
    let size = (0.9 * r.w()).min(r.h() - below * UI_SCALE).max(110.);
    let radius = size / 2.;
    let face = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let u = UI_SCALE;
            let center = bounds.center();
            let radius = f32::from(bounds.size.width.min(bounds.size.height)) / 2. - 1. * u;
            let (minute, second) = hands(secs, countdown);
            let hours = (secs / 3600).min(6);
            if roman_face {
                stroke(window, &circle(center, radius - u, 0., 1.), 2. * u, ink);
                stroke(
                    window,
                    &circle(center, radius - 5. * u, 0., 1.),
                    0.75 * u,
                    ink.opacity(0.6),
                );
                stroke(
                    window,
                    &circle(center, radius * 0.66, 0., 1.),
                    0.75 * u,
                    ink.opacity(0.35),
                );
                for i in 0..60 {
                    let turn = i as f32 / 60.;
                    let long = i % 5 == 0;
                    stroke(
                        window,
                        &[
                            at(center, radius * if long { 0.6 } else { 0.63 }, turn),
                            at(center, radius * 0.66, turn),
                        ],
                        if long { 1.5 } else { 0.75 } * u,
                        ink.opacity(if long { 0.8 } else { 0.4 }),
                    );
                }
                for n in 1..=12 {
                    numeral(window, center, radius, n, ink);
                }
            } else {
                polygon(window, &circle(center, radius, 0., 1.), plate.opacity(0.7));
                let (from, to) = if countdown {
                    (minute, 1.)
                } else {
                    (0., minute)
                };
                let (from, to) = match (countdown && secs % 3600 == 0, secs > 0) {
                    (true, true) => (0., 1.),
                    (true, false) => (0., 0.),
                    _ => (from, to),
                };
                if to - from > 0.001 {
                    let mut wedge = vec![center];
                    wedge.extend(circle(center, radius * 0.86, from, to));
                    polygon(window, &wedge, color.opacity(0.85));
                }
                for i in 0..60 {
                    let turn = i as f32 / 60.;
                    let long = i % 5 == 0;
                    stroke(
                        window,
                        &[
                            at(center, radius * if long { 0.88 } else { 0.93 }, turn),
                            at(center, radius * 0.97, turn),
                        ],
                        if long { 2. } else { 1. } * u,
                        ink.opacity(if long { 0.85 } else { 0.35 }),
                    );
                }
            }
            for i in 0..hours {
                let x = (i as f32 - (hours - 1) as f32 / 2.) * 9. * u;
                let dot = point(
                    center.x + gpui_kit::px(x),
                    center.y - gpui_kit::px(radius * 0.3),
                );
                polygon(window, &circle(dot, 2.5 * u, 0., 1.), ink.opacity(0.7));
            }
            let reach = if roman_face { 0.56 } else { 0.8 };
            stroke(
                window,
                &[
                    at(center, radius * 0.1, minute + 0.5),
                    at(center, radius * reach, minute),
                ],
                if roman_face { 3. } else { 3.5 } * u,
                ink,
            );
            stroke(
                window,
                &[
                    at(center, radius * 0.16, second + 0.5),
                    at(center, radius * (reach + 0.06), second),
                ],
                1.25 * u,
                if roman_face { color } else { ink.opacity(0.55) },
            );
            polygon(window, &circle(center, 4.5 * u, 0., 1.), ink);
            polygon(window, &circle(center, 1.75 * u, 0., 1.), plate);
        },
    )
    .absolute()
    .inset_0();
    div()
        .relative()
        .flex_none()
        .size(gpui_kit::px(size))
        .child(face)
        .children(inside.map(|name| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(gpui_kit::px(radius * 1.26))
                .flex()
                .justify_center()
                .child(name)
        }))
}

fn numeral(window: &mut Window, center: Point<Pixels>, radius: f32, n: i64, ink: Hsla) {
    let text = roman(n);
    let height = radius * 0.17;
    let wide = |c: char| if c == 'I' { 0.2 } else { 0.62 } * height;
    let gap = 0.16 * height;
    let total: f32 = text.chars().map(wide).sum::<f32>() + gap * (text.chars().count() as f32 - 1.);
    let angle = TAU * n as f32 / 12.;
    let place = |x: f32, y: f32| {
        let along = radius * 0.81 + y;
        point(
            center.x + gpui_kit::px(along * angle.sin() + x * angle.cos()),
            center.y + gpui_kit::px(-along * angle.cos() + x * angle.sin()),
        )
    };
    let (top, bottom) = (height / 2., -height / 2.);
    let (thick, thin) = ((radius * 0.026).max(1.6), (radius * 0.011).max(0.8));
    let mut x = -total / 2.;
    for c in text.chars() {
        let w = wide(c);
        let (left, right, mid) = (x, x + w, x + w / 2.);
        match c {
            'I' => stroke(window, &[place(mid, top), place(mid, bottom)], thick, ink),
            'V' => {
                stroke(window, &[place(left, top), place(mid, bottom)], thick, ink);
                stroke(window, &[place(right, top), place(mid, bottom)], thin, ink);
            }
            _ => {
                stroke(
                    window,
                    &[place(left, top), place(right, bottom)],
                    thick,
                    ink,
                );
                stroke(window, &[place(right, top), place(left, bottom)], thin, ink);
            }
        }
        x += w + gap;
    }
    let over = 0.12 * height;
    for y in [top, bottom] {
        stroke(
            window,
            &[place(-total / 2. - over, y), place(total / 2. + over, y)],
            thin,
            ink,
        );
    }
}

fn bulb(d: f32) -> f32 {
    (d.clamp(0., 1.) * FRAC_PI_2).sin().powf(0.8)
}

pub(crate) fn sand_level(share: f32) -> f32 {
    const STEPS: usize = 200;
    let width = |i: usize| bulb((i as f32 + 0.5) / STEPS as f32);
    let total: f32 = (0..STEPS).map(width).sum();
    let mut sum = 0.;
    for i in 0..STEPS {
        sum += width(i);
        if sum >= share.clamp(0., 1.) * total {
            return (i + 1) as f32 / STEPS as f32;
        }
    }
    1.
}

fn hourglass(r: &Reading, ink: Hsla) -> impl IntoElement {
    let (color, progress, running) = (r.color, r.progress.clamp(0., 1.), r.running);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let u = UI_SCALE;
            let f = |v: Pixels| f32::from(v);
            let tall = (f(bounds.size.height) - 16. * u).min(f(bounds.size.width) * 1.5);
            let (cx, cy) = (f(bounds.center().x), f(bounds.center().y));
            let half_h = tall / 2.;
            let wide = tall * 0.3;
            let neck = 3. * u;
            let p = |x: f32, y: f32| point(gpui_kit::px(x), gpui_kit::px(y));
            let side = |d: f32, pad: f32| (neck + (wide - neck) * bulb(d) - pad).max(neck * 0.6);
            let y_of = |d: f32, up: bool| if up { cy - half_h * d } else { cy + half_h * d };
            const STEPS: usize = 40;
            let body = |from: f32, to: f32, up: bool, pad: f32| {
                let ds: Vec<f32> = (0..=STEPS)
                    .map(|i| from + (to - from) * i as f32 / STEPS as f32)
                    .collect();
                let mut points: Vec<_> = ds
                    .iter()
                    .map(|&d| p(cx - side(d, pad), y_of(d, up)))
                    .collect();
                points.extend(ds.iter().rev().map(|&d| p(cx + side(d, pad), y_of(d, up))));
                points
            };
            for up in [true, false] {
                polygon(window, &body(0., 1., up, 0.), ink.opacity(0.06));
            }
            let pad = 4. * u;
            let top = sand_level(1. - progress);
            if progress < 1. {
                polygon(window, &body(0., top * 0.94, true, pad), color);
            }
            let bottom = sand_level(1. - progress);
            if progress > 0. {
                polygon(window, &body(bottom * 0.94 + 0.03, 0.97, false, pad), color);
            }
            if running && progress > 0. && progress < 1. {
                stroke(
                    window,
                    &[p(cx, cy - neck), p(cx, y_of(0.97, false))],
                    1.5 * u,
                    color,
                );
            }
            for up in [true, false] {
                let ds = (0..=STEPS).map(|i| i as f32 / STEPS as f32);
                for sign in [-1., 1.] {
                    let edge: Vec<_> = ds
                        .clone()
                        .map(|d| p(cx + sign * side(d, 0.), y_of(d, up)))
                        .collect();
                    stroke(window, &edge, 2. * u, ink.opacity(0.8));
                }
            }
            for y in [cy - half_h, cy + half_h] {
                let bar = Bounds::new(
                    p(cx - wide - 8. * u, y - 3.5 * u),
                    size(gpui_kit::px(2. * wide + 16. * u), gpui_kit::px(7. * u)),
                );
                window.paint_quad(fill(bar, ink).corner_radii(gpui_kit::px(3.5 * u)));
            }
        },
    )
    .w_full()
    .flex_1()
    .min_h_0()
}

fn tomato(r: &Reading) -> impl IntoElement {
    let left = 1. - r.progress.clamp(0., 1.);
    let color: Hsla = if r.work { TOMATO } else { UNRIPE }.into();
    let dim = r.dim;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let u = UI_SCALE;
            let f = |v: Pixels| f32::from(v);
            let radius = ((f(bounds.size.height) - 30. * u) / 2.).min(f(bounds.size.width) * 0.36);
            let (rx, ry) = (radius * 1.08, radius * 0.94);
            let (cx, cy) = (f(bounds.center().x), f(bounds.center().y) + 10. * u);
            let p = |x: f32, y: f32| point(gpui_kit::px(x), gpui_kit::px(y));
            let arc = |from: f32, to: f32| -> Vec<Point<Pixels>> {
                (0..=96)
                    .map(|i| {
                        let a = from + (to - from) * i as f32 / 96.;
                        p(cx + rx * a.cos(), cy + ry * a.sin())
                    })
                    .collect()
            };
            polygon(window, &arc(0., TAU), color.opacity(0.2));
            if left > 0. {
                let a = (1. - 2. * left).clamp(-1., 1.).asin();
                polygon(
                    window,
                    &arc(a, PI - a),
                    color.opacity(if dim { 0.55 } else { 1. }),
                );
            }
            let shine: Vec<_> = (0..=32)
                .map(|i| {
                    let a = TAU * i as f32 / 32.;
                    p(
                        cx - rx * 0.42 + rx * 0.2 * a.cos(),
                        cy - ry * 0.38 + ry * 0.11 * a.sin(),
                    )
                })
                .collect();
            polygon(window, &shine, gpui_kit::white().opacity(0.22));
            let top = p(cx, cy - ry + radius * 0.07);
            stroke(
                window,
                &[top, p(cx + radius * 0.05, cy - ry - radius * 0.2)],
                radius * 0.07,
                LEAF.into(),
            );
            for k in 0..5 {
                let turn = k as f32 / 5. + 0.1;
                let flat = |q: Point<Pixels>| point(q.x, top.y + (q.y - top.y) * 0.55);
                let tip = flat(at(top, radius * 0.4, turn));
                let mid = |d: f32| flat(at(top, radius * 0.16, turn + d));
                polygon(window, &[top, mid(-0.08), tip, mid(0.08)], LEAF.into());
            }
        },
    )
    .w_full()
    .flex_1()
    .min_h_0()
}

#[derive(Clone, Copy)]
enum Glyphs {
    Dots,
    Segments,
}

fn glyph_canvas(label: SharedString, color: Hsla, glyphs: Glyphs) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (digit, colon, gap) = match glyphs {
                Glyphs::Dots => (5. / 7., 1. / 7., 1.4 / 7.),
                Glyphs::Segments => (0.54, 0.16, 0.16),
            };
            let count = label.chars().count() as f32;
            let colons = label.chars().filter(|c| *c == ':').count() as f32;
            let units = (count - colons) * digit + colons * colon + (count - 1.) * gap;
            let tall = (f32::from(bounds.size.width) / units)
                .min(f32::from(bounds.size.height))
                .max(7.);
            let mut x = f32::from(bounds.center().x) - units * tall / 2.;
            let y = f32::from(bounds.center().y) - tall / 2.;
            for c in label.chars() {
                let w = if c == ':' { colon } else { digit } * tall;
                let glyph = Bounds::new(
                    point(gpui_kit::px(x), gpui_kit::px(y)),
                    size(gpui_kit::px(w), gpui_kit::px(tall)),
                );
                match glyphs {
                    Glyphs::Dots => paint_dots(window, c, glyph, color),
                    Glyphs::Segments => paint_segments(window, c, glyph, color),
                }
                x += w + gap * tall;
            }
        },
    )
    .size_full()
    .into_any_element()
}

const DOTS: [[u8; 7]; 10] = [
    [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e],
    [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
    [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
    [0x1e, 0x01, 0x01, 0x0e, 0x01, 0x01, 0x1e],
    [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
    [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
    [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e],
    [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
    [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
    [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
];

fn paint_dots(window: &mut Window, c: char, b: Bounds<Pixels>, color: Hsla) {
    let cell = f32::from(b.size.height) / 7.;
    let round = |window: &mut Window, col: f32, row: f32, d: f32, color: Hsla| {
        let origin = point(
            b.origin.x + gpui_kit::px(col * cell + (cell - d) / 2.),
            b.origin.y + gpui_kit::px(row * cell + (cell - d) / 2.),
        );
        let dot = Bounds::new(origin, size(gpui_kit::px(d), gpui_kit::px(d)));
        window.paint_quad(fill(dot, color).corner_radii(gpui_kit::px(d / 2.)));
    };
    let dot = |window: &mut Window, col: usize, row: usize, on: bool| {
        let (col, row) = (col as f32, row as f32);
        if on {
            round(window, col, row, cell * 1.12, color.opacity(0.14));
            round(window, col, row, cell * 0.68, color);
        } else {
            round(
                window,
                col,
                row,
                cell * 0.68,
                gpui_kit::white().opacity(0.055),
            );
        }
    };
    match c.to_digit(10) {
        Some(n) => {
            for (row, bits) in DOTS[n as usize].iter().enumerate() {
                for col in 0..5 {
                    dot(window, col, row, bits >> (4 - col) & 1 == 1);
                }
            }
        }
        None => {
            for row in [2, 4] {
                dot(window, 0, row, true);
            }
        }
    }
}

const SEGMENTS: [u8; 10] = [
    0b1111110, 0b0110000, 0b1101101, 0b1111001, 0b0110011, 0b1011011, 0b1011111, 0b1110000,
    0b1111111, 0b1111011,
];

fn paint_segments(window: &mut Window, c: char, b: Bounds<Pixels>, color: Hsla) {
    let (x, y) = (f32::from(b.origin.x), f32::from(b.origin.y));
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    let lean = |px_: f32, py: f32| {
        point(
            gpui_kit::px(px_ + (y + h / 2. - py) * 0.09),
            gpui_kit::px(py),
        )
    };
    let off = gpui_kit::white().opacity(0.05);
    let Some(n) = c.to_digit(10) else {
        let d = w * 0.62;
        for at in [0.32, 0.68] {
            let (cx, cy) = (x + w / 2., y + h * at);
            polygon(
                window,
                &[
                    lean(cx - d / 2., cy - d / 2.),
                    lean(cx + d / 2., cy - d / 2.),
                    lean(cx + d / 2., cy + d / 2.),
                    lean(cx - d / 2., cy + d / 2.),
                ],
                color,
            );
        }
        return;
    };
    let t = w * 0.2;
    let gap = t * 0.14;
    let bar = |window: &mut Window, ax: f32, ay: f32, bx: f32, by: f32, on: bool| {
        let k = t / 2.;
        let points = if ay == by {
            let (ax, bx) = (ax + gap, bx - gap);
            [
                lean(ax, ay),
                lean(ax + k, ay - k),
                lean(bx - k, ay - k),
                lean(bx, ay),
                lean(bx - k, ay + k),
                lean(ax + k, ay + k),
            ]
        } else {
            let (ay, by) = (ay + gap, by - gap);
            [
                lean(ax, ay),
                lean(ax + k, ay + k),
                lean(ax + k, by - k),
                lean(ax, by),
                lean(ax - k, by - k),
                lean(ax - k, ay + k),
            ]
        };
        polygon(window, &points, if on { color } else { off });
    };
    let bits = SEGMENTS[n as usize];
    let on = |i: u8| bits >> (6 - i) & 1 == 1;
    let (l, r) = (x + t / 2., x + w - t / 2.);
    let (top, mid, bottom) = (y + t / 2., y + h / 2., y + h - t / 2.);
    bar(window, l, top, r, top, on(0));
    bar(window, r, top, r, mid, on(1));
    bar(window, r, mid, r, bottom, on(2));
    bar(window, l, bottom, r, bottom, on(3));
    bar(window, l, mid, l, bottom, on(4));
    bar(window, l, top, l, mid, on(5));
    bar(window, l, mid, r, mid, on(6));
}

#[cfg(test)]
mod tests {
    use super::{hands, rgb_of, sand_level, DOTS, SEGMENTS};

    #[test]
    fn 点と棒の数字はどれも形が違う() {
        for a in 0..10 {
            for b in a + 1..10 {
                assert_ne!(DOTS[a], DOTS[b], "{a} と {b}");
                assert_ne!(SEGMENTS[a], SEGMENTS[b], "{a} と {b}");
            }
        }
        assert_eq!(SEGMENTS[8].count_ones(), 7);
        assert_eq!(SEGMENTS[1].count_ones(), 2);
    }

    #[test]
    fn 色は16進の赤緑青と透明度から作る() {
        let c = rgb_of(0xff8000, 0.5);
        assert_eq!((c.r, c.g, c.b, c.a), (1., 128. / 255., 0., 0.5));
    }

    #[test]
    fn 針は時計回りに進む() {
        let (m1, s1) = hands(25 * 60, true);
        let (m2, s2) = hands(25 * 60 - 20, true);
        assert!(m2 > m1 && s2 > s1, "{m1} {m2} {s1} {s2}");
        assert_eq!(hands(0, true), (0., 0.));
        assert!((hands(15 * 60, true).0 - 0.75).abs() < 1e-6);
        let (m1, s1) = hands(10, false);
        let (m2, s2) = hands(30, false);
        assert!(m2 > m1 && s2 > s1);
    }

    #[test]
    fn 砂は割合どおりにたまる() {
        assert!(sand_level(0.) < 0.02);
        assert!((sand_level(1.) - 1.).abs() < 1e-6);
        let (a, b, c) = (sand_level(0.25), sand_level(0.5), sand_level(0.75));
        assert!(a < b && b < c);
    }
}
