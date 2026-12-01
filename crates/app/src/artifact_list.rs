//! アーティファクトの一覧と、手で作る・直す画面。
//!
//! 一覧は左のメニューの「アーティファクト」で開く。行を押すとアプリ内ブラウザで開き、
//! 鉛筆で題名・種類・中身を直し、ごみ箱で削除する（`Ctrl/⌘ + Z` で戻せる）。
//! 「＋」で HTML か Markdown を選ぶと、最初の題名ですぐに作り、そのまま題名を書ける。

use std::collections::HashMap;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Editor, Input};
use gpui_kit::component::menu::PopupMenuItem;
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
use crate::state::{MainView, Modal};

/// 一覧の幅。
pub(crate) const LIST_WIDTH: f32 = 560.;
/// 直す画面の幅と、中身の欄の高さ。
pub(crate) const EDIT_WIDTH: f32 = 820.;
const BODY_HEIGHT: f32 = 440.;

/// 手で直しているアーティファクト。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactEdit {
    /// 開いたとき（と、読み直したとき）の中身。保存するときに、ほかの場所の書き換えと比べる
    pub opened: Artifact,
    /// 選んでいる種類。
    pub kind: Kind,
}

/// 手で作ったときの最初の中身。
pub fn template(kind: Kind) -> String {
    match kind {
        Kind::Html => format!(
            "<!doctype html>\n<html lang=\"ja\">\n<head>\n<meta charset=\"utf-8\">\n<title>{NEW_TITLE}</title>\n<style>\n  body {{ font-family: system-ui, sans-serif; margin: 2rem; }}\n</style>\n</head>\n<body>\n<h1>{NEW_TITLE}</h1>\n</body>\n</html>\n"
        ),
        Kind::Markdown => format!("# {NEW_TITLE}\n"),
    }
}

/// 中身の欄の色分けに使う言語。
fn language(kind: Kind) -> &'static str {
    match kind {
        Kind::Html => "html",
        Kind::Markdown => "markdown",
    }
}

fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Html => "HTML",
        Kind::Markdown => "Markdown",
    }
}

fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Html => crate::artifact_chip::ICON,
        Kind::Markdown => "file-text",
    }
}

impl MainView {
    /// アーティファクトの一覧を開く。
    pub fn open_artifacts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.artifact_edit = None;
        self.modal = Modal::Artifacts;
        self.load_artifacts(cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// 一覧に出すアーティファクトと、付けたタスクの題名を読み直す。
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

    /// 新しいアーティファクトを最初の題名ですぐに作り、直す画面で題名を書けるようにする。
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

    /// アーティファクト `id` を直す画面を開く。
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

    /// 直している画面の種類を変える（保存するまで、アーティファクトは変わらない）。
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

    /// 直したところを保存して、一覧に戻る。
    ///
    /// 書き換えるのは、この画面で変えた項目だけ。画面を開いている間に、AI やほかのウィンドウが
    /// 同じ項目を書き換えていたら、どちらも残せないので保存せず、何が書き換わったかを出す。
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
        // 空にした題名は、今の題名のまま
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

    /// 題名の欄で Enter を押した。
    pub fn save_artifact_from_title(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.save_artifact(cx);
    }

    /// 直している画面を、今の中身で開き直す（書いたところは捨てる）。
    pub fn reload_artifact_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.artifact_edit.as_ref().map(|e| e.opened.id.clone()) else {
            return;
        };
        if let Err(error) = self.edit_artifact(&id, window, cx) {
            self.error = Some(error.into());
            cx.notify();
        }
    }

    /// 直す画面を閉じて、一覧に戻る。書いたところは捨てる。
    pub fn close_artifact_edit(&mut self, cx: &mut Context<Self>) {
        self.artifact_edit = None;
        self.modal = Modal::Artifacts;
        self.error = None;
        self.load_artifacts(cx);
        cx.notify();
    }

    /// 一覧から削除する。`Ctrl/⌘ + Z` で戻せる。
    pub fn delete_listed_artifact(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_owned();
        if self.write(cx, |s| s.delete_artifact(&id)).is_some() {
            self.load_artifacts(cx);
            cx.notify();
        }
    }

    /// アプリ内ブラウザで開く。一覧は閉じる。
    pub fn open_listed_artifact(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = Modal::None;
        cx.notify();
        // ブラウザはこの画面を読むので、この画面を書き換え終わってから開く
        let url = malakt_core::artifact::url(id);
        window.defer(cx, move |window, cx| crate::browser::open(&url, window, cx));
    }

    /// 一覧の中身。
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
                                // ウィンドウを閉じたあとなら、作る先がない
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
        let (open, edit, delete) = (
            artifact.id.clone(),
            artifact.id.clone(),
            artifact.id.clone(),
        );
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
                                // 行を押したこと（開く）にしない
                                cx.stop_propagation();
                                if let Err(error) = this.edit_artifact(&edit, window, cx) {
                                    this.error = Some(error.into());
                                    cx.notify();
                                }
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
            .into_any_element()
    }

    /// 直す画面の中身。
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

fn row() -> Div {
    div().flex().flex_row()
}

fn col() -> Div {
    div().flex().flex_col()
}
