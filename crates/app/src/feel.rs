use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::component::button::{Button, Fade};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::theme::Feel;

fn white(alpha: f32) -> Hsla {
    gpui_kit::white().opacity(alpha)
}

fn dark_ink(alpha: f32) -> Hsla {
    gpui_kit::black().opacity(alpha)
}

fn edge(color: Hsla, offset: f32, blur: f32, inset: bool) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(offset)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset,
    }
}

fn ring(dark: bool) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            spread_radius: px(1.),
            ..edge(white(if dark { 0.16 } else { 0.55 }), 0., 0., true)
        },
        edge(white(if dark { 0.3 } else { 0.85 }), 1., 0., true),
    ]
}

#[derive(Default)]
struct Look {
    fill: Option<(Hsla, Hsla)>,
    glow: Vec<BoxShadow>,
    inner: Vec<BoxShadow>,
}

impl Look {
    fn flat(color: Hsla) -> Self {
        Look {
            fill: Some((color, color)),
            ..Look::default()
        }
    }

    fn hover(color: Hsla, on_top: bool, square: bool, cx: &App) -> Self {
        Look::hover_as(crate::theme::feel(cx), color, on_top, square, cx)
    }

    fn hover_as(feel: Feel, color: Hsla, on_top: bool, square: bool, cx: &App) -> Self {
        let theme = cx.theme();
        let dark = theme.mode.is_dark();
        match feel {
            Feel::Standard => Look::flat(color),
            Feel::Glass if square => Look::flat(white(if dark { 0.07 } else { 0.3 })),
            Feel::Glass => {
                let (top, bottom) = match (on_top, dark) {
                    (false, true) => (0.16, 0.07),
                    (false, false) => (0.55, 0.3),
                    (true, true) => (0.14, 0.03),
                    (true, false) => (0.3, 0.06),
                };
                Look {
                    fill: Some((white(top), white(bottom))),
                    glow: Vec::new(),
                    inner: ring(dark),
                }
            }
            Feel::Crisp => Look::flat(theme.foreground.opacity(0.08)),
            Feel::Tint => Look::flat(theme.primary.opacity(0.14)),
        }
    }

    fn press(color: Hsla, cx: &App) -> Self {
        let theme = cx.theme();
        match crate::theme::feel(cx) {
            Feel::Standard => Look::flat(color),
            Feel::Glass => Look {
                fill: Some((dark_ink(0.16), white(0.1))),
                glow: Vec::new(),
                inner: vec![edge(dark_ink(0.3), 1., 3., true)],
            },
            Feel::Crisp => Look::flat(theme.foreground.opacity(0.16)),
            Feel::Tint => Look::flat(theme.primary.opacity(0.28)),
        }
    }

