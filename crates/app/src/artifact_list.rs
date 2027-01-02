use malakt_words::say;
use std::collections::HashMap;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Editor, Input};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::artifact::{found_by, Artifact, Info, Kind, Patch, NEW_TITLE};
use malakt_core::{view, Id};

use crate::feel::{self, Lit};
use crate::fonts::MonoFont;
use crate::press::button;
use crate::render::{app_icon, NARROW};
use crate::scroll::Menus;
use crate::state::{MainView, Modal, Nav};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Title,
    Kind,
    Body,
}

impl Field {
    fn label(self) -> &'static str {
        match self {
            Self::Title => say!("題名"),
            Self::Kind => say!("種類"),
            Self::Body => say!("中身"),
        }
    }
}

pub fn clashed_edit(title: &str, fields: &[Field]) -> String {
    let parts: Vec<&str> = fields.iter().map(|field| field.label()).collect();
    say!("アーティファクト「{title}」の{parts}が、この画面を開いている間にほかの場所で書き換えられました。「読み直す」で今の中身にできます", title, parts = parts.join(say!("・")))
}

pub fn deleted_elsewhere(title: &str) -> String {
    say!(
        "アーティファクト「{title}」は、ほかの場所で削除されました",
        title
    )
}

pub(crate) const LIST_WIDTH: f32 = 560.;
pub(crate) const EDIT_WIDTH: f32 = 820.;
const BODY_HEIGHT: f32 = 440.;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactEdit {
    pub opened: Artifact,
    pub kind: Kind,
}

fn language(kind: Kind) -> &'static str {
    match kind {
        Kind::Html => "html",
        Kind::Markdown => "markdown",
        Kind::Composed => "json",
    }
}

impl MainView {
    pub fn open_artifacts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.artifact_edit = None;
        self.artifact_selected = None;
        self.modal = Modal::Artifacts;
        self.sidebar_open = false;
        self.load_artifacts(cx);
        self.inputs.artifact_search.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn artifacts_shown(&self) -> bool {
        match self.modal {
            Modal::Artifacts | Modal::ArtifactEdit => true,
            Modal::ConfirmUndo(..) => self.undo_over_artifacts,
            _ => false,
        }
    }

    pub(crate) fn artifacts_page_alone(&self) -> bool {
        self.modal == Modal::Artifacts && !self.embedded && self.hosted.is_none()
    }

    pub(crate) fn nav_shown(&self, nav: &Nav, cx: &App) -> bool {
        !self.artifacts_shown() && self.shown_nav(cx) == *nav
    }

