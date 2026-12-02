use gpui_kit::base::{input::Copy, Root, RootPlugin, TextSelection};
use gpui_kit::component::text::{SelectionFormat, TextView};
use gpui_kit::{
    div, AnyElement, App, ClipboardItem, Context, ElementId, Empty, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Window,
};

pub(crate) fn markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    copies_source(TextView::markdown(id, text))
}

pub(crate) fn copies_source(view: TextView) -> TextView {
    view.selectable(true)
        .selection_format(SelectionFormat::Source)
}

pub(crate) fn selected(window: &mut Window, cx: &mut App) -> String {
    let text = TextSelection::selected_text(window, cx);
    malakt_core::markdown::copied(text.trim())
}

pub(crate) fn copy_selection(window: &mut Window, cx: &mut App) -> bool {
    let text = selected(window, cx);
    if text.is_empty() {
        return false;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    true
}

pub(crate) fn init(cx: &mut App) {
    Root::register_plugin::<CopyPlugin>(cx, |_, _| CopyPlugin);
}

struct CopyPlugin;

impl Render for CopyPlugin {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl RootPlugin for CopyPlugin {
    fn decorate(
        &self,
        surface: AnyElement,
        _: &Root,
        _: &mut Window,
        _: &mut App,
    ) -> impl IntoElement {
        div()
            .size_full()
            .capture_action(|_: &Copy, window, cx| {
                if window
                    .context_stack()
                    .iter()
                    .any(|context| context.contains("Input"))
                {
                    return;
                }
                if copy_selection(window, cx) {
                    cx.stop_propagation();
                }
            })
            .child(surface)
    }
}