    fn paint(
        &self,
        bounds: Bounds<Pixels>,
        radii: Corners<Pixels>,
        value: f32,
        window: &mut Window,
    ) {
        let fade = |shadows: &[BoxShadow]| -> Vec<BoxShadow> {
            shadows
                .iter()
                .map(|shadow| BoxShadow {
                    color: shadow.color.opacity(value),
                    ..shadow.clone()
                })
                .collect()
        };
        if !self.glow.is_empty() {
            window.paint_drop_shadows(bounds, radii, &fade(&self.glow));
        }
        if let Some((top, bottom)) = self.fill {
            let fill: Background = if top == bottom {
                top.opacity(value).into()
            } else {
                linear_gradient(
                    180.,
                    linear_color_stop(top.opacity(value), 0.),
                    linear_color_stop(bottom.opacity(value), 1.),
                )
            };
            window.paint_quad(quad(
                bounds,
                radii,
                fill,
                px(0.),
                gpui_kit::transparent_black(),
                BorderStyle::default(),
            ));
        }
        if !self.inner.is_empty() {
            window.paint_inset_shadows(bounds, radii, &fade(&self.inner));
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Hover,
    Press,
}

struct WashState {
    fade: Fade,
    held: Rc<Cell<bool>>,
}

#[derive(Clone, Copy)]
struct Strength {
    scale: f32,
    snap: bool,
    instant: bool,
}

impl Strength {
    const FULL: Strength = Strength {
        scale: 1.,
        snap: false,
        instant: false,
    };
}

fn wash(
    kind: Kind,
    color: Hsla,
    radii: Option<CornersRefinement<AbsoluteLength>>,
    on_top: bool,
    strength: Strength,
) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let hovered = hitbox.is_hovered(window);
            let now = Instant::now();
            let spot = ((f32::from(bounds.origin.x) as i64 as u64) << 32)
                ^ (f32::from(bounds.origin.y) as i64 as u64 & 0xffff_ffff);
            let name = match kind {
                Kind::Hover => "wash-hover",
                Kind::Press => "wash-press",
            };
            let still = strength.instant || cx.reduce_motion();
            let (value, moving, held) =
                window.with_global_id(ElementId::NamedInteger(name.into(), spot), |id, window| {
                    window.with_element_state(id, |state: Option<WashState>, _| {
                        let mut state = state.unwrap_or_else(|| WashState {
                            fade: Fade::hidden(now),
                            held: Rc::default(),
                        });
                        let on = match kind {
                            Kind::Hover => hovered,
                            Kind::Press => hovered && state.held.get(),
                        };
                        let to = if on { 1. } else { 0. };
                        state.fade.aim(to, strength.snap, now);
                        let value = if still { to } else { state.fade.value(now) };
                        let moving = !still && state.fade.moving(now);
                        ((value, moving, state.held.clone()), state)
                    })
                });
            if moving {
                window.request_animation_frame();
            }
            if value > 0.002 {
                let radii = match &radii {
                    Some(radii) => {
                        let rem = window.rem_size();
                        let corner = |length: Option<AbsoluteLength>| {
                            length.map_or(px(0.), |length| length.to_pixels(rem))
                        };
                        Corners {
                            top_left: corner(radii.top_left),
                            top_right: corner(radii.top_right),
                            bottom_right: corner(radii.bottom_right),
                            bottom_left: corner(radii.bottom_left),
                        }
                    }
                    None => Corners::all(cx.theme().radius),
                }
                .clamp_radii_for_quad_size(bounds.size);
                let square = radii == Corners::all(px(0.));
                let look = match kind {
                    Kind::Hover => Look::hover(color, on_top, square, cx),
                    Kind::Press => Look::press(color, cx),
                };
                look.paint(bounds, radii, value * strength.scale, window);
            }

            let view = window.current_view();
            window.on_mouse_event({
                let hitbox = hitbox.clone();
                move |_: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) != hovered {
                        cx.notify(view);
                    }
                }
            });
            if kind == Kind::Press {
                window.on_mouse_event({
                    let (hitbox, held) = (hitbox.clone(), held.clone());
                    move |event: &MouseDownEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble
                            && event.button == MouseButton::Left
                            && hitbox.is_hovered(window)
                        {
                            held.set(true);
                            cx.notify(view);
                        }
                    }
                });
                window.on_mouse_event({
                    let held = held.clone();
                    move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && held.get() {
                            held.set(false);
                            cx.notify(view);
                        }
                    }
                });
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture
                        && held.get()
                        && event.pressed_button != Some(MouseButton::Left)
                    {
                        held.set(false);
                        cx.notify(view);
                    }
                });
            }
        },
    )
    .absolute()
    .inset_0()
}

pub(crate) fn hover_sample(feel: Feel, color: Hsla, radius: Pixels) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let radii = Corners::all(radius).clamp_radii_for_quad_size(bounds.size);
            Look::hover_as(feel, color, false, radius == px(0.), cx)
                .paint(bounds, radii, 1., window);
        },
    )
    .absolute()
    .inset_0()
}

pub(crate) trait Lit: Styled + ParentElement + Sized {
    fn lit(mut self, color: Hsla, _cx: &App) -> Self {
        let radii = self.style().corner_radii.clone();
        self.child(wash(Kind::Hover, color, Some(radii), false, Strength::FULL))
    }
}
impl<E: Styled + ParentElement> Lit for E {}

pub(crate) trait TabLook: Styled + ParentElement + Sized {
    fn tab_look(self, on: bool, cx: &App) -> Self {
        let theme = cx.theme();
        if on {
            self.relative()
                .bg(theme.accent)
                .text_color(theme.foreground)
                .child(tab_mark(cx))
        } else {
            let hover = theme.secondary_hover;
            self.text_color(theme.muted_foreground).lit(hover, cx)
        }
    }
}
impl<E: Styled + ParentElement> TabLook for E {}

