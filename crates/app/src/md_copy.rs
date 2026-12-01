//! 画面の Markdown を選んでコピーすると、見た目の文字ではなく、選んだ所の元の書き方
//! （`## 見出し`、`**太字**`、`- 箇条書き`、`[文](URL)`）がクリップボードに入る。
//!
//! Markdown を出す所（タスクの説明・コメント・ピン留め・プラグインの項目・入力欄のプレビュー・
//! bot の発言と返事）は、どれも [`markdown`] か [`copies_source`] で作る。描く文は元の本文に
//! 手を入れてある（改行の前の空白、URL を囲む `<…>`、issue と PR のチップ）ので、コピーするときに
//! [`malakt_core::markdown::copied`] で元の本文の書き方に戻す。
//!
//! コピーの入り口（Ctrl+C・⌘C、bot の会話の Ctrl+C、タスクの画面の Ctrl+C、右クリックの
//! 「選択をコピー」）は、どれも [`selected`] を使う。Ctrl+C・⌘C は、どのウィンドウでもいちばん外の入れ物（[`init`]）で受ける。

use gpui_kit::base::{input::Copy, Root, RootPlugin, TextSelection};
use gpui_kit::component::text::{SelectionFormat, TextView};
use gpui_kit::{
    div, AnyElement, App, ClipboardItem, Context, ElementId, Empty, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Window,
};

/// 選べる Markdown。コピーすると、選んだ所が元の書き方になる。
pub(crate) fn markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    copies_source(TextView::markdown(id, text))
}

/// Markdown の表示を、選べて、選んだ所を元の書き方でコピーするものにする。
pub(crate) fn copies_source(view: TextView) -> TextView {
    view.selectable(true)
        .selection_format(SelectionFormat::Source)
}

/// ウィンドウの中で選んでいる文。Markdown は元の本文の書き方にする。選んでいなければ空。
pub(crate) fn selected(window: &mut Window, cx: &mut App) -> String {
    let text = TextSelection::selected_text(window, cx);
    malakt_core::markdown::copied(text.trim())
}

/// 選んでいる文をクリップボードに写す。選んでいなければ何もせず `false`。
pub(crate) fn copy_selection(window: &mut Window, cx: &mut App) -> bool {
    let text = selected(window, cx);
    if text.is_empty() {
        return false;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    true
}

/// すべてのウィンドウの Ctrl+C・⌘C で、選んでいる文を [`selected`] の形でコピーする。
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
        // 外側で先に受ける（中の Markdown の表示やウィンドウは、見た目の文字か描く文をコピーするため）
        div()
            .size_full()
            .capture_action(|_: &Copy, window, cx| {
                // 入力欄の中のコピーは入力欄に任せる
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
