use std::collections::HashMap;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Editor, Input};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::artifact::{Artifact, Info, Kind, Patch, NEW_TITLE};
use malakt_core::{view, Id};

use crate::feel::{self, Lit};
use crate::fonts::MonoFont;
use crate::press::button;
use crate::render::app_icon;
use crate::scroll::Menus;
use crate::state::{MainView, Modal};

pub(crate) const LIST_WIDTH: f32 = 560.;
pub(crate) const EDIT_WIDTH: f32 = 820.;
const BODY_HEIGHT: f32 = 440.;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactEdit {
    pub opened: Artifact,
    pub kind: Kind,
}

pub fn template(kind: Kind) -> String {
    match kind {
        Kind::Html => format!(
            "<!doctype html>\n<html lang=\"ja\">\n<head>\n<meta charset=\"utf-8\">\n<title>{NEW_TITLE}</title>\n<style>\n  body {{ font-family: system-ui, sans-serif; margin: 2rem; }}\n</style>\n</head>\n<body>\n<h1>{NEW_TITLE}</h1>\n</body>\n</html>\n"
        ),
        Kind::Markdown => format!("# {NEW_TITLE}\n"),
        Kind::Composed => malakt_core::artifact::Composition::default().body(),
    }
}

fn language(kind: Kind) -> &'static str {
    match kind {
        Kind::Html => "html",
        Kind::Markdown => "markdown",
        Kind::Composed => "json",
    }
}

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Html => "HTML",
        Kind::Markdown => "Markdown",
        Kind::Composed => "組み合わせ",
    }
}

fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Html => crate::artifact_chip::ICON,
        Kind::Markdown => "file-text",
        Kind::Composed => "layout-template",
    }
}

impl MainView {
    pub fn open_artifacts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.artifact_edit = None;
        self.modal = Modal::Artifacts;
        self.load_artifacts(cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn load_artifacts(&mut self, cx: &App) {
        let store = &self.db.read(cx).store;
        let listed = store.artifacts().and_then(|list| {
            let mut tasks = HashMap::new();
            for task in list.iter().filter_map(|a| a.task_id.as_ref()) {
                if !tasks.contains_key(task) {
                    tasks.insert(task.clone(), store.task(task)?.title);
                }
            }
            Ok((list, tasks))
        });
        match listed {
            Ok((list, tasks)) => {
                self.artifacts = list;
                self.artifact_tasks = tasks;
            }
            Err(error) => {
                self.error =
                    Some(format!("アーティファクトの一覧を読めませんでした: {error}").into())
            }
        }
    }

    pub fn new_artifact(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Id> {
        let body = template(kind);
        let made = self.write(cx, |s| s.create_artifact(None, NEW_TITLE, kind, &body))?;
        self.load_artifacts(cx);
        self.show_artifact_edit(made.clone(), window, cx);
        self.inputs.artifact_title.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        Some(made.id)
    }

    pub fn edit_artifact(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let artifact = self
            .db
            .read(cx)
            .store
            .artifact(id)
            .map_err(|e| format!("アーティファクトを読めませんでした: {e}"))?;
        self.show_artifact_edit(artifact, window, cx);
        let body = self.inputs.artifact_body.clone();
        body.update(cx, |s, cx| s.focus(window, cx));
        Ok(())
    }

    fn show_artifact_edit(
        &mut self,
        artifact: Artifact,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, body, kind) = (artifact.title.clone(), artifact.body.clone(), artifact.kind);
        self.inputs
            .artifact_title
            .update(cx, |s, cx| s.set_value(title, window, cx));
        self.inputs.artifact_body.update(cx, |s, cx| {
            s.set_highlighter(language(kind), cx);
            s.set_value(body, window, cx);
        });
        self.artifact_edit = Some(ArtifactEdit {
            opened: artifact,
            kind,
        });
        self.modal = Modal::ArtifactEdit;
        self.error = None;
        cx.notify();
    }

    pub fn set_artifact_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let Some(edit) = self.artifact_edit.as_mut() else {
            return;
        };
        edit.kind = kind;
        self.inputs
            .artifact_body
            .update(cx, |s, cx| s.set_highlighter(language(kind), cx));
        cx.notify();
    }

