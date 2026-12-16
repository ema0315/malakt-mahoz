use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Editor, EditorState, InputEvent};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::artifact::{Kind, Patch};
use malakt_core::Store;

use super::BrowserPane;
use crate::feel;
use crate::fonts::MonoFont;
use crate::press::button;
use crate::term::{self, Terms};

pub const PREVIEW_AFTER: Duration = Duration::from_millis(300);
pub(crate) const STACKED_UNDER: f32 = 760.;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Source {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub at: i64,
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PageEdit {
    pub shown: String,
    pub sources: Vec<Source>,
    pub on: usize,
}

impl PageEdit {
    pub fn open(store: &Store, shown: &str) -> malakt_core::Result<Self> {
        let sources = store
            .artifact_sources(shown)?
            .into_iter()
            .map(|source| Source {
                id: source.id,
                title: source.title,
                kind: source.kind,
                at: source.updated_at,
                text: None,
            })
            .collect();
        Ok(Self {
            shown: shown.to_owned(),
            sources,
            on: 0,
        })
    }

    fn following(&self, store: &Store) -> malakt_core::Result<Self> {
        let now = Self::open(store, &self.shown)?;
        let written = |id: &str| {
            self.sources
                .iter()
                .find(|old| old.id == id && old.text.is_some())
        };
        let mut sources: Vec<Source> = self
            .sources
            .iter()
            .filter(|old| old.text.is_some() && now.sources.iter().all(|new| new.id != old.id))
            .cloned()
            .collect();
        sources.extend(now.sources.into_iter().map(|new| match written(&new.id) {
            Some(old) => Source {
                at: old.at,
                text: old.text.clone(),
                ..new
            },
            None => new,
        }));
        let on = self
            .source()
            .and_then(|on| sources.iter().position(|source| source.id == on.id))
            .unwrap_or(0);
        Ok(Self {
            shown: self.shown.clone(),
            sources,
            on,
        })
    }

    pub fn unsaved(&self) -> bool {
        self.sources.iter().any(|source| source.text.is_some())
    }

    pub fn source(&self) -> Option<&Source> {
        self.sources.get(self.on)
    }

    fn shows(&self, url: &str) -> bool {
        crate::artifact::id_in(url).is_some_and(|id| id.eq_ignore_ascii_case(&self.shown))
    }
}

pub(crate) fn unsaved_of(edit: Option<&PageEdit>) -> Vec<(String, String)> {
    edit.into_iter()
        .flat_map(|edit| &edit.sources)
        .filter_map(|source| Some((source.id.clone(), source.text.clone()?)))
        .collect()
}

fn language(kind: Kind) -> &'static str {
    match kind {
        Kind::Html => "html",
        Kind::Markdown => "markdown",
        Kind::Composed => "json",
    }
}

impl Terms {
    pub fn set_page_edit(&mut self, id: u64, edit: Option<PageEdit>, cx: &mut Context<Self>) {
        self.put_page_edit(id, edit, true, cx)
    }

    fn put_page_edit(
        &mut self,
        id: u64,
        edit: Option<PageEdit>,
        shows: bool,
        cx: &mut Context<Self>,
    ) {
        if self.page(id).is_none_or(|page| page.edit == edit) {
            return;
        }
        self.ask_owner(cx, || term::mirror::Cmd::EditPage {
            id,
            edit: edit.clone().map(Box::new),
        });
        let Some(page) = self.page_mut(id) else {
            return;
        };
        let rewritten = unsaved_of(page.edit.as_ref()) != unsaved_of(edit.as_ref());
        page.edit = edit;
        if rewritten {
            self.rewritten_pages.push((id, shows));
        }
        self.show_rewritten_pages(cx);
        cx.notify();
    }

    pub(crate) fn show_rewritten_pages(&mut self, cx: &mut Context<Self>) {
        let mut failed = None;
        for (id, reads) in std::mem::take(&mut self.rewritten_pages) {
            let Some(page) = self.page_mut(id) else {
                continue;
            };
            if page.host.is_some() {
                continue;
            }
            let Some(engine) = page.engine.clone() else {
                continue;
            };
            let shown = engine.show_unsaved(shown_unsaved(page));
            let read = match reads && crate::artifact::id_in(&page.url).is_some() {
                true => {
                    page.forget_shot();
                    engine.reload()
                }
                false => Ok(()),
            };
            if let Err(e) = shown.and(read) {
                failed = Some(format!("書いた中身をページに出せませんでした: {e}"));
            }
        }
        if let Some(text) = failed {
            self.fail(text, cx);
        }
    }
}

