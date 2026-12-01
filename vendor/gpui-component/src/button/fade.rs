//! The surface a button shows while hovered and while pressed, faded in and
//! out instead of switched at once.
//!
//! GPUI applies `hover` and `active` styles in a single frame. A button keeps
//! its normal background on its root and paints these surfaces on a layer
//! between that background and its content. The layer asks for frames only
//! while a fade is running, so a still window is not redrawn.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AbsoluteLength, App, Background, Corners, CornersRefinement, DispatchPhase, ElementId,
    HitboxBehavior, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Styled, canvas, px, quad, transparent_black,
};

/// How long a surface takes to fade in or out.
pub const FADE: Duration = Duration::from_millis(180);

/// One surface's strength, from 0 (hidden) to 1 (fully shown), moving
/// toward its target over [`FADE`]. Exported so an app that paints its own
/// hover surfaces can fade them the same way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    from: f32,
    to: f32,
    since: Instant,
}

impl Fade {
    /// A surface that is hidden and not moving.
    pub fn hidden(now: Instant) -> Self {
        Fade {
            from: 0.,
            to: 0.,
            since: now.checked_sub(FADE).unwrap_or(now),
        }
    }

    /// The strength at `now`. Starts fast and settles slowly.
    pub fn value(&self, now: Instant) -> f32 {
        let t = (now.saturating_duration_since(self.since).as_secs_f32() / FADE.as_secs_f32())
            .min(1.);
        let eased = 1. - (1. - t).powi(3);
        self.from + (self.to - self.from) * eased
    }

    /// Whether the strength is still changing at `now`.
    pub fn moving(&self, now: Instant) -> bool {
        self.from != self.to && now.saturating_duration_since(self.since) < FADE
    }

    /// Heads for `to`, starting from the strength shown at `now`, so a fade
    /// that turns around midway does not jump. With `snap`, a surface that
    /// grows stronger jumps there at once and only fades on the way down.
    pub fn aim(&mut self, to: f32, snap: bool, now: Instant) {
        if to == self.to {
            return;
        }
        self.from = if snap && to > self.to {
            to
        } else {
            self.value(now)
        };
        self.to = to;
        self.since = now;
    }
}

/// What a button's fade layer keeps between frames.
struct LayerState {
    hover: Fade,
    press: Fade,
    /// The left button went down on this button and has not come up yet.
    held: Rc<Cell<bool>>,
}

/// The layer that fades a button's hover and press surfaces. It fills the
/// button, so it is placed as the first child of the button's root.
///
/// `hover` and `press` are the backgrounds the button would switch to. A
/// selected, disabled or loading button does not react to the pointer, so it
/// gets no layer.
pub(crate) fn layer(
    hover: Background,
    press: Background,
    radii: CornersRefinement<AbsoluteLength>,
) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx: &mut App| {
            let hovered = hitbox.is_hovered(window);
            let now = Instant::now();
            let still = cx.reduce_motion();
            // Buttons that share an id scope are told apart by where they sit.
            let spot = ((f32::from(bounds.origin.x) as i64 as u64) << 32)
                ^ (f32::from(bounds.origin.y) as i64 as u64 & 0xffff_ffff);
            let id = ElementId::NamedInteger("button-fade".into(), spot);
            let (hover_value, press_value, moving, held) =
                window.with_global_id(id, |id, window| {
                    window.with_element_state(id, |state: Option<LayerState>, _| {
                        let mut state = state.unwrap_or_else(|| LayerState {
                            hover: Fade::hidden(now),
                            press: Fade::hidden(now),
                            held: Rc::default(),
                        });
                        let pressed = hovered && state.held.get();
                        let hover_to = if hovered { 1. } else { 0. };
                        let press_to = if pressed { 1. } else { 0. };
                        state.hover.aim(hover_to, false, now);
                        state.press.aim(press_to, false, now);
                        let values = if still {
                            (hover_to, press_to, false)
                        } else {
                            (
                                state.hover.value(now),
                                state.press.value(now),
                                state.hover.moving(now) || state.press.moving(now),
                            )
                        };
                        let held = state.held.clone();
                        ((values.0, values.1, values.2, held), state)
                    })
                });
            if moving {
                window.request_animation_frame();
            }

            let rem = window.rem_size();
            let corner = |length: Option<AbsoluteLength>| {
                length.map_or(px(0.), |length| length.to_pixels(rem))
            };
            let radii: Corners<Pixels> = Corners {
                top_left: corner(radii.top_left),
                top_right: corner(radii.top_right),
                bottom_right: corner(radii.bottom_right),
                bottom_left: corner(radii.bottom_left),
            }
            .clamp_radii_for_quad_size(bounds.size);
            for (background, value) in [(hover, hover_value), (press, press_value)] {
                if value > 0.002 {
                    window.paint_quad(quad(
                        bounds,
                        radii,
                        background.opacity(value),
                        px(0.),
                        transparent_black(),
                        Default::default(),
                    ));
                }
            }

            // Redraw when the pointer comes in or goes out.
            let view = window.current_view();
            window.on_mouse_event({
                let hitbox = hitbox.clone();
                move |_: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) != hovered {
                        cx.notify(view);
                    }
                }
            });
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
            // Some systems never send the release after a window drag. A move
            // with the button up counts as the release.
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture
                    && held.get()
                    && event.pressed_button != Some(MouseButton::Left)
                {
                    held.set(false);
                    cx.notify(view);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}