    pub fn save_artifact(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(edit) = self.artifact_edit.clone() else {
            return false;
        };
        let title = self
            .inputs
            .artifact_title
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let body = self.inputs.artifact_body.read(cx).value().to_string();
        let opened = &edit.opened;
        let now = match self.db.read(cx).store.artifact(&opened.id) {
            Ok(now) => now,
            Err(malakt_core::Error::NotFound(_)) => {
                self.error = Some(
                    format!(
                        "アーティファクト「{}」は、ほかの場所で削除されました",
                        opened.title
                    )
                    .into(),
                );
                cx.notify();
                return false;
            }
            Err(error) => {
                self.error = Some(format!("アーティファクトを読めませんでした: {error}").into());
                cx.notify();
                return false;
            }
        };
        let mut patch = Patch::default();
        let mut clashed = Vec::new();
        if !title.is_empty() && title != opened.title {
            if now.title != opened.title {
                clashed.push("題名");
            }
            patch.title = Some(title);
        }
        if edit.kind != opened.kind {
            if now.kind != opened.kind {
                clashed.push("種類");
            }
            patch.kind = Some(edit.kind);
        }
        if body != opened.body {
            if now.body != opened.body {
                clashed.push("中身");
            }
            patch.body = Some(body);
        }
        if !clashed.is_empty() {
            self.error = Some(
                format!(
                    "アーティファクト「{}」の{}が、この画面を開いている間にほかの場所で書き換えられました。「読み直す」で今の中身にできます",
                    now.title,
                    clashed.join("・")
                )
                .into(),
            );
            cx.notify();
            return false;
        }
        if patch.title.is_some() || patch.kind.is_some() || patch.body.is_some() {
            let id = opened.id.clone();
            if self.write(cx, |s| s.update_artifact(&id, &patch)).is_none() {
                return false;
            }
        }
        self.artifact_edit = None;
        self.modal = Modal::Artifacts;
        self.load_artifacts(cx);
        cx.notify();
        true
    }

    pub fn save_artifact_from_title(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.save_artifact(cx);
    }

