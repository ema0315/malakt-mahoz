use gpui_kit::base::input::InlineTokenContext;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::text::{
    markdown_ast, InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode,
    MarkdownParseContext, MarkdownPlugin,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, AnyElement, App, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
};
use malakt_core::bots::AiBot;

const GAP: Pixels = gpui_kit::px(4.);

pub fn token(
    token: &InlineTokenContext,
    bots: &[AiBot],
    main: Option<&str>,
    cx: &App,
) -> AnyElement {
    let at = token.range().start;
    let id = token.token().id().clone();
    let bot = id
        .strip_prefix("bot/")
        .and_then(|id| bots.iter().find(|b| b.id == id));
    let starred = bot.is_some_and(|b| Some(b.id.as_str()) == main);
    let size = token.line_height() - GAP;
    let face = match bot {
        Some(bot) => crate::bot_look::face(("mention-token-look", at), bot, size, false, cx),
        None => crate::render::avatar(token.token().label(), cx)
            .size(size)
            .into_any_element(),
    };
    chip(
        ("mention-token", at),
        face,
        token.token().text().clone(),
        starred,
        token.is_selected(),
        (token.line_height(), Some(token.available_width())),
        cx,
    )
}

pub fn chip(
    id: impl Into<gpui_kit::ElementId>,
    face: AnyElement,
    text: impl Into<gpui_kit::SharedString>,
    starred: bool,
    selected: bool,
    (height, width): (Pixels, Option<Pixels>),
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .h(height)
        .when_some(width, |d, width| d.max_w(width))
        .pl(GAP / 2.)
        .pr_1p5()
        .rounded_full()
        .overflow_hidden()
        .bg(if selected {
            theme.selection
        } else {
            theme.primary.opacity(0.14)
        })
        .text_color(theme.foreground)
        .child(div().flex_none().child(face))
        .child(div().min_w_0().truncate().child(text.into()))
        .when(starred, |d| {
            d.child(div().flex_none().child(crate::bot_look::main_star()))
        })
        .test_support()
        .into_any_element()
}

const NAME: &str = "mention-chip";

pub fn extensions() -> MarkdownExtensions {
    crate::artifact_chip::extensions().plugin(MentionChip)
}

struct MentionChip;

struct Mentioned(String);

impl MarkdownPlugin for MentionChip {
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
        let who = link.url.strip_prefix(malakt_core::mention::PREFIX)?;
        let written = crate::task_chip::label(&link.children);
        Some(
            MarkdownNode::new(NAME, Mentioned(who.to_owned()))
                .text(written.clone())
                .markdown(written),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let Mentioned(who) = node.data::<Mentioned>()?;
        let at = node.source_range().map_or(0, |range| range.start);
        let written = node.as_text().to_owned();
        let size = context.line_height() - GAP;
        let (face, starred) = match who.strip_prefix("bot/") {
            Some(id) => {
                let db = crate::db::shared(cx).read(cx);
                let bot = db.store.ai_bot(id).ok()?;
                let starred = db.store.main_ai_bot().is_ok_and(|main| main.id == bot.id);
                (
                    crate::bot_look::face(("mention-chip-look", at), &bot, size, false, cx),
                    starred,
                )
            }
            None => (
                crate::render::avatar(written.trim_start_matches('@'), cx)
                    .size(size)
                    .into_any_element(),
                false,
            ),
        };
        Some(InlineElement::new(chip(
            (NAME, at),
            face,
            written,
            starred,
            false,
            (context.line_height(), None),
            cx,
        )))
    }
}
