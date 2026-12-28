use std::panic::Location;
use std::time::Duration;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

pub const PERIOD: Duration = Duration::from_millis(1600);
pub const BAND: Pixels = px(30.);
pub const REST: f32 = 0.45;
const FPS: f32 = 60.;

pub struct Shimmer {
    text: AnyElement,
    moving: bool,
}

pub fn shimmer(text: impl Into<SharedString>, cx: &App) -> Shimmer {
    let moving = !cx.reduce_motion();
    let theme = cx.theme();
    let color = if moving {
        theme.foreground
    } else {
        theme.muted_foreground
    };
    Shimmer {
        text: div()
            .flex_none()
            .text_color(color)
            .child(text.into())
            .into_any_element(),
        moving,
    }
}

pub fn light(bounds: Bounds<Pixels>) -> TextShimmer {
    TextShimmer {
        period: PERIOD,
        start: bounds.left(),
        span: bounds.size.width,
        band: BAND,
        rest: REST,
        max_fps: Some(FPS),
    }
}

impl Element for Shimmer {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.text.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let shimmer = self.moving.then(|| light(bounds));
        window.with_text_shimmer(shimmer, |window| self.text.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::{light, PERIOD, REST};
    use gpui_kit::{point, px, size, Bounds};

    fn label() -> Bounds<gpui_kit::Pixels> {
        Bounds::new(point(px(100.), px(40.)), size(px(120.), px(20.)))
    }

    #[test]
    fn the_band_starts_off_the_left_edge_and_leaves_past_the_right_edge() {
        let shimmer = light(label());
        for at in [100., 160., 220.] {
            assert_eq!(shimmer.alpha_at(px(at), std::time::Duration::ZERO), REST);
        }
        let late = PERIOD.mul_f32(0.999);
        assert!(shimmer.alpha_at(px(100.), late) == REST);
    }

    #[test]
    fn a_glyph_is_fully_lit_when_the_band_is_on_it_and_rests_when_it_is_away() {
        let shimmer = light(label());
        let middle = PERIOD / 2;
        assert!((shimmer.alpha_at(px(160.), middle) - 1.).abs() < 1e-3);
        assert_eq!(shimmer.alpha_at(px(100.), middle), REST);
        assert_eq!(shimmer.alpha_at(px(220.), middle), REST);
    }

    #[test]
    fn the_band_passes_again_every_period() {
        let shimmer = light(label());
        let once = shimmer.alpha_at(px(140.), PERIOD.mul_f32(0.4));
        let again = shimmer.alpha_at(px(140.), PERIOD + PERIOD.mul_f32(0.4));
        assert!(once > REST);
        assert!((once - again).abs() < 1e-3);
    }
}
