use gpui_kit::base::TestSupportExt;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::text::{
    markdown_ast, InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode,
    MarkdownParseContext, MarkdownPlugin,
};
use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::{
    div, px, App, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, Window,
};

use crate::feel;
use crate::render::app_icon;
use crate::scroll::Menus;

const NAME: &str = "artifact-chip";

pub const ICON: &str = "panels-top-left";

const MAX_WIDTH: f32 = 320.;

pub fn extensions() -> MarkdownExtensions {
    MarkdownExtensions::default()
        .parser_revision(1)
        .plugin(ArtifactChip)
}

pub struct ArtifactChip;

struct Linked(String);

impl MarkdownPlugin for ArtifactChip {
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
        let id = malakt_core::artifact::id_of(&link.url)?;
        let written = crate::task_chip::label(&link.children);
        let written = if written.trim().is_empty() || written.trim() == link.url {
            malakt_core::artifact::NEW_TITLE.to_owned()
        } else {
            written
        };
        Some(MarkdownNode::new(NAME, Linked(id.to_owned())).text(written))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let Linked(id) = node.data::<Linked>()?;
        let title = crate::db::shared(cx)
            .read(cx)
            .store
            .artifact_title(id)
            .ok()??;
        let theme = cx.theme();
        let at = node.source_range().map_or(0, |range| range.start);
        let (link, primary) = (malakt_core::artifact::url(id), theme.primary);
        Some(InlineElement::new(
            div()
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
                .child(app_icon(ICON).size_3p5().flex_none())
                .child(div().min_w_0().truncate().child(title))
                .cursor_pointer()
                .hover(move |s| s.border_color(primary))
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("アーティファクトを開く")
                        .build(window, cx)
                })
                .on_click({
                    let link = link.clone();
                    move |_, window, cx| crate::browser::open(&link, window, cx)
                })
                .test_support()
                .right_menu({
                    let id = id.clone();
                    move |menu, _, _| chip_menu(menu, &link, &id)
                }),
        ))
    }
}

fn chip_menu(menu: PopupMenu, link: &str, id: &str) -> PopupMenu {
    let (link, id) = (link.to_owned(), id.to_owned());
    menu.item(
        PopupMenuItem::new("開く")
            .icon(app_icon("external-link"))
            .on_click(move |_, window, cx| crate::browser::open(&link, window, cx)),
    )
    .item(
        PopupMenuItem::new(crate::artifact_save::LABEL)
            .icon(app_icon(crate::artifact_save::ICON))
            .on_click(move |_, window, cx| download(&id, window, cx)),
    )
}

fn download(id: &str, window: &mut Window, cx: &mut App) {
    let artifact = match crate::artifact_save::read(id, cx) {
        Ok(artifact) => artifact,
        Err(error) => return window.push_notification(Notification::error(error), cx),
    };
    crate::artifact_save::download(artifact, window, cx, |result, window, cx| {
        let note = match result {
            Ok(path) => Notification::success(crate::artifact_save::saved_note(&path)),
            Err(error) => Notification::error(error),
        };
        window.push_notification(note, cx)
    });
}
