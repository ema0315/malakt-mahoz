use gpui_kit::base::TestSupportExt;
use gpui_kit::component::text::{
    markdown_ast, InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin,
};
use gpui_kit::component::Sizable;
use gpui_kit::{
    div, px, App, InteractiveElement, ParentElement, SharedString, Styled, WeakEntity, Window,
};
use malakt_core::issueref;
use malakt_words::say;

use crate::ai_view::AiPane;
use crate::feel;
use crate::press::button;
use crate::render::app_icon;
use crate::scroll::Menus;

pub(crate) const NAME: &str = "agent-id-chip";

const MAX_WIDTH: f32 = 320.;

pub(crate) struct AgentIdChip {
    pub pane: WeakEntity<AiPane>,
}

impl MarkdownPlugin for AgentIdChip {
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
        let id = link.url.strip_prefix(issueref::AGENT)?;
        if !malakt_ai::agent::is_session(id) {
            return None;
        }
        let written = crate::task_chip::label(&link.children);
        Some(MarkdownNode::new(NAME, id.to_owned()).text(written))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let id = node.data::<String>()?;
        let pane = self.pane.upgrade()?;
        let run = pane
            .read(cx)
            .session()
            .read(cx)
            .agent_runs()
            .into_iter()
            .find(|run| &run.id == id)?;
        let (cli, command) = crate::agent_chip::resume_command(&run, cx)?;
        let tip: SharedString = say!("{service} で続ける", service = cli.label()).into();
        let written: SharedString = node.as_text().to_owned().into();
        let at = node.source_range().map_or(0, |range| range.start);
        let weak = self.pane.clone();
        let chip = div()
            .id(("agent-id-chip-row", at))
            .flex()
            .items_center()
            .h(context.line_height())
            .child(feel::gloss(
                button((NAME, at))
                    .outline()
                    .small()
                    .max_w(px(MAX_WIDTH))
                    .icon(app_icon("terminal"))
                    .label(written)
                    .tooltip(tip)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        crate::agent_chip::continue_run(&run, Some(&weak), window, cx)
                    }),
            ))
            .test_support()
            .right_menu(move |menu, _, _| crate::agent_chip::copy_menu(menu, command.clone()));
        Some(InlineElement::new(chip))
    }
}
