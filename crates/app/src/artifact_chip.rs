//! 文章の中のアーティファクト。`[題](malakt-mahoz://artifact/ID)` と、そのまま書いたリンクを、
//! アイコンと今の題名のチップにする。押すと、アプリ内ブラウザでページを開く。

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::text::{
    markdown_ast, InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode,
    MarkdownParseContext, MarkdownPlugin,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    div, px, App, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, Window,
};

use crate::feel;
use crate::render::app_icon;

const NAME: &str = "artifact-chip";

/// アーティファクトのアイコン。
pub const ICON: &str = "panels-top-left";

/// チップの幅の上限。長い題は「…」で切る。
const MAX_WIDTH: f32 = 320.;

/// 説明やコメントの Markdown に足す、アーティファクトのチップ。
pub fn extensions() -> MarkdownExtensions {
    MarkdownExtensions::default()
        // 読み方はいつも同じなので、描くたびに本文を読み直さない
        .parser_revision(1)
        .plugin(ArtifactChip)
}

pub struct ArtifactChip;

/// リンクが指すアーティファクトの ID。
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
        // そのまま書いたリンクは、リンクの文字ではなく名前を出す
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
        // 消したアーティファクトはチップにせず、書いてある文のまま出す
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
                .on_click(move |_, window, cx| crate::browser::open(&link, window, cx))
                .test_support(),
        ))
    }
}