pub(crate) fn shown_unsaved(page: &super::Page) -> Vec<(String, String)> {
    unsaved_of(page.edit.as_ref().filter(|edit| edit.shows(&page.url)))
}

struct Loaded {
    page: u64,
    id: String,
    at: i64,
    saved: String,
}

pub struct EditBox {
    input: Entity<EditorState>,
    loaded: Option<Loaded>,
    error: Option<SharedString>,
    clashed: bool,
    stale: bool,
    waiting: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EditBox {
    pub(super) fn new(window: &mut Window, cx: &mut Context<BrowserPane>) -> Self {
        let input = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(true)
        });
        let db = crate::db::shared(cx);
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.edit_typed(cx);
                }
            }),
            cx.observe(&db, |this, _, cx| {
                if this.edit.loaded.is_some() {
                    this.edit.stale = true;
                    cx.notify();
                }
            }),
        ];
        Self {
            input,
            loaded: None,
            error: None,
            clashed: false,
            stale: false,
            waiting: None,
            _subscriptions: subscriptions,
        }
    }
}

impl BrowserPane {
    fn page_edit(&self, page: u64, cx: &App) -> Option<PageEdit> {
        self.terms.read(cx).page(page)?.edit.clone()
    }

    fn edit_now(&self, page: u64, cx: &App) -> Option<PageEdit> {
        let mut edit = self.page_edit(page, cx)?;
        let loaded = self.edit.loaded.as_ref().filter(|l| l.page == page)?;
        let written = self.edit.input.read(cx).value().to_string();
        if let Some(source) = edit.sources.iter_mut().find(|s| s.id == loaded.id) {
            source.text = (written != loaded.saved).then_some(written);
        }
        Some(edit)
    }

    fn put_edit(&mut self, page: u64, edit: Option<PageEdit>, cx: &mut Context<Self>) {
        self.edit.waiting = None;
        self.terms
            .update(cx, |terms, cx| terms.set_page_edit(page, edit, cx));
    }

    fn put_saved_edit(&mut self, page: u64, edit: PageEdit, cx: &mut Context<Self>) {
        self.edit.waiting = None;
        self.terms.update(cx, |terms, cx| {
            terms.put_page_edit(page, Some(edit), false, cx)
        });
    }