    pub(crate) fn close_artifact_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.artifact_preview.take() {
            crate::term::shared(cx).update(cx, |terms, _| terms.close_reader(id));
        }
    }

    fn listed(&self, cx: &App) -> Vec<Info> {
        let query = self.inputs.artifact_search.read(cx).value();
        self.artifacts
            .iter()
            .filter(|a| {
                let task = a.task_id.as_ref().and_then(|t| self.artifact_tasks.get(t));
                found_by(&a.title, task.map(String::as_str), &query)
            })
            .cloned()
            .collect()
    }

    fn selected_in(&self, listed: &[Info]) -> Option<Info> {
        listed
            .iter()
            .find(|a| Some(&a.id) == self.artifact_selected.as_ref())
            .or_else(|| listed.first())
            .cloned()
    }

    fn step_artifact(&mut self, down: bool, cx: &mut Context<Self>) {
        let listed = self.listed(cx);
        let Some(now) = self.selected_in(&listed) else {
            return;
        };
        let Some(at) = listed.iter().position(|a| a.id == now.id) else {
            return;
        };
        let next = if down {
            (at + 1).min(listed.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        self.artifact_selected = Some(listed[next].id.clone());
        let today = malakt_core::now_ms();
        let headers = periods(&listed[..=next], today);
        self.artifact_scroll.scroll_to_item(next + headers);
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
                    Some(say!("アーティファクトの一覧を読めませんでした: {error}", error).into())
            }
        }
    }

    pub fn new_artifact(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Id> {
        let body = kind.starter();
        let made = self.write(cx, |s| {
            s.create_artifact(None, malakt_words::tell(NEW_TITLE), kind, &body)
        })?;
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
            .map_err(|e| say!("アーティファクトを読めませんでした: {e}", e))?;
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
                self.error = Some(deleted_elsewhere(&opened.title).into());
                cx.notify();
                return false;
            }
            Err(error) => {
                self.error =
                    Some(say!("アーティファクトを読めませんでした: {error}", error).into());
                cx.notify();
                return false;
            }
        };
        let mut patch = Patch::default();
        let mut clashed = Vec::new();
        if !title.is_empty() && title != opened.title {
            if now.title != opened.title {
                clashed.push(Field::Title);
            }
            patch.title = Some(title);
        }
        if edit.kind != opened.kind {
            if now.kind != opened.kind {
                clashed.push(Field::Kind);
            }
            patch.kind = Some(edit.kind);
        }
        if body != opened.body {
            if now.body != opened.body {
                clashed.push(Field::Body);
            }
            patch.body = Some(body);
        }
        if !clashed.is_empty() {
            self.error = Some(clashed_edit(&now.title, &clashed).into());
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

    pub(crate) fn artifact_changed(&self, cx: &App) -> bool {
        self.artifact_edit.as_ref().is_some_and(|edit| {
            let opened = &edit.opened;
            self.inputs.artifact_title.read(cx).value() != opened.title.as_str()
                || self.inputs.artifact_body.read(cx).value() != opened.body.as_str()
                || edit.kind != opened.kind
        })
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
            self.dialog_focus = true;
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
                this.error = result.err().map(Into::into);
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
        self.artifact_column(false, cx).max_h(px(520.))
    }

    pub(crate) fn artifacts_page(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme().clone();
        let beside = self.frame.preview_fits;
        let listed = self.listed(cx);
        let selected = self.selected_in(&listed);
        let preview = match selected.filter(|_| beside) {
            Some(artifact) => Some(self.artifact_preview_column(artifact, cx)),
            None => {
                self.close_artifact_preview(cx);
                None
            }
        };
        row()
            .id("artifacts-page")
            .size_full()
            .when(beside, |d| d.pr(self.frame.under_chat))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.modal != Modal::Artifacts || event.keystroke.modifiers.modified() {
                    return;
                }
                let typing = this
                    .inputs
                    .artifact_search
                    .focus_handle(cx)
                    .is_focused(window);
                match event.keystroke.key.as_str() {
                    "down" => this.step_artifact(true, cx),
                    "up" => this.step_artifact(false, cx),
                    "enter" if typing => {
                        let listed = this.listed(cx);
                        if let Some(artifact) = this.selected_in(&listed) {
                            this.open_listed_artifact(&artifact.id, window, cx)
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(self.artifact_column(beside, cx).p_4().h_full().map(|d| {
                match beside {
                    true => d
                        .flex_none()
                        .w(px(340.) * crate::UI_SCALE)
                        .border_r_1()
                        .border_color(theme.border),
                    false => d.flex_1().min_w_0(),
                }
            }))
            .children(preview)
    }

    fn artifact_column(&self, beside: bool, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let now = malakt_core::now_ms();
        let view = cx.entity().downgrade();
        let add = button("artifact-new")
            .icon(app_icon("plus"))
            .ghost()
            .small()
            .tooltip(say!("アーティファクトを作る"))
            .pop_menu(move |mut menu, _, _| {
                for kind in Kind::ALL {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(kind.label())
                            .icon(app_icon(kind.icon()))
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.new_artifact(kind, window, cx);
                                });
                            }),
                    );
                }
                menu
            });
        let listed = self.listed(cx);
        let marked = self.selected_in(&listed).filter(|_| beside).map(|a| a.id);
        let mut list = Vec::new();
        let mut group = None;
        for (ix, artifact) in listed.iter().enumerate() {
            let period = period(artifact.updated_at, now);
            if group != Some(period) {
                group = Some(period);
                list.push(
                    div()
                        .px_2()
                        .pt_2()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(period.label())
                        .into_any_element(),
                );
            }
            let active = marked.as_ref() == Some(&artifact.id);
            list.push(self.artifact_row(ix, artifact, active, beside, now, cx));
        }
        col()
            .gap_3()
            .min_h_0()
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.inputs.artifact_search)
                                .id("artifact-search")
                                .aria_label(say!("検索"))
                                .prefix(app_icon("search").small())
                                .cleanable(true),
                        ),
                    )
                    .child(add),
            )
            .when(self.artifacts.is_empty(), |d| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(say!("アーティファクトはまだありません。")),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        col()
                            .id("artifacts-scroll")
                            .size_full()
                            .gap_1()
                            .overflow_y_scroll()
                            .track_scroll(&self.artifact_scroll)
                            .children(list),
                    )
                    .vertical_scrollbar(&self.artifact_scroll),
            )
            .when_some(self.error.clone(), |d, error| {
                d.child(div().text_sm().text_color(theme.danger).child(error))
            })
    }

    fn artifact_preview_column(&mut self, artifact: Info, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let url = malakt_core::artifact::url(&artifact.id);
        let terms = crate::term::shared(cx);
        let current = self.artifact_preview;
        let page = terms.update(cx, |terms, _| terms.show_preview(current, &url));
        self.artifact_preview = Some(page);
        let (shot, error) = terms
            .read(cx)
            .page(page)
            .map(|p| (p.still(), p.error.clone()))
            .unwrap_or_default();
        let mut meta = vec![artifact.kind.label().to_owned()];
        meta.extend(
            artifact
                .task_id
                .as_ref()
                .and_then(|t| self.artifact_tasks.get(t))
                .cloned(),
        );
        let (open, edit, save, delete) = (
            artifact.id.clone(),
            artifact.id.clone(),
            artifact.id.clone(),
            artifact.id,
        );
        let head = row()
            .gap_1()
            .items_center()
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(artifact.title))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(meta.join("　")),
                    ),
            )
            .child(feel::gloss(
                button("artifact-preview-edit")
                    .icon(app_icon("pencil"))
                    .ghost()
                    .small()
                    .tooltip(say!("編集"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Err(error) = this.edit_artifact(&edit, window, cx) {
                            this.error = Some(error.into());
                            cx.notify();
                        }
                    })),
            ))
            .child(feel::gloss(
                button("artifact-preview-download")
                    .icon(app_icon(crate::artifact_save::ICON))
                    .ghost()
                    .small()
                    .tooltip(crate::artifact_save::label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.download_listed_artifact(&save, window, cx)
                    })),
            ))
            .child(feel::gloss(
                button("artifact-preview-delete")
                    .icon(app_icon("trash"))
                    .ghost()
                    .small()
                    .tooltip(say!("削除"))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.delete_listed_artifact(&delete, cx)),
                    ),
            ))
            .child(feel::gloss(
                button("artifact-preview-open")
                    .icon(app_icon("external-link"))
                    .primary()
                    .small()
                    .tooltip(say!("開く"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_listed_artifact(&open, window, cx)
                    })),
            ));
        col()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_4()
            .gap_3()
            .child(head)
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .rounded(feel::md())
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .map(|d| match error {
                        Some(error) => d.p_3().text_sm().text_color(theme.danger).child(error),
                        None => d.child(crate::browser::page_view(
                            page,
                            cx.entity_id(),
                            shot,
                            theme.background,
                        )),
                    }),
            )
    }

    fn artifact_row(
        &self,
        ix: usize,
        artifact: &Info,
        active: bool,
        beside: bool,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (hover, muted, background) = (
            theme.secondary_hover,
            theme.muted_foreground,
            theme.background,
        );
        let mut meta = vec![artifact.kind.label().to_owned()];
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
            .flex_none()
            .relative()
            .cursor_pointer()
            .aria_selected(active)
            .when(active, |d| d.bg(hover))
            .when(!active, |d| d.lit(hover, cx))
            .child(
                app_icon(artifact.kind.icon())
                    .small()
                    .flex_none()
                    .text_color(muted),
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
                            .text_color(muted)
                            .truncate()
                            .child(meta.join("　")),
                    ),
            )
            .child(
                row()
                    .absolute()
                    .top_1()
                    .right_1()
                    .rounded(feel::md())
                    .bg(background)
                    .gap_0p5()
                    .invisible()
                    .group_hover(group, |s| s.visible())
                    .child(feel::gloss(
                        button(("artifact-edit", ix))
                            .icon(app_icon("pencil"))
                            .ghost()
                            .xsmall()
                            .tooltip(say!("編集"))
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
                            .tooltip(crate::artifact_save::label())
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
                            .tooltip(say!("削除"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.delete_listed_artifact(&delete, cx)
                            })),
                    )),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if !beside || event.click_count() > 1 {
                    this.open_listed_artifact(&open, window, cx)
                } else {
                    this.artifact_selected = Some(open.clone());
                    cx.notify();
                }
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
            kinds = kinds.child(
                crate::render::chip(("artifact-kind", ix), kind.label(), edit.kind == kind, cx)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_artifact_kind(kind, cx)
                    }))
                    .test_support(),
            );
        }
        let id = edit.opened.id.clone();
        let narrow = self.viewport_width < NARROW;
        col()
            .gap_3()
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(
                        div().flex_1().min_w(px(200.)).child(
                            Input::new(&self.inputs.artifact_title)
                                .id("artifact-title")
                                .aria_label(say!("題名")),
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
                    .flex_wrap()
                    .gap_2()
                    .child(feel::gloss(
                        button("artifact-open")
                            .icon(app_icon("external-link"))
                            .when(narrow, |b| b.tooltip(say!("保存して開く")))
                            .when(!narrow, |b| b.label(say!("保存して開く")))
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
                            .tooltip(crate::artifact_save::label())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.download_edited_artifact(window, cx)
                            })),
                    ))
                    .child(div().flex_1())
                    .when(self.error.is_some(), |d| {
                        d.child(feel::gloss(
                            button("artifact-reload")
                                .label(say!("読み直す"))
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reload_artifact_edit(window, cx)
                                })),
                        ))
                    })
                    .child(feel::gloss(
                        button("artifact-cancel")
                            .label(say!("キャンセル"))
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.close_artifact_edit(cx))),
                    ))
                    .child(feel::gloss(
                        button("artifact-save")
                            .label(say!("保存"))
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_artifact(cx);
                            })),
                    )),
            )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Period {
    Today,
    Week,
    Older,
}

