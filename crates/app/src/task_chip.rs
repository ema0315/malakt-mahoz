use gpui_kit::base::TestSupportExt;
use gpui_kit::component::text::{
    markdown_ast, InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode,
    MarkdownParseContext, MarkdownPlugin,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    div, px, App, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, Window,
};
use malakt_words::say;

use crate::feel;
use crate::render::app_icon;

const NAME: &str = "task-chip";

const MAX_WIDTH: f32 = 320.;

pub fn extensions() -> MarkdownExtensions {
    MarkdownExtensions::default()
        .parser_revision(2)
        .plugin(crate::ref_chip::RefChip)
        .plugin(crate::path_chip::PathChip)
        .plugin(TaskChip)
        .plugin(crate::artifact_chip::ArtifactChip)
}

pub(crate) fn extensions_in(
    pane: &gpui_kit::WeakEntity<crate::ai_view::AiPane>,
) -> MarkdownExtensions {
    extensions()
        .plugin(crate::agent_id_chip::AgentIdChip { pane: pane.clone() })
        .parser_revision(3)
}

struct TaskChip;

#[derive(Clone)]
enum Linked {
    Task(String),
    Comment(String),
}

pub(crate) fn label(nodes: &[markdown_ast::Node]) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            markdown_ast::Node::Text(text) => out.push_str(&text.value),
            markdown_ast::Node::InlineCode(code) => out.push_str(&code.value),
            other => {
                if let Some(children) = other.children() {
                    out.push_str(&label(children));
                }
            }
        }
    }
    out
}

impl MarkdownPlugin for TaskChip {
    fn name(&self) -> &str {
        NAME
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        _cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Link(link) = node else {
            return None;
        };
        let linked = match malakt_core::commentlink::id_of(&link.url) {
            Some(id) => Linked::Comment(id.to_owned()),
            None => {
                let id = link.url.strip_prefix(malakt_core::tasklink::PREFIX)?;
                if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
                    return None;
                }
                Linked::Task(id.to_owned())
            }
        };
        let written = label(&link.children);
        let written = if !written.trim().is_empty() {
            written
        } else if matches!(linked, Linked::Comment(_)) {
            say!("コメント").to_owned()
        } else {
            say!("タスク").to_owned()
        };
        Some(MarkdownNode::new(NAME, linked).text(written))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let linked = node.data::<Linked>()?;
        let (title, icon, tip) = {
            let store = &crate::db::shared(cx).read(cx).store;
            match linked {
                Linked::Task(id) => (
                    store.task(id).ok()?.title,
                    "list-todo",
                    say!("タスクを開く"),
                ),
                Linked::Comment(id) => {
                    let task = store.comment(id).ok()?.task_id;
                    (
                        store.task(&task).ok()?.title,
                        "message-square",
                        say!("コメントを開く"),
                    )
                }
            }
        };
        let theme = cx.theme();
        let at = node.source_range().map_or(0, |range| range.start);
        let chip = div()
            .id((NAME, at))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .max_w(px(MAX_WIDTH))
            .h(context.line_height())
            .px_1p5()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(app_icon(icon).size_3p5().flex_none())
            .child(div().min_w_0().truncate().child(title));
        let (linked, primary) = (linked.clone(), theme.primary);
        Some(InlineElement::new(
            chip.cursor_pointer()
                .hover(move |s| s.border_color(primary))
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
                })
                .on_click(move |_, window, cx| {
                    let op = match &linked {
                        Linked::Task(id) => crate::MainOp::OpenTask(id.clone()),
                        Linked::Comment(id) => crate::MainOp::OpenComment(id.clone()),
                    };
                    crate::open_in_place(op, window, cx);
                })
                .test_support(),
        ))
    }
}