    pub fn reload_artifact_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.artifact_edit.as_ref().map(|e| e.opened.id.clone()) else {
            return;
        };
        if let Err(error) = self.edit_artifact(&id, window, cx) {
            self.error = Some(error.into());
            cx.notify();
        }
    }

    pub fn close_artifact_edit(&mut self, cx: &mut Context<Self>) {
        self.artifact_edit = None;
        self.modal = Modal::Artifacts;
        self.error = None;
        self.load_artifacts(cx);
        cx.notify();
    }

    pub fn delete_listed_artifact(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_owned();
        if self.write(cx, |s| s.delete_artifact(&id)).is_some() {
            self.load_artifacts(cx);
            cx.notify();
        }
    }

    pub fn download_listed_artifact(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match crate::artifact_save::read(id, cx) {
            Ok(artifact) => self.download_artifact(artifact, window, cx),
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
            }
        }
    }

    pub fn download_edited_artifact(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.artifact_edit.as_ref() else {
            return;
        };
        let title = self
            .inputs
            .artifact_title
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let artifact = Artifact {
            title: if title.is_empty() {
                edit.opened.title.clone()
            } else {
                title
            },
            kind: edit.kind,
            body: self.inputs.artifact_body.read(cx).value().to_string(),
            ..edit.opened.clone()
        };
        self.download_artifact(artifact, window, cx);
    }

    fn download_artifact(
        &mut self,
        artifact: Artifact,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        crate::artifact_save::download(artifact, window, cx, move |result, _, cx| {
            let shown = view.update(cx, |this, cx| {
                match result {
                    Ok(path) => {
                        this.error = None;
                        this.show_notice(crate::artifact_save::saved_note(&path).into());
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
            if let Err(e) = shown {
                eprintln!("アーティファクトを保存した画面が閉じられました: {e}");
            }
        });
    }

    pub fn open_listed_artifact(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = Modal::None;
        cx.notify();
        let url = malakt_core::artifact::url(id);
        window.defer(cx, move |window, cx| crate::browser::open(&url, window, cx));
    }

    pub(crate) fn artifacts_dialog(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let now = malakt_core::now_ms();
        let view = cx.entity().downgrade();
        let add = button("artifact-new")
            .icon(app_icon("plus"))
            .ghost()
            .small()
            .tooltip("アーティファクトを作る")
            .pop_menu(move |mut menu, _, _| {
                for kind in Kind::ALL {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(kind_label(kind))
                            .icon(app_icon(kind_icon(kind)))
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.new_artifact(kind, window, cx);
                                });
                            }),
                    );
                }
                menu
            });
        let mut list = col().gap_1();
        for (ix, artifact) in self.artifacts.iter().enumerate() {
            list = list.child(self.artifact_row(ix, artifact, now, &theme, cx));
        }
        col()
            .gap_3()
            .min_h_0()
            .child(row().justify_end().child(add))
            .when(self.artifacts.is_empty(), |d| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("アーティファクトはまだありません。"),
                )
            })
            .child(
                div()
                    .id("artifacts-scroll")
                    .flex_1()
                    .min_h_0()
                    .max_h(px(460.))
                    .overflow_y_scrollbar()
                    .child(list),
            )
            .when_some(self.error.clone(), |d, error| {
                d.child(div().text_sm().text_color(theme.danger).child(error))
            })
    }

    fn artifact_row(
        &self,
        ix: usize,
        artifact: &Info,
        now: i64,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut meta = vec![kind_label(artifact.kind).to_owned()];
        if let Some(task) = artifact
            .task_id
            .as_ref()
            .and_then(|t| self.artifact_tasks.get(t))
        {
            meta.push(task.clone());
        }
        meta.push(view::format_relative(artifact.updated_at, now));
        let (open, edit, save, delete) = (
            artifact.id.clone(),
            artifact.id.clone(),
            artifact.id.clone(),
            artifact.id.clone(),
        );
        let menu_view = cx.entity().downgrade();
        let menu_id = artifact.id.clone();
        let group: SharedString = format!("artifact-row-{ix}").into();
        row()
            .id(("artifact-row", ix))
            .group(group.clone())
            .gap_2()
            .items_center()
            .p_2()
            .rounded(feel::md())
            .cursor_pointer()
            .lit(theme.secondary_hover, cx)
            .child(
                app_icon(kind_icon(artifact.kind))
                    .small()
                    .flex_none()
                    .text_color(theme.muted_foreground),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().text_sm().truncate().child(artifact.title.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(meta.join(" · ")),
                    ),
            )
            .child(
                row()
                    .flex_none()
                    .gap_0p5()
                    .invisible()
                    .group_hover(group, |s| s.visible())
                    .child(feel::gloss(
                        button(("artifact-edit", ix))
                            .icon(app_icon("pencil"))
                            .ghost()
                            .xsmall()
                            .tooltip("編集")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                if let Err(error) = this.edit_artifact(&edit, window, cx) {
                                    this.error = Some(error.into());
                                    cx.notify();
                                }
                            })),
                    ))
                    .child(feel::gloss(
                        button(("artifact-download", ix))
                            .icon(app_icon(crate::artifact_save::ICON))
                            .ghost()
                            .xsmall()
                            .tooltip(crate::artifact_save::LABEL)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.download_listed_artifact(&save, window, cx)
                            })),
                    ))
                    .child(feel::gloss(
                        button(("artifact-delete", ix))
                            .icon(app_icon("trash"))
                            .ghost()
                            .xsmall()
                            .tooltip("削除")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.delete_listed_artifact(&delete, cx)
                            })),
                    )),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_listed_artifact(&open, window, cx)
            }))
            .test_support()
            .right_menu(move |menu, _, _| row_menu(menu, &menu_view, &menu_id))
            .into_any_element()
    }

    pub(crate) fn artifact_editor(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let Some(edit) = self.artifact_edit.clone() else {
            return div();
        };
        let mut kinds = row().gap_1().flex_none();
        for (ix, kind) in Kind::ALL.into_iter().enumerate() {
            kinds =
                kinds.child(
                    crate::render::chip(
                        ("artifact-kind", ix),
                        kind_label(kind),
                        edit.kind == kind,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_artifact_kind(kind, cx)
                    }))
                    .test_support(),
                );
        }
        let id = edit.opened.id.clone();
        col()
            .gap_3()
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.inputs.artifact_title)
                                .id("artifact-title")
                                .aria_label("題名"),
                        ),
                    )
                    .child(kinds),
            )
            .child(
                div()
                    .id("artifact-body")
                    .h(px(BODY_HEIGHT) * crate::UI_SCALE)
                    .rounded(feel::md())
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .mono_font(cx)
                    .text_sm()
                    .child(Editor::new(&self.inputs.artifact_body).size_full())
                    .test_support(),
            )
            .when_some(self.error.clone(), |d, error| {
                d.child(div().text_sm().text_color(theme.danger).child(error))
            })
            .child(
                row()
                    .gap_2()
                    .child(feel::gloss(
                        button("artifact-open")
                            .icon(app_icon("external-link"))
                            .label("保存して開く")
                            .ghost()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.save_artifact(cx) {
                                    this.open_listed_artifact(&id, window, cx)
                                }
                            })),
                    ))
                    .child(feel::gloss(
                        button("artifact-download")
                            .icon(app_icon(crate::artifact_save::ICON))
                            .ghost()
                            .tooltip(crate::artifact_save::LABEL)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.download_edited_artifact(window, cx)
                            })),
                    ))
                    .child(div().flex_1())
                    .when(self.error.is_some(), |d| {
                        d.child(feel::gloss(
                            button("artifact-reload")
                                .label("読み直す")
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reload_artifact_edit(window, cx)
                                })),
                        ))
                    })
                    .child(feel::gloss(
                        button("artifact-cancel")
                            .label("キャンセル")
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.close_artifact_edit(cx))),
                    ))
                    .child(feel::gloss(
                        button("artifact-save")
                            .label("保存")
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_artifact(cx);
                            })),
                    )),
            )
    }
}