    fn edit_typed(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.edit.loaded.as_ref().map(|l| l.page) else {
            return;
        };
        let now = self.edit_now(page, cx);
        if now == self.page_edit(page, cx) {
            self.edit.waiting = None;
            return;
        }
        if now.is_some_and(|now| now.source().is_some_and(|on| on.text.is_none())) {
            self.edit.stale = true;
        }
        self.edit.waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREVIEW_AFTER).await;
            let shown = this.update(cx, |this, cx| {
                if let Some(edit) = this.edit_now(page, cx) {
                    this.put_edit(page, Some(edit), cx);
                }
            });
            if let Err(e) = shown {
                eprintln!("書いている画面が閉じられました: {e}");
            }
        }));
        cx.notify();
    }

    pub fn open_edit(
        &mut self,
        page: u64,
        artifact: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page_edit(page, cx).is_none() {
            let opened = PageEdit::open(&crate::db::shared(cx).read(cx).store, artifact);
            match opened {
                Ok(edit) => self.put_edit(page, Some(edit), cx),
                Err(e) => {
                    let text = format!("アーティファクトを読めませんでした: {e}");
                    return self.terms.update(cx, |terms, cx| terms.fail(text, cx));
                }
            }
        }
        self.focus_edit(page, window, cx);
    }

    fn focus_edit(&mut self, page: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.terms
            .update(cx, |terms, cx| terms.take_keys_back(page, cx));
        self.edit
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub fn pick_edit_source(
        &mut self,
        page: u64,
        on: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_edit(page, window, cx);
        let Some(mut edit) = self.edit_now(page, cx) else {
            return;
        };
        if on >= edit.sources.len() || edit.on == on {
            return;
        }
        edit.on = on;
        self.edit.loaded = None;
        self.put_edit(page, Some(edit), cx);
        cx.notify();
    }

    pub fn close_edit(&mut self, page: u64, cx: &mut Context<Self>) {
        self.edit.loaded = None;
        self.edit.error = None;
        self.edit.clashed = false;
        self.put_edit(page, None, cx);
        cx.notify();
    }

    pub fn toggle_edit(
        &mut self,
        page: u64,
        artifact: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.edit_now(page, cx).or_else(|| self.page_edit(page, cx)) {
            Some(edit) if !edit.unsaved() => self.close_edit(page, cx),
            _ => self.open_edit(page, artifact, window, cx),
        }
    }

    fn edit_failed(&mut self, what: &str, e: malakt_core::Error) {
        self.edit.error = Some(format!("{what}: {e}").into());
    }

    pub fn save_edit(&mut self, page: u64, cx: &mut Context<Self>) {
        let Some(edit) = self.edit_now(page, cx) else {
            return;
        };
        let db = crate::db::shared(cx);
        let mut clashed = Vec::new();
        for source in edit.sources.iter().filter(|s| s.text.is_some()) {
            match db.read(cx).store.artifact(&source.id) {
                Ok(now) if now.updated_at == source.at => {}
                Ok(now) => clashed.push(now.title),
                Err(malakt_core::Error::NotFound(_)) => clashed.push(source.title.clone()),
                Err(e) => {
                    cx.notify();
                    return self.edit_failed("アーティファクトを読めませんでした", e);
                }
            }
        }
        if !clashed.is_empty() {
            self.edit.error = Some(
                format!(
                    "アーティファクト「{}」が、書いている間にほかの場所で書き換えられました。「読み直す」で今の中身にできます",
                    clashed.join("」「")
                )
                .into(),
            );
            self.edit.clashed = true;
            cx.notify();
            return;
        }
        let patches: Vec<(String, Patch)> = unsaved_of(Some(&edit))
            .into_iter()
            .map(|(id, body)| {
                let patch = Patch {
                    body: Some(body),
                    ..Default::default()
                };
                (id, patch)
            })
            .collect();
        if patches.is_empty() {
            return;
        }
        let saved = db.update(cx, |db, cx| {
            let asked: Vec<(&str, &Patch)> = patches
                .iter()
                .map(|(id, patch)| (id.as_str(), patch))
                .collect();
            let saved = db
                .store
                .undo_mark()
                .and_then(|()| db.store.update_artifacts(&asked));
            let marked = db.store.undo_mark();
            cx.notify();
            saved.and_then(|saved| marked.map(|()| saved))
        });
        let saved = match saved {
            Ok(saved) => saved,
            Err(e) => {
                self.edit.error = Some(e.to_string().into());
                cx.notify();
                return;
            }
        };
        let mut edit = edit;
        for now in saved {
            if let Some(source) = edit.sources.iter_mut().find(|s| s.id == now.id) {
                source.at = now.updated_at;
                source.text = None;
            }
            if let Some(loaded) = self.edit.loaded.as_mut().filter(|l| l.id == now.id) {
                loaded.at = now.updated_at;
                loaded.saved = now.body;
            }
        }
        self.edit.error = None;
        self.edit.clashed = false;
        self.edit.stale = true;
        self.put_saved_edit(page, edit, cx);
        cx.notify();
    }

    pub fn reload_edit(&mut self, page: u64, cx: &mut Context<Self>) {
        let Some(mut edit) = self.edit_now(page, cx) else {
            return;
        };
        let store = &crate::db::shared(cx).read(cx).store;
        for source in &mut edit.sources {
            let same = store
                .artifact(&source.id)
                .is_ok_and(|now| now.updated_at == source.at);
            if !same {
                source.text = None;
            }
        }
        self.edit.loaded = None;
        self.edit.error = None;
        self.edit.clashed = false;
        self.edit.stale = true;
        self.put_edit(page, Some(edit), cx);
        cx.notify();
    }

    pub(super) fn sync_edit(
        &mut self,
        page: u64,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PageEdit> {
        if let Some(left) = self.edit.loaded.as_ref().map(|l| l.page) {
            if left != page && self.edit.waiting.is_some() {
                if let Some(edit) = self.edit_now(left, cx) {
                    self.put_edit(left, Some(edit), cx);
                }
            }
        }
        let mut edit = self.page_edit(page, cx)?;
        if !edit.shows(url) {
            self.close_edit(page, cx);
            return None;
        }
        let on = |edit: &PageEdit, loaded: &Option<Loaded>| {
            let source = edit.source()?;
            loaded
                .as_ref()
                .filter(|l| l.page == page && l.id == source.id)
                .map(|l| l.at)
        };
        if on(&edit, &self.edit.loaded).is_some() && !self.edit.stale {
            return Some(edit);
        }
        self.edit.stale = false;
        if on(&edit, &self.edit.loaded).is_some() {
            edit = self.edit_now(page, cx).unwrap_or(edit);
        }
        let db = crate::db::shared(cx);
        match edit.following(&db.read(cx).store) {
            Ok(now) if now != edit => {
                edit = now;
                self.put_edit(page, Some(edit.clone()), cx);
            }
            Ok(_) => {}
            Err(e) => {
                self.edit_failed("アーティファクトを読めませんでした", e);
                return Some(edit);
            }
        }
        let source = edit.source()?.clone();
        let shown = on(&edit, &self.edit.loaded);
        if shown.is_some() && (source.text.is_some() || shown == Some(source.at)) {
            return Some(edit);
        }
        let saved = match db.read(cx).store.artifact(&source.id) {
            Ok(now) => now.body,
            Err(malakt_core::Error::NotFound(_)) => String::new(),
            Err(e) => {
                self.edit_failed("アーティファクトを読めませんでした", e);
                return Some(edit);
            }
        };
        let written = source.text.clone().unwrap_or_else(|| saved.clone());
        self.edit.input.update(cx, |input, cx| {
            input.set_highlighter(language(source.kind), cx);
            input.set_value(written, window, cx);
        });
        self.edit.waiting = None;
        self.edit.loaded = Some(Loaded {
            page,
            id: source.id,
            at: source.at,
            saved,
        });
        Some(edit)
    }

    pub(super) fn edit_panel(
        &self,
        page: u64,
        edit: &PageEdit,
        stacked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let now = self.edit_now(page, cx).unwrap_or_else(|| edit.clone());
        let unsaved = now.unsaved();
        let mut sources = div()
            .id("browser-edit-sources")
            .flex()
            .flex_row()
            .flex_wrap()
            .flex_1()
            .min_w_0()
            .gap_1()
            .py_1();
        if now.sources.len() > 1 {
            for (ix, source) in now.sources.iter().enumerate() {
                let label = match source.text {
                    Some(_) => format!("{} •", source.title),
                    None => source.title.clone(),
                };
                sources = sources.child(
                    crate::render::chip(("browser-edit-source", ix), label, now.on == ix, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.pick_edit_source(page, ix, window, cx)
                        }))
                        .test_support(),
                );
            }
        }
        let head = div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap_1()
            .min_h_9()
            .px_2()
            .border_b_1()
            .border_color(theme.border)
            .child(sources)
            .when(self.edit.clashed, |d| {
                d.child(feel::gloss(
                    button("browser-edit-reload")
                        .label("読み直す")
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.reload_edit(page, cx);
                            this.focus_edit(page, window, cx);
                        })),
                ))
            })
            .child(feel::gloss(
                button("browser-edit-close")
                    .label(if unsaved {
                        "キャンセル"
                    } else {
                        "閉じる"
                    })
                    .ghost()
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| this.close_edit(page, cx))),
            ))
            .child(feel::gloss_when(
                unsaved,
                button("browser-edit-save")
                    .label("保存")
                    .primary()
                    .small()
                    .disabled(!unsaved)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.save_edit(page, cx);
                        this.focus_edit(page, window, cx);
                    })),
            ));
        div()
            .id("browser-edit")
            .flex()
            .flex_col()
            .flex_1()
            .flex_basis(gpui_kit::px(0.))
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .when(stacked, |d| d.border_b_1())
            .when(!stacked, |d| d.border_r_1())
            .border_color(theme.border)
            .capture_any_mouse_down(cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                this.terms
                    .update(cx, |terms, cx| terms.take_keys_back(page, cx));
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let keys = &event.keystroke;
                if keys.key == "s" && keys.modifiers.secondary(cx) && !keys.modifiers.shift {
                    cx.stop_propagation();
                    this.save_edit(page, cx);
                }
            }))
            .child(head)
            .when_some(self.edit.error.clone(), |d, error| {
                d.child(
                    div()
                        .id("browser-edit-error")
                        .flex_none()
                        .px_2()
                        .py_1()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(error)
                        .test_support(),
                )
            })
            .child(
                div()
                    .id("browser-edit-body")
                    .flex_1()
                    .min_h_0()
                    .mono_font(cx)
                    .text_sm()
                    .child(Editor::new(&self.edit.input).bordered(false).size_full())
                    .test_support(),
            )
            .test_support()
            .into_any_element()
    }
}