pub(crate) const TAB_MARK: f32 = 2.5;

fn tab_mark(cx: &App) -> Div {
    div()
        .absolute()
        .left(crate::render::px(6.))
        .right(crate::render::px(6.))
        .bottom_0()
        .h(crate::render::px(TAB_MARK))
        .rounded_full()
        .bg(cx.theme().primary)
}

pub(crate) fn tab_icon(
    icon: gpui_kit::component::Icon,
    on: bool,
    cx: &App,
) -> gpui_kit::component::Icon {
    if on {
        icon.text_color(cx.theme().primary)
    } else {
        icon
    }
}

pub(crate) trait Sunk: Styled + ParentElement + Sized {
    fn sunk(mut self, color: Hsla, _cx: &App) -> Self {
        let radii = self.style().corner_radii.clone();
        self.child(wash(Kind::Press, color, Some(radii), false, Strength::FULL))
    }
}
impl<E: Styled + ParentElement> Sunk for E {}

pub(crate) trait Grip: Styled + ParentElement + Sized {
    fn grip(mut self, cx: &App) -> Self {
        let radii = self.style().corner_radii.clone();
        let ink = cx.theme().foreground;
        self.child(wash(
            Kind::Hover,
            ink.opacity(0.08),
            Some(radii.clone()),
            false,
            Strength {
                scale: 0.5,
                snap: false,
                instant: true,
            },
        ))
        .child(wash(
            Kind::Press,
            ink.opacity(0.075),
            Some(radii),
            false,
            Strength {
                scale: 0.8,
                snap: true,
                instant: true,
            },
        ))
    }
}
impl<E: Styled + ParentElement> Grip for E {}

pub(crate) fn gloss(button: Button) -> AnyElement {
    gloss_when(true, button)
}

pub(crate) fn gloss_round(button: Button) -> AnyElement {
    gloss_when(true, button.rounded_full())
}

pub(crate) fn gloss_when(enabled: bool, mut button: Button) -> AnyElement {
    match GlossFrame::take(enabled, &mut button) {
        Some(frame) => frame.wrap(button.flex_grow(1.)),
        None => button.into_any_element(),
    }
}

pub(crate) struct GlossFrame {
    outer: StyleRefinement,
    radii: Option<CornersRefinement<AbsoluteLength>>,
}

impl GlossFrame {
    pub(crate) fn take(enabled: bool, button: &mut Button) -> Option<GlossFrame> {
        if !enabled || crate::theme::feel_now() != Feel::Glass {
            return None;
        }
        let inner = button.style();
        let radii = inner
            .corner_radii
            .top_left
            .is_some()
            .then(|| inner.corner_radii.clone());
        let relative = |length: Option<Length>| {
            length.filter(|length| matches!(length, Length::Definite(DefiniteLength::Fraction(_))))
        };
        let outer = StyleRefinement {
            margin: std::mem::take(&mut inner.margin),
            inset: std::mem::take(&mut inner.inset),
            position: inner.position.take(),
            flex_grow: inner.flex_grow.take(),
            flex_shrink: inner.flex_shrink.take().or(Some(0.)),
            flex_basis: inner.flex_basis.take(),
            align_self: inner.align_self.take(),
            visibility: inner.visibility,
            size: SizeRefinement {
                width: relative(inner.size.width),
                height: relative(inner.size.height),
            },
            ..StyleRefinement::default()
        };
        Some(GlossFrame { outer, radii })
    }

    pub(crate) fn wrap(self, child: impl IntoElement) -> AnyElement {
        self.wrap_as(false, child)
    }

    pub(crate) fn wrap_menu(self, child: impl IntoElement) -> AnyElement {
        self.wrap_as(true, child)
    }

    fn wrap_as(self, column: bool, child: impl IntoElement) -> AnyElement {
        let mut frame = div();
        *frame.style() = self.outer;
        frame
            .flex()
            .when(column, |d| d.flex_col())
            .child(child)
            .child(wash(
                Kind::Hover,
                white(1.),
                self.radii.clone(),
                true,
                Strength::FULL,
            ))
            .child(wash(
                Kind::Press,
                white(1.),
                self.radii,
                true,
                Strength::FULL,
            ))
            .into_any_element()
    }
}

