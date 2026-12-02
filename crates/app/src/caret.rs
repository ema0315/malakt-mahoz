use std::ops::Range;

use gpui_kit::component::input::{InputState, MoveDown, MoveUp, TextareaState};
use gpui_kit::*;

use gpui_kit::base::actions::{SelectDown, SelectUp};

#[derive(Clone)]
enum Field {
    Line(WeakEntity<InputState>),
    Area(WeakEntity<TextareaState>),
}

macro_rules! on_field {
    ($field:expr, $state:ident => $body:expr) => {
        match $field {
            Field::Line(weak) => weak.upgrade().map(|$state| $body),
            Field::Area(weak) => weak.upgrade().map(|$state| $body),
        }
    };
}

impl Field {
    fn alive(&self) -> bool {
        on_field!(self, _state => ()).is_some()
    }

    fn focused(&self, window: &Window, cx: &App) -> bool {
        on_field!(self, state => state.read(cx).focus_handle(cx).is_focused(window))
            .unwrap_or(false)
    }

    fn snapshot(&self, cx: &App) -> Option<Caret> {
        on_field!(self, state => {
            let state = state.read(cx);
            Caret {
                range: state.selected_range(),
                reversed: state.is_selection_reversed(),
                text: state.value(),
            }
        })
    }

    fn select(&self, range: Range<usize>, reversed: bool, cx: &mut App) {
        on_field!(self, state => state.update(cx, |state, cx| {
            state.set_selected_range_with_direction(range, reversed, cx);
            cx.notify();
        }));
    }
}

#[derive(Clone, PartialEq)]
struct Caret {
    range: Range<usize>,
    reversed: bool,
    text: SharedString,
}

