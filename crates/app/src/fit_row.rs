use gpui_kit::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd)]
pub enum Tight {
    Full,
    Short,
    Icon,
    Cut,
}

impl Tight {
    pub fn fit(room: Pixels, mut natural: impl FnMut(Tight) -> Pixels) -> Tight {
        [Tight::Full, Tight::Short, Tight::Icon]
            .into_iter()
            .find(|tight| natural(*tight) <= room)
            .unwrap_or(Tight::Cut)
    }
}

type Build = Box<dyn FnMut(Tight, Pixels, &mut App) -> AnyElement>;

pub struct FitRow {
    height: Pixels,
    build: Build,
}

pub fn fit_row(
    height: Pixels,
    build: impl FnMut(Tight, Pixels, &mut App) -> AnyElement + 'static,
) -> FitRow {
    FitRow {
        height,
        build: Box::new(build),
    }
}

impl Element for FitRow {
    type RequestLayoutState = TextStyle;
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, TextStyle) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = self.height.into();
        (window.request_layout(style, [], cx), window.text_style())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        text: &mut TextStyle,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let inherited = TextStyleRefinement {
            color: Some(text.color),
            font_family: Some(text.font_family.clone()),
            font_features: Some(text.font_features.clone()),
            font_fallbacks: text.font_fallbacks.clone(),
            font_size: Some(text.font_size),
            line_height: Some(text.line_height),
            font_weight: Some(text.font_weight),
            font_style: Some(text.font_style),
            ..Default::default()
        };
        window.with_text_style(Some(inherited), |window| {
            let room = bounds.size.width;
            let natural = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
            let mut row = None;
            let tight = Tight::fit(room, |tight| {
                let mut built = (self.build)(tight, room, cx);
                let width = built.layout_as_root(natural, window, cx).width;
                row = Some(built);
                width
            });
            let mut row = match row {
                Some(row) if tight != Tight::Cut => row,
                _ => (self.build)(tight, room, cx),
            };
            let space = size(
                AvailableSpace::Definite(room),
                AvailableSpace::Definite(bounds.size.height),
            );
            row.prepaint_as_root(bounds.origin, space, window, cx);
            Some(row)
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut TextStyle,
        row: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(row) = row {
            row.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Pixels, Tight};

    fn natural(tight: Tight) -> Pixels {
        gpui_kit::px(match tight {
            Tight::Full => 400.,
            Tight::Short => 360.,
            Tight::Icon => 320.,
            Tight::Cut => 0.,
        })
    }

    #[test]
    fn the_row_gets_tighter_only_when_the_looser_one_does_not_fit() {
        for (room, tight) in [
            (400., Tight::Full),
            (399.5, Tight::Short),
            (360., Tight::Short),
            (359.5, Tight::Icon),
            (320., Tight::Icon),
            (319.5, Tight::Cut),
        ] {
            assert_eq!(Tight::fit(gpui_kit::px(room), natural), tight, "{room}");
        }
    }
}
