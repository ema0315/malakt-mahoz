use malakt_words::say;
use std::time::Duration;

use gpui_kit::base::text::{set_source_rewrite, CodeBlock};
use gpui_kit::base::{input::Copy, Root, RootPlugin, TestSupportExt, TestTextExt, TextSelection};
use gpui_kit::component::text::{SelectionFormat, TextView};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    div, px, AnyElement, AnyView, App, ClipboardItem, Context, ElementId, Empty, Entity,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Window,
};

const COPIED_FOR: Duration = Duration::from_millis(1200);

pub(crate) fn markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    copies_source(TextView::markdown(id, text))
}

pub(crate) fn copies_source(view: TextView) -> TextView {
    view.selectable(true)
        .selection_format(SelectionFormat::SourceAcrossStyles)
        .code_block_actions(code_actions)
        .link_tooltip(link_tip)
}

const LINK_TIP_WIDTH: f32 = 480.;
const LINK_TIP_LINES: usize = 4;

fn link_tip(url: &SharedString, window: &mut Window, cx: &mut App) -> AnyView {
    let shown = SharedString::from(malakt_core::weblink::readable(url));
    Tooltip::element(move |_, _| {
        div()
            .id("link-tip")
            .max_w(px(LINK_TIP_WIDTH))
            .line_clamp(LINK_TIP_LINES)
            .text_ellipsis()
            .test_support()
            .child(div().child(shown.clone()).test_text(shown.clone()))
    })
    .build(window, cx)
}

fn code_actions(block: &CodeBlock, window: &mut Window, cx: &mut App) -> AnyElement {
    let at = block.span.map_or(0, |span| span.start);
    let copied = window.use_keyed_state(("code-copied", at), cx, |_, _| false);
    let shown = *copied.read(cx);
    let code = block.code();
    let lang = block.lang().filter(|lang| !lang.is_empty());
    let theme = cx.theme();
    let (muted, sans) = (theme.muted_foreground, theme.font_family.clone());
    div()
        .w_full()
        .h_full()
        .flex()
        .items_center()
        .justify_between()
        .pl(px(16.))
        .pr(px(6.))
        .child(div().children(lang.map(|lang| {
            div()
                .id("code-lang")
                .font_family(sans)
                .text_xs()
                .text_color(muted)
                .test_support()
                .child(lang)
        })))
        .child(crate::feel::gloss(
            crate::ai_view::icon_button(
                "code-copy",
                if shown { "check" } else { "copy" },
                say!("コピー"),
            )
            .map_button(|button| {
                button.accessibility_label(if shown {
                    say!("コピーしました")
                } else {
                    say!("コピー")
                })
            })
            .size(px(24.))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                copy_code(code.clone(), copied.clone(), cx);
            }),
        ))
        .into_any_element()
}

fn copy_code(code: SharedString, copied: Entity<bool>, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
    copied.update(cx, |shown, cx| {
        *shown = true;
        cx.notify();
    });
    let copied = copied.downgrade();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(COPIED_FOR).await;
        let _ = copied.update(cx, |shown, cx| {
            *shown = false;
            cx.notify();
        });
    })
    .detach();
}

pub(crate) fn selected(window: &mut Window, cx: &mut App) -> String {
    trimmed(&TextSelection::selected_text(window, cx)).to_owned()
}

fn trimmed(text: &str) -> &str {
    if text.trim().is_empty() {
        return "";
    }
    text.trim_start_matches(['\r', '\n']).trim_end()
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
    set_source_rewrite(malakt_core::markdown::copied);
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

#[cfg(test)]
mod tests {
    use super::trimmed;

    #[test]
    fn a_copy_keeps_the_indent_and_drops_the_outer_line_breaks_and_the_trailing_space() {
        assert_eq!(trimmed("\n  q7xk2mvp \r\n"), "  q7xk2mvp");
    }

    #[test]
    fn a_selection_of_only_blanks_copies_nothing() {
        assert_eq!(trimmed(" \n "), "");
    }
}