impl Caret {
    fn anchor(&self) -> usize {
        if self.reversed {
            self.range.end
        } else {
            self.range.start
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Up,
    Down,
    SelectUp,
    SelectDown,
}

impl Step {
    fn of(action: &dyn Action) -> Option<Self> {
        let any = action.as_any();
        if any.is::<MoveUp>() {
            Some(Step::Up)
        } else if any.is::<MoveDown>() {
            Some(Step::Down)
        } else if any.is::<SelectUp>() {
            Some(Step::SelectUp)
        } else if any.is::<SelectDown>() {
            Some(Step::SelectDown)
        } else {
            None
        }
    }

    fn of_key(key: &Keystroke) -> Option<Self> {
        let m = &key.modifiers;
        if m.control || m.alt || m.platform || m.function {
            return None;
        }
        match (key.key.as_str(), m.shift) {
            ("up", false) => Some(Step::Up),
            ("down", false) => Some(Step::Down),
            ("up", true) => Some(Step::SelectUp),
            ("down", true) => Some(Step::SelectDown),
            _ => None,
        }
    }

    fn target(self, before: &Caret, len: usize) -> (Range<usize>, bool) {
        match self {
            Step::Up => (0..0, false),
            Step::Down => (len..len, false),
            Step::SelectUp => (0..before.anchor(), true),
            Step::SelectDown => (before.anchor()..len, false),
        }
    }
}

#[derive(Default)]
struct Fields {
    all: Vec<Field>,
    pending: Option<(Field, Caret)>,
}

impl Global for Fields {}

pub fn init(cx: &mut App) {
    cx.set_global(Fields::default());
    cx.observe_new(|_: &mut InputState, _, cx: &mut Context<InputState>| {
        add(Field::Line(cx.weak_entity()), cx);
    })
    .detach();
    cx.observe_new(
        |_: &mut TextareaState, _, cx: &mut Context<TextareaState>| {
            add(Field::Area(cx.weak_entity()), cx);
        },
    )
    .detach();
    cx.intercept_keystrokes(|_, window, cx| {
        let focused = cx
            .global::<Fields>()
            .all
            .iter()
            .find(|field| field.focused(window, cx))
            .cloned();
        let pending = focused.and_then(|field| field.snapshot(cx).map(|caret| (field, caret)));
        cx.global_mut::<Fields>().pending = pending;
    })
    .detach();
    cx.observe_keystrokes(|event, window, cx| {
        let Some((field, before)) = cx.global_mut::<Fields>().pending.take() else {
            return;
        };
        let step = match event.action.as_deref() {
            Some(action) => Step::of(action),
            None => Step::of_key(&event.keystroke),
        };
        let Some(step) = step else {
            return;
        };
        if !field.focused(window, cx) || field.snapshot(cx).as_ref() != Some(&before) {
            return;
        }
        let (range, reversed) = step.target(&before, before.text.len());
        field.select(range, reversed, cx);
    })
    .detach();
}

fn add(field: Field, cx: &mut App) {
    if cx.has_global::<Fields>() {
        let fields = cx.global_mut::<Fields>();
        fields.all.retain(Field::alive);
        fields.all.push(field);
    }
}

pub fn cancel(cx: &mut App) {
    if cx.has_global::<Fields>() {
        cx.global_mut::<Fields>().pending = None;
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
    use gpui_kit::{
        div, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled,
        TestAppContext, VisualTestContext, Window,
    };

    struct Fields {
        line: Entity<InputState>,
        area: Entity<TextareaState>,
    }

    impl Render for Fields {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(Input::new(&self.line))
                .child(Textarea::new(&self.area))
        }
    }

    const LINE: &str = "と見当がつかぬ何でも薄暗い";
    const AREA: &str = "ニャーニャ\n々我々を捕えて煮\nもなかったから別段";

    fn open(cx: &mut TestAppContext) -> (Entity<Fields>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            super::init(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let line = cx.new(|cx| {
                let mut s = InputState::new(window, cx);
                s.set_value(LINE, window, cx);
                s
            });
            let area = cx.new(|cx| {
                let mut s = TextareaState::new(window, cx);
                s.set_value(AREA, window, cx);
                s
            });
            Fields { line, area }
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (view, cx)
    }

    fn put_line(view: &Entity<Fields>, at: usize, cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            let line = view.read(cx).line.clone();
            line.update(cx, |s, cx| {
                s.focus(window, cx);
                s.set_selected_range_with_direction(at..at, false, cx);
            });
        });
        cx.run_until_parked();
    }

    fn put_area(view: &Entity<Fields>, at: usize, cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            let area = view.read(cx).area.clone();
            area.update(cx, |s, cx| {
                s.focus(window, cx);
                s.set_selected_range_with_direction(at..at, false, cx);
            });
        });
        cx.run_until_parked();
    }

    fn line(view: &Entity<Fields>, cx: &mut VisualTestContext) -> (std::ops::Range<usize>, bool) {
        cx.update(|_, cx| {
            let s = view.read(cx).line.read(cx);
            (s.selected_range(), s.is_selection_reversed())
        })
    }

    fn area(view: &Entity<Fields>, cx: &mut VisualTestContext) -> (std::ops::Range<usize>, bool) {
        cx.update(|_, cx| {
            let s = view.read(cx).area.read(cx);
            (s.selected_range(), s.is_selection_reversed())
        })
    }

    #[gpui_kit::test]
    fn up_in_a_line_moves_to_the_start(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        put_line(&view, 6, cx);
        cx.simulate_keystrokes("up");
        assert_eq!(line(&view, cx), (0..0, false));
    }

    #[gpui_kit::test]
    fn down_in_a_line_moves_to_the_end(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        put_line(&view, 6, cx);
        cx.simulate_keystrokes("down");
        assert_eq!(line(&view, cx), (LINE.len()..LINE.len(), false));
    }

    #[gpui_kit::test]
    fn shift_up_in_a_line_selects_to_the_start(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        put_line(&view, 6, cx);
        cx.simulate_keystrokes("shift-up");
        assert_eq!(line(&view, cx), (0..6, true));
    }

    #[gpui_kit::test]
    fn shift_down_in_a_line_selects_to_the_end(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        put_line(&view, 6, cx);
        cx.simulate_keystrokes("shift-down");
        assert_eq!(line(&view, cx), (6..LINE.len(), false));
    }

    #[gpui_kit::test]
    fn up_on_the_first_line_of_an_area_moves_to_the_start(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        put_area(&view, 6, cx);
        cx.simulate_keystrokes("up");
        assert_eq!(area(&view, cx), (0..0, false));
    }

    #[gpui_kit::test]
    fn down_on_the_last_line_of_an_area_moves_to_the_end(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let last = AREA.rfind('\n').unwrap() + 4;
        put_area(&view, last, cx);
        cx.simulate_keystrokes("down");
        assert_eq!(area(&view, cx), (AREA.len()..AREA.len(), false));
    }

    #[gpui_kit::test]
    fn down_in_the_middle_of_an_area_moves_one_line(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        put_area(&view, 3, cx);
        cx.simulate_keystrokes("down");
        let (range, _) = area(&view, cx);
        let second = AREA.find('\n').unwrap() + 1..AREA.rfind('\n').unwrap() + 1;
        assert!(second.contains(&range.start), "{range:?}");
        assert!(range.is_empty());
    }

    #[gpui_kit::test]
    fn after_cancel_the_next_key_is_left_to_the_field(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        put_line(&view, 6, cx);
        cx.update(|_, cx| {
            cx.intercept_keystrokes(|_, _, cx| super::cancel(cx))
                .detach();
        });
        cx.simulate_keystrokes("down");
        assert_ne!(line(&view, cx).0, LINE.len()..LINE.len());
    }
}