fn row_menu(menu: PopupMenu, view: &WeakEntity<MainView>, id: &str) -> PopupMenu {
    let item = |label: &'static str,
                icon: &'static str,
                act: fn(&mut MainView, &str, &mut Window, &mut Context<MainView>)| {
        let (view, id) = (view.clone(), id.to_owned());
        PopupMenuItem::new(label)
            .icon(app_icon(icon))
            .on_click(move |_, window, cx| {
                if let Err(e) = view.update(cx, |this, cx| act(this, &id, window, cx)) {
                    eprintln!("アーティファクトの一覧が閉じられました: {e}");
                }
            })
    };
    menu.item(item("開く", "external-link", |this, id, window, cx| {
        this.open_listed_artifact(id, window, cx)
    }))
    .item(item("編集", "pencil", |this, id, window, cx| {
        if let Err(error) = this.edit_artifact(id, window, cx) {
            this.error = Some(error.into());
            cx.notify();
        }
    }))
    .item(item(
        crate::artifact_save::LABEL,
        crate::artifact_save::ICON,
        |this, id, window, cx| this.download_listed_artifact(id, window, cx),
    ))
    .separator()
    .item(item("削除", "trash", |this, id, _, cx| {
        this.delete_listed_artifact(id, cx)
    }))
}

fn row() -> Div {
    div().flex().flex_row()
}

fn col() -> Div {
    div().flex().flex_col()
}

#[cfg(test)]
mod tests {
    use super::{language, Kind};

    #[test]
    fn the_editor_colors_each_kind_of_artifact_in_its_own_language() {
        assert_eq!(
            [Kind::Html, Kind::Markdown, Kind::Composed].map(language),
            ["html", "markdown", "json"]
        );
    }
}