pub(crate) fn button(hover: Hsla, active: Hsla, cx: &App) -> (Hsla, Hsla) {
    let theme = cx.theme();
    match crate::theme::feel(cx) {
        Feel::Standard => (hover, active),
        Feel::Glass => (theme.background, theme.background),
        Feel::Crisp => (
            theme.background.blend(theme.foreground.opacity(0.08)),
            theme.background.blend(theme.foreground.opacity(0.16)),
        ),
        Feel::Tint => (
            theme.background.blend(theme.primary.opacity(0.14)),
            theme.background.blend(theme.primary.opacity(0.28)),
        ),
    }
}

pub(crate) fn selected<E: Styled>(mut el: E, color: Hsla, cx: &App) -> E {
    let theme = cx.theme();
    let dark = theme.mode.is_dark();
    let square = el.style().corner_radii.top_left.is_none();
    match crate::theme::feel(cx) {
        Feel::Standard => el.bg(color),
        Feel::Glass if square => el.bg(white(if dark { 0.1 } else { 0.4 })),
        Feel::Glass => {
            let (top, bottom) = if dark { (0.18, 0.1) } else { (0.7, 0.45) };
            el.bg(linear_gradient(
                180.,
                linear_color_stop(white(top), 0.),
                linear_color_stop(white(bottom), 1.),
            ))
            .shadow(ring(dark))
        }
        Feel::Crisp => el.bg(theme.foreground.opacity(0.12)),
        Feel::Tint => el.bg(theme.primary.opacity(0.2)),
    }
}

pub(crate) fn md() -> AbsoluteLength {
    if crate::theme::floating_now() {
        px(crate::theme::FLOAT_RADIUS).into()
    } else {
        rems(0.375).into()
    }
}

pub(crate) fn lg() -> AbsoluteLength {
    if crate::theme::floating_now() {
        px(crate::theme::FLOAT_RADIUS_LG).into()
    } else {
        rems(0.5).into()
    }
}

pub(crate) fn panel_shadow(cx: &App) -> Option<Vec<BoxShadow>> {
    let dark = cx.theme().mode.is_dark();
    (crate::theme::feel(cx) == Feel::Glass).then(|| {
        vec![
            edge(white(if dark { 0.14 } else { 0.6 }), 1., 0., true),
            edge(dark_ink(if dark { 0.3 } else { 0.1 }), 8., 24., false),
        ]
    })
}

pub(crate) fn rim(cx: &App) -> Hsla {
    match crate::theme::feel(cx) {
        Feel::Glass => white(if cx.theme().mode.is_dark() { 0.22 } else { 0.7 }),
        _ => cx.theme().border,
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::button::{Fade, FADE};
    use std::time::{Duration, Instant};

    #[test]
    fn snap_shows_at_once_and_fades_out() {
        let now = Instant::now();
        let mut state = Fade::hidden(now);
        state.aim(1., true, now);
        assert_eq!(state.value(now), 1.);
        let later = now + FADE;
        state.aim(0., true, later);
        assert_eq!(state.value(later), 1.);
        let mid = state.value(later + Duration::from_millis(60));
        assert!(mid > 0. && mid < 1., "{mid}");
        assert_eq!(state.value(later + FADE), 0.);
    }

    #[test]
    fn without_snap_fades_in() {
        let now = Instant::now();
        let mut state = Fade::hidden(now);
        assert!(!state.moving(now));
        state.aim(1., false, now);
        assert!(state.moving(now));
        assert_eq!(state.value(now), 0.);
        let mid = state.value(now + FADE / 2);
        assert!(mid > 0. && mid < 1., "{mid}");
        assert_eq!(state.value(now + FADE), 1.);
        assert!(!state.moving(now + FADE));
    }

    #[test]
    fn a_fade_that_turns_around_starts_where_it_is() {
        let now = Instant::now();
        let mut state = Fade::hidden(now);
        state.aim(1., false, now);
        let midway = now + Duration::from_millis(60);
        let shown = state.value(midway);
        state.aim(0., false, midway);
        assert_eq!(state.value(midway), shown);
        assert!(state.value(midway + FADE / 2) < shown);
        assert_eq!(state.value(midway + FADE), 0.);
    }
}
