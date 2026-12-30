use gpui_kit::base::TestTextExt;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::render::{avatar, row};

#[derive(Debug, Clone, Copy, PartialEq)]
struct Fit {
    shown: usize,
    lines: usize,
    first_room: f32,
}

fn lines_of(widths: &[f32], room: f32, gap: f32) -> usize {
    let (mut lines, mut used) = (0, 0.);
    for width in widths {
        let width = width.min(room);
        if lines == 0 || used + gap + width > room + SLACK {
            lines += 1;
            used = width;
        } else {
            used += gap + width;
        }
    }
    lines
}

const SLACK: f32 = 0.5;

fn fit(
    widths: &[f32],
    room: f32,
    gap: f32,
    max_lines: usize,
    face: f32,
    more: impl Fn(usize) -> f32,
) -> Fit {
    let lines = lines_of(widths, room, gap);
    if lines <= max_lines {
        return Fit {
            shown: widths.len(),
            lines,
            first_room: room,
        };
    }
    for shown in (1..widths.len()).rev() {
        let mut with_more = widths[..shown].to_vec();
        with_more.push(more(widths.len() - shown));
        let lines = lines_of(&with_more, room, gap);
        if lines <= max_lines {
            return Fit {
                shown,
                lines,
                first_room: room,
            };
        }
    }
    let first_room = (room - gap - more(widths.len() - 1)).max(0.);
    Fit {
        shown: usize::from(first_room >= face),
        lines: 1,
        first_room,
    }
}

#[derive(Clone)]
pub struct Measure {
    names: Vec<SharedString>,
    max_lines: usize,
    style: TextStyle,
}

impl Measure {
    fn text(&self, text: SharedString, window: &mut Window) -> f32 {
        let size = self.style.font_size.to_pixels(window.rem_size());
        let run = self.style.to_run(text.len());
        f32::from(
            window
                .text_system()
                .shape_line(text, size, &[run], None)
                .width,
        )
    }

    fn widths(&self, window: &mut Window) -> Vec<f32> {
        let face = face(window) + f32::from(window.rem_size()) * 0.375;
        self.names
            .iter()
            .map(|name| face + self.text(name.clone(), window))
            .collect()
    }

    fn fit(&self, room: f32, window: &mut Window) -> Fit {
        let widths = self.widths(window);
        let more: Vec<f32> = (0..=self.names.len())
            .map(|rest| self.text(format!("+{rest}").into(), window))
            .collect();
        let gap = f32::from(window.rem_size()) * 0.625;
        fit(&widths, room, gap, self.max_lines, face(window), |rest| {
            more[rest]
        })
    }
}

fn face(window: &Window) -> f32 {
    f32::from(window.rem_size()) * 1.5
}

pub struct PeopleFit {
    names: Vec<SharedString>,
    max_lines: usize,
}

pub fn people_fit(names: Vec<SharedString>, max_lines: usize) -> PeopleFit {
    PeopleFit { names, max_lines }
}

impl Element for PeopleFit {
    type RequestLayoutState = Option<Measure>;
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
        _: &mut App,
    ) -> (LayoutId, Option<Measure>) {
        let measure = Measure {
            names: self.names.clone(),
            max_lines: self.max_lines,
            style: window.text_style(),
        };
        let sizing = measure.clone();
        let layout =
            window.request_measured_layout(Style::default(), move |known, available, window, _| {
                let widths = sizing.widths(window);
                let rem = f32::from(window.rem_size());
                let gap = rem * 0.625;
                let natural =
                    widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
                let width = known.width.map(f32::from).unwrap_or(match available.width {
                    AvailableSpace::Definite(room) => natural.min(f32::from(room)),
                    AvailableSpace::MinContent => 0.,
                    AvailableSpace::MaxContent => natural,
                });
                let lines = sizing.fit(width, window).lines.max(1) as f32;
                size(px(width), px(rem * 1.5 * lines + rem * 0.25 * (lines - 1.)))
            });
        (layout, Some(measure))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        measure: &mut Option<Measure>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let measure = measure.take()?;
        let fit = measure.fit(f32::from(bounds.size.width), window);
        let rest = measure.names.len() - fit.shown;
        let mut cell = row()
            .w(bounds.size.width + px(SLACK))
            .flex_wrap()
            .gap_x_2p5()
            .gap_y_1();
        for (at, name) in measure.names.iter().take(fit.shown).enumerate() {
            cell = cell.child(
                row()
                    .id(("assignee-name", at))
                    .min_w_0()
                    .when(at == 0, |d| d.max_w(px(fit.first_room)))
                    .gap_1p5()
                    .child(avatar(name, cx))
                    .child(div().min_w_0().truncate().child(name.clone()))
                    .test_support(),
            );
        }
        if rest > 0 {
            let all = measure
                .names
                .iter()
                .map(|name| name.as_ref())
                .collect::<Vec<_>>()
                .join("\n");
            let all: SharedString = all.into();
            cell = cell.child(
                row()
                    .id("assignee-more")
                    .flex_none()
                    .h_6()
                    .items_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("+{rest}"))
                    .tooltip(move |window, cx| {
                        let all = all.clone();
                        Tooltip::element(move |_, _| {
                            div().child(all.clone()).test_text(all.clone())
                        })
                        .build(window, cx)
                    })
                    .test_support(),
            );
        }
        let mut cell = cell.into_any_element();
        let space = size(
            AvailableSpace::Definite(bounds.size.width),
            AvailableSpace::MinContent,
        );
        cell.prepaint_as_root(bounds.origin, space, window, cx);
        Some(cell)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Option<Measure>,
        cell: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(cell) = cell {
            cell.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fit, Fit};

    fn shown(widths: &[f32], room: f32, max_lines: usize) -> Fit {
        fit(widths, room, 10., max_lines, 24., |_| 20.)
    }

    #[test]
    fn everyone_is_shown_while_the_lines_hold_them() {
        for (room, count) in [(130., 3), (129., 2)] {
            assert_eq!(shown(&[40., 30., 40.], room, 1).shown, count, "{room}");
        }
        assert_eq!(shown(&[40., 30., 40.], 80., 2).shown, 3);
    }

    #[test]
    fn the_rest_are_counted_beside_the_names_that_fit() {
        for (room, count) in [(110., 2), (109., 1)] {
            assert_eq!(shown(&[40., 30., 90.], room, 1).shown, count, "{room}");
        }
    }

    #[test]
    fn only_the_count_is_shown_when_no_face_fits_beside_it() {
        for (room, count) in [(54., 1), (53., 0)] {
            assert_eq!(shown(&[200., 200.], room, 1).shown, count, "{room}");
        }
    }

    #[test]
    fn a_first_name_wider_than_the_line_leaves_room_for_the_count() {
        assert_eq!(
            shown(&[200., 200.], 100., 1),
            Fit {
                shown: 1,
                lines: 1,
                first_room: 70.
            }
        );
    }
}
