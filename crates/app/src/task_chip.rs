//! AI の返事の中のタスク。`[題](malakt-mahoz://task/ID)` を、アイコンと今の題のチップにする。
//! 押すと、そのタスクを開く。コメントへのリンク（`malakt-mahoz://comment/ID`）は、所属のタスクの題の
//! チップにし、押すとそのコメントを開く。

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::text::{
    markdown_ast, InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode,
    MarkdownParseContext, MarkdownPlugin,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    div, px, App, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
    WeakEntity, Window,
};

use crate::feel;
use crate::render::app_icon;
use crate::state::MainView;

const NAME: &str = "task-chip";

/// チップの幅の上限。長い題は「…」で切る。
const MAX_WIDTH: f32 = 320.;

/// 返事の Markdown に足す、タスク・issue と PR・アーティファクトのチップ。`main` は開く先の画面
/// （別ウィンドウのチャットと bots のウィンドウにはなく、メインのウィンドウで開く）。
pub fn extensions(main: Option<WeakEntity<MainView>>) -> MarkdownExtensions {
    MarkdownExtensions::default()
        // 読み方はいつも同じなので、描くたびに本文を読み直さない
        .parser_revision(1)
        .plugin(crate::ref_chip::RefChip { main: main.clone() })
        .plugin(TaskChip { main })
        .plugin(crate::artifact_chip::ArtifactChip)
}

struct TaskChip {
    main: Option<WeakEntity<MainView>>,
}

/// リンクが指すもの。
#[derive(Clone)]
enum Linked {
    /// タスクの ID。
    Task(String),
    /// コメントの ID。
    Comment(String),
}

/// リンクの文（bot が書いた題）。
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
            "コメント".to_owned()
        } else {
            "タスク".to_owned()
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
        // 消したタスク・コメントはチップにせず、bot が書いた文のまま出す
        let (title, icon, tip) = {
            let store = &crate::db::shared(cx).read(cx).store;
            match linked {
                Linked::Task(id) => (store.task(id).ok()?.title, "list-todo", "タスクを開く"),
                Linked::Comment(id) => {
                    let task = store.comment(id).ok()?.task_id;
                    (
                        store.task(&task).ok()?.title,
                        "message-square",
                        "コメントを開く",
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
        let (linked, primary, main) = (linked.clone(), theme.primary, self.main.clone());
        Some(InlineElement::new(
            chip.cursor_pointer()
                .hover(move |s| s.border_color(primary))
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip).build(window, cx)
                })
                .on_click(move |_, window, cx| {
                    // 別ウィンドウのチャットと bots のウィンドウでは、メインのウィンドウで開く
                    crate::in_main(
                        main.as_ref(),
                        window,
                        cx,
                        |main, window, cx| match &linked {
                            Linked::Task(id) => main.open_panel(id, window, cx),
                            Linked::Comment(id) => main.open_comment(id, window, cx),
                        },
                    );
                })
                .test_support(),
        ))
    }
}
