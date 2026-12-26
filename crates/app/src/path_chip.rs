use malakt_words::{mark, say, tell};
use std::path::{Path, PathBuf};

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::text::{
    markdown_ast, InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin,
};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::{
    div, px, App, AppContext, ClipboardItem, InteractiveElement, ParentElement, SharedString,
    Styled, Window,
};
use malakt_core::localpath::{self, Kinds};

use crate::feel;
use crate::press::button;
use crate::render::app_icon;
use crate::scroll::Menus;

pub const NAME: &str = "path-chip";

const MAX_WIDTH: f32 = 480.;

pub const SHOW: &str = mark!("フォルダで表示");
pub const OPEN: &str = mark!("開く");
pub const COPY: &str = mark!("パスをコピー");

#[derive(Clone, Copy)]
pub struct PathOs {
    pub reveal: fn(&Path) -> Result<(), String>,
    pub open: fn(&Path, &mut App),
}

impl gpui_kit::Global for PathOs {}

impl Default for PathOs {
    fn default() -> Self {
        Self {
            reveal: crate::downloads::reveal,
            open: |path, cx| cx.open_with_system(path),
        }
    }
}

pub fn distro(cx: &App) -> Option<String> {
    if let malakt_ai::shell::Shell::Wsl { distro } = crate::term::ai_shell(cx) {
        return Some(distro);
    }
    let terms = cx.try_global::<crate::term::SharedTerms>()?;
    terms
        .0
        .read(cx)
        .profiles()
        .iter()
        .find_map(|profile| profile.id.strip_prefix("wsl:").map(str::to_owned))
}

pub fn kinds(cx: &App) -> Kinds {
    Kinds::on(cfg!(windows), distro(cx).as_deref())
}

fn local(written: &str, cx: &App) -> Option<PathBuf> {
    let home = dirs::home_dir().map(|home| home.display().to_string());
    localpath::local(
        written,
        cfg!(windows),
        distro(cx).as_deref(),
        home.as_deref(),
    )
    .map(PathBuf::from)
}

fn fail(text: String, window: &mut Window, cx: &mut App) {
    crate::artifact_save::tell(Err(text), window, cx);
}

pub fn show(written: &str, window: &mut Window, cx: &mut App) {
    act(written, false, window, cx);
}

pub fn open(written: &str, window: &mut Window, cx: &mut App) {
    act(written, true, window, cx);
}

fn act(written: &str, open_file: bool, window: &mut Window, cx: &mut App) {
    let Some(path) = local(written, cx) else {
        return fail(say!("{written} を開けませんでした", written), window, cx);
    };
    let os = *cx.default_global::<PathOs>();
    let written = written.to_owned();
    let checked = cx.background_spawn({
        let path = path.clone();
        async move { std::fs::metadata(&path).map(|meta| meta.is_dir()) }
    });
    window
        .spawn(cx, async move |cx| {
            let folder = match checked.await {
                Ok(folder) => folder,
                Err(_) => {
                    let missing = say!("{written} が見つかりません", written);
                    let _ = cx.update(|window, cx| fail(missing, window, cx));
                    return;
                }
            };
            if folder || open_file {
                let _ = cx.update(|_, cx| (os.open)(&path, cx));
                return;
            }
            let shown = cx.background_spawn(async move { (os.reveal)(&path) }).await;
            if let Err(error) = shown {
                let _ = cx.update(|window, cx| fail(error, window, cx));
            }
        })
        .detach();
}

pub fn menu(menu: PopupMenu, written: SharedString) -> PopupMenu {
    let (opened, shown) = (written.clone(), written.clone());
    menu.item(
        PopupMenuItem::new(tell(OPEN))
            .icon(app_icon("external-link"))
            .on_click(move |_, window, cx| open(&opened, window, cx)),
    )
    .item(
        PopupMenuItem::new(tell(SHOW))
            .icon(app_icon("folder-open"))
            .on_click(move |_, window, cx| show(&shown, window, cx)),
    )
    .item(
        PopupMenuItem::new(tell(COPY))
            .icon(app_icon("copy"))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(written.to_string()))
            }),
    )
}

pub(crate) struct PathChip;

impl MarkdownPlugin for PathChip {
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
        let path = localpath::of_url(&link.url)?;
        Some(MarkdownNode::new(NAME, path.clone()).text(path))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let written: SharedString = node.data::<String>()?.clone().into();
        let folder = localpath::is_folder(&written);
        let (icon, tip) = if folder {
            ("folder", tell(OPEN))
        } else {
            ("file", tell(SHOW))
        };
        let at = node.source_range().map_or(0, |range| range.start);
        let clicked = written.clone();
        let menu_path = written.clone();
        let chip = div()
            .id(("path-chip-row", at))
            .flex()
            .items_center()
            .h(context.line_height())
            .child(
                div()
                    .min_w_0()
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(feel::gloss(
                        button((NAME, at))
                            .outline()
                            .small()
                            .w_full()
                            .max_w(px(MAX_WIDTH))
                            .icon(app_icon(icon))
                            .label(written)
                            .tooltip(tip)
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                show(&clicked, window, cx)
                            }),
                    )),
            )
            .test_support()
            .right_menu(move |menu_in, _, _| menu(menu_in, menu_path.clone()));
        Some(InlineElement::new(chip))
    }
}