impl Period {
    fn label(self) -> &'static str {
        match self {
            Period::Today => say!("今日"),
            Period::Week => say!("今週"),
            Period::Older => say!("以前"),
        }
    }
}

const WEEK: i64 = 7 * 24 * 60 * 60 * 1000;

fn period(at: i64, now: i64) -> Period {
    if view::day_key(at) == view::day_key(now) {
        Period::Today
    } else if now - at < WEEK {
        Period::Week
    } else {
        Period::Older
    }
}

fn periods(listed: &[Info], now: i64) -> usize {
    let mut seen: Vec<Period> = listed.iter().map(|a| period(a.updated_at, now)).collect();
    seen.dedup();
    seen.len()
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
    menu.item(item(
        say!("開く"),
        "external-link",
        |this, id, window, cx| this.open_listed_artifact(id, window, cx),
    ))
    .item(item(say!("編集"), "pencil", |this, id, window, cx| {
        if let Err(error) = this.edit_artifact(id, window, cx) {
            this.error = Some(error.into());
            cx.notify();
        }
    }))
    .item(item(
        crate::artifact_save::label(),
        crate::artifact_save::ICON,
        |this, id, window, cx| this.download_listed_artifact(id, window, cx),
    ))
    .separator()
    .item(item(say!("削除"), "trash", |this, id, _, cx| {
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
    use super::{language, period, Kind, Period, WEEK};

    #[test]
    fn a_week_old_artifact_is_listed_as_older() {
        let now = 1_800_000_000_000;
        assert_eq!(
            [0, WEEK - 1, WEEK].map(|age| period(now - age, now)),
            [Period::Today, Period::Week, Period::Older]
        );
    }

    #[test]
    fn the_editor_colors_each_kind_of_artifact_in_its_own_language() {
        assert_eq!(
            [Kind::Html, Kind::Markdown, Kind::Composed].map(language),
            ["html", "markdown", "json"]
        );
    }
}
