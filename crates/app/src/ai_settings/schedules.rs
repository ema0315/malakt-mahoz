use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::defaults::with_item;
use malakt_core::estimate::{self, Reading};
use malakt_core::repeat;
use malakt_core::schedule::{
    due_days_label, Schedule, SchedulePatch, Template, DUE_DAYS, DUE_HOURS,
};
use malakt_core::timing::{self, Basis, EndBasis, StartBasis};
use malakt_core::view::Priority;
use malakt_core::{alert, Person, Role, Status, Store, Task, Workspace};
use malakt_words::{mark, say};

use super::skills::workspace_tree;
use super::{col, delete_button, fold_mark, name_input, newer, px, row, AiSettings, CONTROL_WIDTH};
use crate::feel::{self, Lit};
use crate::render::{app_icon, remove_x};
use crate::repeat_view::{repeat_menu, Pick};

const PERCENTS: [u8; 5] = [0, 25, 50, 75, 100];
const MAX_PARENTS: usize = 50;
const LABEL_WIDTH: Pixels = px(88.);

fn take<T>(problems: &mut Vec<String>, what: &str, r: malakt_core::Result<T>) -> Option<T> {
    match r {
        Ok(v) => Some(v),
        Err(e) => {
            problems.push(say!("{what}を読めませんでした: {e}", what, e));
            None
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Offset {
    Start,
    Due,
}

fn field(label: &'static str, value: impl IntoElement, cx: &App) -> Div {
    row()
        .gap_2()
        .items_start()
        .child(
            div()
                .w(LABEL_WIDTH)
                .flex_none()
                .pt_1()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(div().flex_1().min_w_0().flex().child(value))
}

fn menu_face(icon: &'static str, text: SharedString, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    row()
        .min_w_0()
        .gap_2()
        .child(app_icon(icon).small().text_color(muted))
        .child(div().min_w_0().truncate().child(text))
        .child(app_icon("chevron-down").small().text_color(muted))
}

fn on_patch(
    settings: WeakEntity<AiSettings>,
    id: String,
    patch: impl Fn(&Schedule) -> SchedulePatch + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        let _ = settings.update(cx, |this, cx| {
            if let Some(s) = this.schedule(&id, cx) {
                this.patch_schedule(&id, patch(&s), cx);
            }
        });
    }
}

#[derive(Default)]
pub(super) struct ScheduleTexts {
    title: String,
    ai: String,
    description: String,
    estimate: String,
}

impl ScheduleTexts {
    fn of(s: &Schedule) -> Self {
        Self {
            title: s.title.clone(),
            ai: s.ai.clone(),
            description: s.task.description.clone().unwrap_or_default(),
            estimate: s.task.estimate.map(|e| e.label()).unwrap_or_default(),
        }
    }
}

pub struct TemplateInputs {
    description: Entity<TextareaState>,
    estimate: Entity<InputState>,
    url: Entity<InputState>,
    category: Entity<InputState>,
    subtask: Entity<InputState>,
}

impl TemplateInputs {
    pub fn new(window: &mut Window, cx: &mut Context<AiSettings>) -> Self {
        TemplateInputs {
            description: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .submit_on_enter(true)
                    .auto_grow(2, 8)
                    .placeholder(mark!("ワークスペースの設定"))
            }),
            estimate: cx
                .new(|cx| InputState::new(window, cx).placeholder(mark!("1日3時間、90分、1.5h"))),
            url: cx.new(|cx| InputState::new(window, cx).placeholder(mark!("URL を追加"))),
            category: cx.new(|cx| InputState::new(window, cx).placeholder(mark!("ラベルを追加"))),
            subtask: cx
                .new(|cx| InputState::new(window, cx).placeholder(mark!("サブタスクを追加"))),
        }
    }

    pub fn subscribe(
        &self,
        window: &mut Window,
        cx: &mut Context<AiSettings>,
    ) -> Vec<Subscription> {
        vec![
            cx.subscribe_in(
                &self.description,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(
                        event,
                        InputEvent::PressEnter { shift: false, .. } | InputEvent::Blur
                    ) {
                        this.save_schedule_description(cx);
                    }
                },
            ),
            cx.subscribe_in(
                &self.estimate,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.save_schedule_estimate(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &self.url,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.add_schedule_urls(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &self.category,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.add_schedule_category(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &self.subtask,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.add_schedule_subtask(window, cx);
                    }
                },
            ),
        ]
    }

    fn load(&self, texts: &ScheduleTexts, window: &mut Window, cx: &mut App) {
        let (description, estimate) = (texts.description.clone(), texts.estimate.clone());
        self.description
            .update(cx, |i, cx| i.set_value(description, window, cx));
        self.estimate
            .update(cx, |i, cx| i.set_value(estimate, window, cx));
        for input in [&self.url, &self.category, &self.subtask] {
            input.update(cx, |i, cx| i.set_value("", window, cx));
        }
    }
}

fn task_patch(s: &Schedule, f: impl FnOnce(&mut Template)) -> SchedulePatch {
    let mut task = s.task.clone();
    f(&mut task);
    SchedulePatch {
        task: Some(task),
        ..SchedulePatch::default()
    }
}

impl AiSettings {
    pub fn show_schedules(&mut self, scope: Option<String>, cx: &mut Context<Self>) {
        if self.schedules_scope != scope {
            self.schedules_scope = scope;
            self.schedule_open = None;
        }
        self.schedules_error = None;
        cx.notify();
    }

    fn try_write_schedules<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Store) -> malakt_core::Result<R>,
    ) -> malakt_core::Result<R> {
        crate::db::shared(cx).update(cx, |db, cx| {
            let result = db.store.undo_mark().and_then(|()| f(&mut db.store));
            let marked = db.store.undo_mark();
            cx.notify();
            result.and_then(|value| marked.map(|()| value))
        })
    }

    fn write_schedules<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Store) -> malakt_core::Result<R>,
    ) -> Option<R> {
        let result = self.try_write_schedules(cx, f);
        match result {
            Ok(value) => {
                self.schedules_error = None;
                cx.notify();
                Some(value)
            }
            Err(error) => {
                self.schedules_error = Some(error.to_string().into());
                cx.notify();
                None
            }
        }
    }

    fn schedule(&self, id: &str, cx: &App) -> Option<Schedule> {
        crate::db::shared(cx).read(cx).store.schedule(id).ok()
    }

    pub fn add_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_open_schedule(window, cx) {
            return;
        }
        let scope = self.schedules_scope.clone();
        let now = malakt_core::view::now();
        let Some(made) =
            self.write_schedules(cx, |s| s.create_schedule(scope.as_deref(), "", None, &now))
        else {
            return;
        };
        self.open_schedule_now(&made, window, cx);
        let input = self.schedule_title.clone();
        cx.defer_in(window, move |this, window, cx| {
            if this.schedule_open.is_none() {
                return;
            }
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        });
    }

    fn open_schedule_now(&mut self, s: &Schedule, window: &mut Window, cx: &mut Context<Self>) {
        self.schedule_open = Some(s.id.clone());
        self.schedule_loaded = ScheduleTexts::of(s);
        let (title, ai) = (s.title.clone(), s.ai.clone());
        self.schedule_title
            .update(cx, |i, cx| i.set_value(title, window, cx));
        self.schedule_ai
            .update(cx, |i, cx| i.set_value(ai, window, cx));
        self.schedule_inputs.load(&self.schedule_loaded, window, cx);
        cx.notify();
    }

    fn open_schedule(&self, cx: &App) -> Option<Schedule> {
        self.schedule_open
            .as_deref()
            .and_then(|id| self.schedule(id, cx))
    }

    fn edit_open_template(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Template),
    ) -> bool {
        let Some(s) = self.open_schedule(cx) else {
            return false;
        };
        let patch = task_patch(&s, f);
        let now = malakt_core::view::now();
        self.write_schedules(cx, |store| store.update_schedule(&s.id, &patch, &now))
            .is_some()
    }

    pub(super) fn save_schedule_description(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(s) = self.open_schedule(cx) else {
            return true;
        };
        let text = self
            .schedule_inputs
            .description
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let next = (!text.is_empty()).then_some(text.clone());
        if next == s.task.description || text == self.schedule_loaded.description.trim() {
            return true;
        }
        let saved = self.edit_open_template(cx, |t| t.description = next);
        if saved {
            self.schedule_loaded.description = text;
        }
        saved
    }

    fn add_schedule_urls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let input = self.schedule_inputs.url.clone();
        let text = input.read(cx).value().to_string();
        let urls: Vec<String> = malakt_core::weblink::split(&text)
            .into_iter()
            .map(str::to_owned)
            .collect();
        if urls.is_empty() || self.schedule_open.is_none() {
            return true;
        }
        let saved = self.edit_open_template(cx, |t| t.urls.extend(urls));
        if saved {
            input.update(cx, |i, cx| i.set_value("", window, cx));
        }
        saved
    }

    fn drop_schedule_urls(&mut self, text: &str, cx: &mut Context<Self>) {
        let urls = malakt_core::weblink::found(text);
        if !urls.is_empty() {
            self.edit_open_template(cx, |t| t.urls.extend(urls));
        }
    }

    fn add_schedule_category(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.schedule_inputs.category.clone();
        let text = input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(s) = self.open_schedule(cx) else {
            return;
        };
        let defaults = match crate::db::shared(cx)
            .read(cx)
            .store
            .draft_for(s.workspace_id.as_deref(), "")
        {
            Ok(draft) => draft.categories,
            Err(error) => {
                self.schedules_error = Some(error.to_string().into());
                cx.notify();
                return;
            }
        };
        let saved = self.edit_open_template(cx, |t| {
            t.categories.get_or_insert(defaults).push(text);
        });
        if saved {
            input.update(cx, |i, cx| i.set_value("", window, cx));
        }
    }

    fn add_schedule_subtask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.schedule_inputs.subtask.clone();
        let text = input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        if self.edit_open_template(cx, |t| t.subtasks.push(text)) {
            input.update(cx, |i, cx| i.set_value("", window, cx));
        }
    }

    fn attach_schedule_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.schedule_open.clone() else {
            return;
        };
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(say!("添付"; "do").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.attach_schedule_paths(&id, &paths, cx));
        })
        .detach();
    }

    pub fn attach_schedule_paths(
        &mut self,
        id: &str,
        paths: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) {
        let id = id.to_owned();
        let paths = paths.to_vec();
        self.schedule_attaching += 1;
        cx.notify();
        let files = cx.background_spawn(async move { crate::state::read_files(&paths) });
        cx.spawn(async move |this, cx| {
            let files = files.await;
            let _ = this.update(cx, |this, cx| {
                this.schedule_attaching -= 1;
                this.add_schedule_uploads(&id, files, cx);
            });
        })
        .detach();
    }

    fn add_schedule_uploads(
        &mut self,
        id: &str,
        files: Vec<(String, malakt_core::Result<malakt_core::attachment::Upload>)>,
        cx: &mut Context<Self>,
    ) {
        let mut failed = Vec::new();
        for (name, upload) in files {
            let result = upload.and_then(|upload| {
                self.try_write_schedules(cx, |s| s.add_schedule_upload(id, &upload))
            });
            if let Err(error) = result {
                failed.push(say!("「{name}」: {error}", name, error));
            }
        }
        self.schedules_error = (!failed.is_empty()).then(|| {
            say!(
                "添付できませんでした。{list}",
                list = failed.join(say!("、"))
            )
            .into()
        });
        cx.notify();
    }

    pub fn toggle_schedule(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let same = self.schedule_open.as_deref() == Some(id);
        if !self.save_open_schedule(window, cx) {
            return;
        }
        if same {
            self.schedule_open = None;
            cx.notify();
            return;
        }
        if let Some(s) = self.schedule(id, cx) {
            self.open_schedule_now(&s, window, cx);
        }
    }

    pub(super) fn save_open_schedule(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.save_schedule_title(cx)
            && self.save_schedule_ai(cx)
            && self.save_schedule_description(cx)
            && self.save_schedule_estimate(window, cx)
            && self.add_schedule_urls(window, cx)
    }

    pub(super) fn save_schedule_title(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(s) = self.open_schedule(cx) else {
            return true;
        };
        let title = self.schedule_title.read(cx).value().trim().to_owned();
        if title.is_empty() || title == s.title || title == self.schedule_loaded.title.trim() {
            return true;
        }
        let patch = SchedulePatch {
            title: Some(title.clone()),
            ..SchedulePatch::default()
        };
        let saved = self.patch_schedule(&s.id, patch, cx);
        if saved {
            self.schedule_loaded.title = title;
        }
        saved
    }

    fn save_schedule_estimate(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(s) = self.open_schedule(cx) else {
            return true;
        };
        let text = self.schedule_inputs.estimate.read(cx).value().to_string();
        if text.trim() == self.schedule_loaded.estimate.trim() {
            return true;
        }
        let value = match estimate::read(&text) {
            Reading::Empty => None,
            Reading::Value(e) => e.non_zero(),
            Reading::Unreadable => {
                self.schedules_error =
                    Some(say!("予想工数「{text}」を読めませんでした", text = text.trim()).into());
                cx.notify();
                return false;
            }
        };
        let label = value.map(|e| e.label()).unwrap_or_default();
        self.schedule_inputs
            .estimate
            .update(cx, |i, cx| i.set_value(label.clone(), window, cx));
        let saved =
            value == s.task.estimate || self.patch_template(&s.id, cx, |t| t.estimate = value);
        if saved {
            self.schedule_loaded.estimate = label;
        }
        saved
    }

    pub(super) fn save_schedule_ai(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(s) = self.open_schedule(cx) else {
            return true;
        };
        let ai = self.schedule_ai.read(cx).value().to_string();
        if ai.trim() == s.ai || ai.trim() == self.schedule_loaded.ai.trim() {
            return true;
        }
        let patch = SchedulePatch {
            ai: Some(ai.clone()),
            ..SchedulePatch::default()
        };
        let saved = self.patch_schedule(&s.id, patch, cx);
        if saved {
            self.schedule_loaded.ai = ai;
        }
        saved
    }

    pub(super) fn reload_open_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.open_schedule(cx) else {
            return;
        };
        let now = ScheduleTexts::of(&s);
        let loaded = &mut self.schedule_loaded;
        let shown = self.schedule_title.read(cx).value();
        if let Some(title) = newer(&shown, &mut loaded.title, now.title) {
            self.schedule_title
                .update(cx, |i, cx| i.set_value(title, window, cx));
        }
        let shown = self.schedule_ai.read(cx).value();
        if let Some(ai) = newer(&shown, &mut loaded.ai, now.ai) {
            self.schedule_ai
                .update(cx, |i, cx| i.set_value(ai, window, cx));
        }
        let (description, estimate) = (
            &self.schedule_inputs.description,
            &self.schedule_inputs.estimate,
        );
        let shown = description.read(cx).value();
        if let Some(text) = newer(&shown, &mut loaded.description, now.description) {
            description.update(cx, |i, cx| i.set_value(text, window, cx));
        }
        let shown = estimate.read(cx).value();
        if let Some(text) = newer(&shown, &mut loaded.estimate, now.estimate) {
            estimate.update(cx, |i, cx| i.set_value(text, window, cx));
        }
    }

    pub fn cancel_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_keys(window, cx);
        let Some(id) = self.schedule_open.take() else {
            cx.propagate();
            return;
        };
        if let Some(s) = self.schedule(&id, cx) {
            self.schedule_inputs
                .load(&ScheduleTexts::of(&s), window, cx);
            self.schedule_title
                .update(cx, |i, cx| i.set_value(s.title, window, cx));
            self.schedule_ai
                .update(cx, |i, cx| i.set_value(s.ai, window, cx));
        }
        self.schedules_error = None;
        cx.notify();
    }

    fn patch_schedule(&mut self, id: &str, patch: SchedulePatch, cx: &mut Context<Self>) -> bool {
        let id = id.to_owned();
        let now = malakt_core::view::now();
        self.write_schedules(cx, |s| s.update_schedule(&id, &patch, &now))
            .is_some()
    }

    fn delete_schedule(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.schedule_open.as_deref() == Some(id) {
            self.schedule_open = None;
        }
        let id = id.to_owned();
        self.write_schedules(cx, |s| s.delete_schedule(&id));
    }

    pub fn schedules_editor(&self, picker: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let store = &crate::db::shared(cx).read(cx).store;
        let scope = self.schedules_scope.clone();
        let loaded = store.workspaces().and_then(|all| {
            let scope = scope.filter(|id| all.iter().any(|w| &w.id == id));
            let list = store.schedules(scope.as_deref())?;
            let defaults = store.draft_for(scope.as_deref(), "")?;
            Ok((all, scope, list, store.people()?, defaults))
        });
        let (workspaces, scope, list, people, defaults) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                return div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(say!("定時タスクを読めませんでした: {error}", error))
                    .into_any_element();
            }
        };
        let tree = workspace_tree(&workspaces);
        let shown: SharedString = match &scope {
            None => say!("未所属").into(),
            Some(id) => tree
                .iter()
                .find(|(w, _)| &w.id == id)
                .map(|(w, _)| w.name.clone())
                .unwrap_or_default()
                .into(),
        };
        let settings = cx.entity().downgrade();
        let scope_menu = button("schedules-scope")
            .outline()
            .w_full()
            .h_8()
            .child(
                row()
                    .min_w_0()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(shown))
                    .child(
                        app_icon("chevron-down")
                            .small()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .pop_menu({
                let scope = scope.clone();
                move |mut menu, _, _| {
                    let choices = std::iter::once((None, say!("未所属").to_owned(), 0)).chain(
                        tree.iter()
                            .map(|(w, depth)| (Some(w.id.clone()), w.name.clone(), *depth)),
                    );
                    for (id, name, depth) in choices {
                        let settings = settings.clone();
                        let checked = id == scope;
                        let label = format!("{}{name}", "　".repeat(depth));
                        menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                            move |_, window, cx| {
                                let _ = settings.update(cx, |this, cx| {
                                    if this.save_open_schedule(window, cx) {
                                        this.show_schedules(id.clone(), cx)
                                    }
                                });
                            },
                        ));
                    }
                    menu
                }
            });
        let add = feel::gloss(
            button("schedule-add")
                .icon(app_icon("plus"))
                .tooltip(say!("定時タスクを追加"))
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.add_schedule(window, cx))),
        );
        let top = row()
            .gap_1()
            .when(picker, |d| {
                d.child(div().w(CONTROL_WIDTH).min_w_0().child(scope_menu))
            })
            .child(div().flex_1())
            .child(add);

        let mut rows = col()
            .id("schedules")
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .overflow_hidden();
        for (ix, s) in list.iter().enumerate() {
            rows = rows.child(self.schedule_row(ix, s, &people, &defaults, cx));
        }
        col()
            .w_full()
            .gap_2()
            .child(top)
            .when(!list.is_empty(), |d| d.child(rows.test_support()))
            .when_some(self.schedules_error.clone(), |d, error| {
                d.child(
                    div()
                        .id("schedules-error")
                        .text_xs()
                        .text_color(theme.danger)
                        .child(error)
                        .test_support(),
                )
            })
            .into_any_element()
    }

    fn schedule_row(
        &self,
        ix: usize,
        s: &Schedule,
        people: &[Person],
        defaults: &malakt_core::TaskDraft,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let open = self.schedule_open.as_deref() == Some(s.id.as_str());
        let id = s.id.clone();
        let group = SharedString::from(format!("schedule-{ix}"));
        let title = if open {
            name_input(
                &self.schedule_title,
                "schedule-title",
                say!("定時タスクのタイトル"),
                &theme,
            )
        } else {
            div()
                .flex_1()
                .min_w(px(96.))
                .truncate()
                .text_sm()
                .when(!s.enabled, |d| d.text_color(theme.muted_foreground))
                .child(s.title.clone())
                .into_any_element()
        };
        let head = row()
            .id(("schedule", ix))
            .aria_expanded(open)
            .flex_1()
            .min_w_0()
            .gap_2()
            .py_1()
            .cursor_pointer()
            .child(fold_mark(
                ("schedule-fold", ix),
                open,
                theme.muted_foreground,
            ))
            .child(title)
            .when(!open, |d| {
                d.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(s.rule.label()),
                )
            })
            .on_click(cx.listener({
                let id = id.clone();
                move |this, _: &ClickEvent, window, cx| {
                    if this.schedule_open.as_deref() == Some(id.as_str())
                        && this
                            .schedule_title
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window)
                    {
                        return;
                    }
                    this.toggle_schedule(&id, window, cx)
                }
            }))
            .test_support();
        let settings = cx.entity().downgrade();
        let enabled = s.enabled;
        let state = button(("schedule-state", ix))
            .ghost()
            .xsmall()
            .label(if enabled {
                say!("有効")
            } else {
                say!("停止"; "state")
            })
            .when(!enabled, |b| b.text_color(theme.muted_foreground))
            .dropdown_caret(true)
            .tooltip(say!("状態"))
            .pop_menu({
                let id = id.clone();
                move |mut menu, _, _| {
                    for (label, on) in [(say!("有効"), true), (say!("停止"; "state"), false)] {
                        let settings = settings.clone();
                        let id = id.clone();
                        menu =
                            menu.item(PopupMenuItem::new(label).checked(on == enabled).on_click(
                                move |_, _, cx| {
                                    let _ = settings.update(cx, |this, cx| {
                                        this.patch_schedule(
                                            &id,
                                            SchedulePatch {
                                                enabled: Some(on),
                                                ..SchedulePatch::default()
                                            },
                                            cx,
                                        )
                                    });
                                },
                            ));
                    }
                    menu
                }
            });
        let delete =
            delete_button(("schedule-delete", ix), open, group.clone()).on_click(cx.listener({
                let id = id.clone();
                move |this, _, _, cx| this.delete_schedule(&id, cx)
            }));
        let line = row()
            .group(group)
            .gap_1()
            .px_3()
            .min_h(px(36.))
            .lit(theme.muted, cx)
            .child(head)
            .child(state)
            .child(feel::gloss(delete));
        col()
            .when(ix > 0, |d| d.border_t_1().border_color(theme.border))
            .when(open, |d| d.bg(theme.accent.opacity(0.4)))
            .child(line)
            .when(open, |d| {
                d.child(self.schedule_fields(s, people, defaults, cx))
            })
            .on_action(
                cx.listener(|this, _: &crate::Dismiss, window, cx| {
                    this.cancel_schedule(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                    this.cancel_schedule(window, cx)
                }),
            )
            .into_any_element()
    }

    fn schedule_fields(
        &self,
        s: &Schedule,
        people: &[Person],
        defaults: &malakt_core::TaskDraft,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let settings = cx.entity().downgrade();
        let id = s.id.clone();
        let store = &crate::db::shared(cx).read(cx).store;
        let workspace = s.workspace_id.as_deref();
        let mut problems: Vec<String> = Vec::new();
        let workspaces: Vec<Workspace> = take(
            &mut problems,
            say!("ワークスペース"; "read"),
            store.workspaces(),
        )
        .unwrap_or_default();
        let files = take(
            &mut problems,
            say!("添付"; "read"),
            store.schedule_files(&s.id),
        )
        .unwrap_or_default();
        let link_defaults: Vec<String> = match workspace {
            Some(w) => take(
                &mut problems,
                say!("ワークスペースの設定"; "read"),
                store.task_defaults(w),
            )
            .map(|d| d.link_workspace_ids)
            .unwrap_or_default(),
            None => Vec::new(),
        };
        let standard = take(
            &mut problems,
            say!("通知の標準"),
            store.due_alert_standard(),
        )
        .unwrap_or_default();
        let time_standard = take(
            &mut problems,
            say!("所要時間の基準の標準"),
            store.time_basis_standard(),
        )
        .unwrap_or_default();
        let scope = match workspace {
            Some(w) => malakt_core::Scope::Workspace(w),
            None => malakt_core::Scope::Unfiled,
        };
        let filter = malakt_core::TaskFilter {
            include_descendants: false,
            open_only: true,
            assignee_id: None,
            query: None,
        };
        let mut parents: Vec<Task> = take(
            &mut problems,
            say!("タスク"; "read"),
            store.tasks(scope, &filter),
        )
        .unwrap_or_default();
        parents.truncate(MAX_PARENTS);
        let parent: Option<Task> = s.task.parent_id.as_deref().and_then(|p| store.task(p).ok());
        let t = s.task.clone();

        let pick: Pick = std::rc::Rc::new({
            let (settings, id) = (settings.clone(), id.clone());
            move |change, cx| {
                let _ = settings.update(cx, |this, cx| {
                    let patch = this.schedule(&id, cx).map(|s| SchedulePatch {
                        rule: change(&s.rule),
                        ..SchedulePatch::default()
                    });
                    if let Some(patch) = patch {
                        this.patch_schedule(&id, patch, cx);
                    }
                });
            }
        });
        let current = s.rule.clone();
        let when = row()
            .gap_2()
            .flex_wrap()
            .child(
                div().flex().child(
                    button("schedule-rule")
                        .accessibility_label(say!("いつ: {value}", value = s.rule.label()))
                        .outline()
                        .small()
                        .child(menu_face("repeat", s.rule.label().into(), cx))
                        .pop_menu(move |menu, window, cx| {
                            repeat_menu(menu, &pick, &current, Some(&current), false, window, cx)
                        }),
                ),
            )
            .when(s.enabled, |d| {
                d.child(
                    div()
                        .id("schedule-next")
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(repeat::next_label(&s.next_at))
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(say!("次に作る日時"))
                                .build(window, cx)
                        }),
                )
            });

        let mut urls = row().w_full().gap_1p5().flex_wrap().items_center();
        for (ix, url) in t.urls.iter().enumerate() {
            let shown = malakt_ai::link::shown(url);
            let tip: SharedString = url.clone().into();
            let remove = url.clone();
            let (settings, id) = (settings.clone(), id.clone());
            urls = urls.child(
                row()
                    .id(("schedule-url", ix))
                    .flex_none()
                    .max_w(px(260.))
                    .gap_1()
                    .items_center()
                    .pl_2()
                    .pr_0p5()
                    .py_0p5()
                    .rounded(feel::md())
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .text_sm()
                    .child(app_icon(shown.icon).small().flex_none())
                    .child(div().min_w_0().truncate().child(shown.label))
                    .child(
                        remove_x(
                            ("schedule-url-remove", ix),
                            say!("URL を外す"),
                            move |_, _, cx| {
                                let remove = remove.clone();
                                let _ = settings.update(cx, |this, cx| {
                                    this.patch_template(&id, cx, |t| {
                                        t.urls.retain(|u| *u != remove)
                                    })
                                });
                            },
                            cx,
                        )
                        .text_color(theme.muted_foreground)
                        .test_support(),
                    )
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .test_support(),
            );
        }
        let urls = urls.child(
            div().w(px(220.)).max_w_full().child(
                Input::new(&self.schedule_inputs.url)
                    .id("schedule-url-input")
                    .aria_label(say!("URL を追加"))
                    .small()
                    .bg(theme.background),
            ),
        );

        let status = button("schedule-status")
            .accessibility_label(say!("状態: {value}", value = t.status.label()))
            .outline()
            .small()
            .child(menu_face(
                crate::render::status_icon(t.status),
                t.status.label().into(),
                cx,
            ))
            .pop_menu({
                let (settings, s) = (settings.clone(), s.clone());
                move |mut menu, _, _| {
                    for status in Status::ALL {
                        menu = menu.item(
                            PopupMenuItem::new(status.label())
                                .checked(s.task.status == status)
                                .on_click(on_patch(settings.clone(), s.id.clone(), move |s| {
                                    task_patch(s, |t| t.status = status)
                                })),
                        );
                    }
                    menu
                }
            });

        let ws_priority = Priority::of(defaults.priority).label();
        let shown_priority: SharedString = match t.priority {
            Some(p) => Priority::of(p).label().into(),
            None => say!("ワークスペースの設定（{value}）", value = ws_priority).into(),
        };
        let priority = button("schedule-priority")
            .accessibility_label(say!("優先度: {shown_priority}", shown_priority))
            .outline()
            .small()
            .child(menu_face("signal-high", shown_priority, cx))
            .pop_menu({
                let (settings, s) = (settings.clone(), s.clone());
                move |mut menu, _, _| {
                    let set = |p: Option<u8>| {
                        on_patch(settings.clone(), s.id.clone(), move |s| {
                            task_patch(s, |t| t.priority = p)
                        })
                    };
                    menu = menu
                        .item(
                            PopupMenuItem::new(say!(
                                "ワークスペースの設定（{value}）",
                                value = ws_priority
                            ))
                            .checked(s.task.priority.is_none())
                            .on_click(set(None)),
                        )
                        .separator();
                    for p in [Priority::High, Priority::Mid, Priority::Low, Priority::None] {
                        menu = menu.item(
                            PopupMenuItem::new(p.label())
                                .checked(s.task.priority.map(Priority::of) == Some(p))
                                .on_click(set(Some(p.value()))),
                        );
                    }
                    menu
                }
            });

        let name_of = |pid: &str| people.iter().find(|p| p.id == pid).map(|p| p.name.clone());
        let names = |ids: &[String]| {
            ids.iter()
                .filter_map(|pid| name_of(pid))
                .collect::<Vec<_>>()
                .join(say!("、"))
        };
        let chosen = names(&s.assignee_ids);
        let shown_people: SharedString = if !chosen.is_empty() {
            chosen.into()
        } else if defaults.assignee_ids.is_empty() {
            say!("なし").into()
        } else {
            say!(
                "ワークスペースの設定（{value}）",
                value = names(&defaults.assignee_ids)
            )
            .into()
        };
        let assignee_menu = button("schedule-assignees")
            .accessibility_label(say!("担当: {shown_people}", shown_people))
            .outline()
            .small()
            .child(menu_face("user", shown_people, cx))
            .pop_menu({
                let (settings, id) = (settings.clone(), id.clone());
                let people: Vec<Person> = people.to_vec();
                let ids = s.assignee_ids.clone();
                move |mut menu, _, _| {
                    for person in &people {
                        let on = ids.contains(&person.id);
                        let pid = person.id.clone();
                        menu = menu.item(
                            PopupMenuItem::new(person.name.clone())
                                .checked(on)
                                .on_click(on_patch(settings.clone(), id.clone(), move |s| {
                                    SchedulePatch {
                                        assignee_ids: Some(with_item(&s.assignee_ids, &pid, !on)),
                                        ..SchedulePatch::default()
                                    }
                                })),
                        );
                    }
                    menu
                }
            });
        let mut assignees = col().gap_1().child(div().flex().child(assignee_menu));
        for (ix, pid) in s.assignee_ids.iter().enumerate() {
            let Some(name) = name_of(pid) else {
                continue;
            };
            let roles = s.roles_of(pid).unwrap_or_default();
            let code = roles
                .iter()
                .map(Role::code)
                .collect::<Vec<_>>()
                .join(say!("・"));
            let role_menu =
                button(("schedule-roles", ix))
                    .accessibility_label(say!("{name} の役: {code}", name, code))
                    .ghost()
                    .xsmall()
                    .child(menu_face("users", code.into(), cx))
                    .pop_menu({
                        let (settings, id, pid) = (settings.clone(), id.clone(), pid.clone());
                        move |mut menu, _, _| {
                            for role in Role::ALL {
                                let on = roles.contains(role);
                                let pid = pid.clone();
                                let patch = move |s: &Schedule| {
                                    if s.roles_of(&pid).is_none() {
                                        return SchedulePatch::default();
                                    }
                                    task_patch(s, |t| t.roles = s.roles_turned(&pid, role, !on))
                                };
                                menu =
                                    menu.item(
                                        PopupMenuItem::new(say!(
                                            "{code}（{role}）",
                                            code = role.code(),
                                            role = role.label()
                                        ))
                                        .checked(on)
                                        .on_click(on_patch(settings.clone(), id.clone(), patch)),
                                    );
                            }
                            menu
                        }
                    });
            assignees = assignees.child(
                row()
                    .gap_2()
                    .items_center()
                    .child(div().text_sm().child(name))
                    .child(role_menu),
            );
        }

        let start = self.offset_menu(s, Offset::Start, cx);
        let due = self.offset_menu(s, Offset::Due, cx);

        let has_due = s.due_days.is_some() || defaults.due.is_some();
        let timed = match s.due_days {
            Some(_) => s.due_time.is_some(),
            None => defaults
                .due
                .as_deref()
                .and_then(malakt_core::time_of)
                .is_some(),
        };
        let alerts = has_due.then(|| {
            let (choices, label): (&'static [u32], fn(u32) -> String) = if timed {
                (&alert::TIMED_CHOICES, alert::timed_label)
            } else {
                (&alert::DATE_CHOICES, alert::date_label)
            };
            let (own, base) = if timed {
                (t.alerts_timed.clone(), standard.timed.clone())
            } else {
                (t.alerts_date.clone(), standard.date.clone())
            };
            let shown: SharedString = match &own {
                Some(values) => alert::summary(values, label).into(),
                None => say!("標準（{value}）", value = alert::summary(&base, label)).into(),
            };
            button("schedule-alerts")
                .accessibility_label(say!("通知: {shown}", shown))
                .outline()
                .small()
                .child(menu_face("bell", shown, cx))
                .pop_menu({
                    let (settings, id) = (settings.clone(), id.clone());
                    move |mut menu, _, _| {
                        let set = |change: Option<(u32, bool)>| {
                            let base = base.clone();
                            on_patch(settings.clone(), id.clone(), move |s| {
                                task_patch(s, |t| {
                                    let own = if timed {
                                        &mut t.alerts_timed
                                    } else {
                                        &mut t.alerts_date
                                    };
                                    *own = change.map(|(value, add)| {
                                        with_item(own.as_ref().unwrap_or(&base), &value, add)
                                    });
                                })
                            })
                        };
                        menu = menu
                            .item(
                                PopupMenuItem::new(say!(
                                    "標準に合わせる（{value}）",
                                    value = alert::summary(&base, label)
                                ))
                                .checked(own.is_none())
                                .on_click(set(None)),
                            )
                            .separator();
                        let chosen = own.as_ref().unwrap_or(&base);
                        for value in choices.iter().copied() {
                            let on = chosen.contains(&value);
                            menu = menu.item(
                                PopupMenuItem::new(label(value))
                                    .checked(on)
                                    .on_click(set(Some((value, !on)))),
                            );
                        }
                        menu
                    }
                })
        });

        let percent = button("schedule-percent")
            .accessibility_label(say!("進捗: {value}%", value = t.percent))
            .outline()
            .small()
            .child(menu_face("gauge", format!("{}%", t.percent).into(), cx))
            .pop_menu({
                let (settings, s) = (settings.clone(), s.clone());
                move |mut menu, _, _| {
                    for value in PERCENTS {
                        menu = menu.item(
                            PopupMenuItem::new(format!("{value}%"))
                                .checked(s.task.percent == value)
                                .on_click(on_patch(settings.clone(), s.id.clone(), move |s| {
                                    task_patch(s, |t| t.percent = value)
                                })),
                        );
                    }
                    menu
                }
            });

        let estimate_input = div()
            .id("schedule-estimate")
            .w(CONTROL_WIDTH)
            .child(
                Input::new(&self.schedule_inputs.estimate)
                    .aria_label(say!("予想工数"))
                    .small(),
            )
            .test_support();

        let inherited = workspace
            .and_then(|w| timing::workspace_basis(&workspaces, w))
            .unwrap_or(time_standard);
        let inherited_text = if workspace.is_some() {
            say!("ワークスペースの設定（{value}）", value = inherited.label())
        } else {
            say!("標準（{value}）", value = inherited.label())
        };
        let shown_basis: SharedString = match t.time_basis {
            Some(b) => b.label().into(),
            None if workspace.is_some() => say!(
                "ワークスペースの設定（{value}）"; "basis",
                value = inherited.label()
            )
            .into(),
            None => say!("標準（{value}）"; "basis", value = inherited.label()).into(),
        };
        let basis = button("schedule-time-basis")
            .accessibility_label(say!("所要時間の基準: {shown_basis}", shown_basis))
            .outline()
            .small()
            .child(menu_face("timer", shown_basis, cx))
            .pop_menu({
                let (settings, s) = (settings.clone(), s.clone());
                move |mut menu, _, _| {
                    let now = s.task.time_basis.unwrap_or(inherited);
                    let set = |start: Option<StartBasis>, end: Option<EndBasis>| {
                        on_patch(settings.clone(), s.id.clone(), move |s| {
                            let now = s.task.time_basis.unwrap_or(inherited);
                            let next =
                                Basis::new(start.unwrap_or(now.start), end.unwrap_or(now.end));
                            let own = start.is_some() || end.is_some();
                            task_patch(s, |t| t.time_basis = own.then_some(next))
                        })
                    };
                    menu = menu.item(
                        PopupMenuItem::new(inherited_text.clone())
                            .checked(s.task.time_basis.is_none())
                            .on_click(set(None, None)),
                    );
                    menu = menu.separator().label(say!("開始"));
                    for start in StartBasis::ALL {
                        menu = menu.item(
                            PopupMenuItem::new(start.label())
                                .checked(s.task.time_basis.is_some() && now.start == start)
                                .on_click(set(Some(start), None)),
                        );
                    }
                    menu = menu.separator().label(say!("完了"));
                    for end in EndBasis::ALL {
                        menu = menu.item(
                            PopupMenuItem::new(end.label())
                                .checked(s.task.time_basis.is_some() && now.end == end)
                                .on_click(set(None, Some(end))),
                        );
                    }
                    menu
                }
            });

        let mut categories = row().w_full().gap_1p5().flex_wrap().items_center();
        match &t.categories {
            None => {
                let text = if defaults.categories.is_empty() {
                    say!("ワークスペースの設定（なし）").to_owned()
                } else {
                    say!(
                        "ワークスペースの設定（{list}）",
                        list = defaults.categories.join(say!("、"))
                    )
                };
                categories = categories.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(text),
                );
            }
            Some(list) => {
                for (ix, c) in list.iter().enumerate() {
                    let value = c.clone();
                    let (settings, id) = (settings.clone(), id.clone());
                    categories = categories.child(
                        row()
                            .id(("schedule-cat", ix))
                            .flex_none()
                            .max_w_full()
                            .gap_0p5()
                            .rounded_full()
                            .bg(theme.secondary)
                            .py_0p5()
                            .pr_0p5()
                            .pl_2p5()
                            .text_sm()
                            .text_color(theme.secondary_foreground)
                            .child(div().min_w_0().truncate().child(c.clone()))
                            .child(
                                remove_x(
                                    ("schedule-cat-remove", ix),
                                    say!("ラベル「{c}」を外す", c),
                                    move |_, _, cx| {
                                        let value = value.clone();
                                        let _ = settings.update(cx, |this, cx| {
                                            this.patch_template(&id, cx, |t| {
                                                if let Some(list) = &mut t.categories {
                                                    list.retain(|c| *c != value);
                                                }
                                            })
                                        });
                                    },
                                    cx,
                                )
                                .test_support(),
                            )
                            .test_support(),
                    );
                }
                categories = categories.child(feel::gloss(
                    button("schedule-cat-reset")
                        .label(say!("ワークスペースの設定に戻す"))
                        .ghost()
                        .xsmall()
                        .on_click(cx.listener({
                            let id = id.clone();
                            move |this, _, _, cx| {
                                this.patch_template(&id, cx, |t| t.categories = None);
                            }
                        })),
                ));
            }
        }
        let categories = categories.child(
            div().w(px(168.)).child(
                Input::new(&self.schedule_inputs.category)
                    .id("schedule-category-input")
                    .aria_label(say!("ラベルを追加"))
                    .small()
                    .bg(theme.background),
            ),
        );

        let shown_parent: SharedString = match (&t.parent_id, &parent) {
            (None, _) => say!("なし").into(),
            (Some(_), Some(p)) => p.title.clone().into(),
            (Some(_), None) => say!("（消したタスク）").into(),
        };
        let parent_menu = button("schedule-parent")
            .accessibility_label(say!("親タスク: {shown_parent}", shown_parent))
            .outline()
            .small()
            .child(menu_face("list-tree", shown_parent, cx))
            .pop_menu({
                let (settings, s) = (settings.clone(), s.clone());
                move |mut menu, _, _| {
                    menu = menu.item(
                        PopupMenuItem::new(say!("なし"))
                            .checked(s.task.parent_id.is_none())
                            .on_click(on_patch(settings.clone(), s.id.clone(), |s| {
                                task_patch(s, |t| t.parent_id = None)
                            })),
                    );
                    if !parents.is_empty() {
                        menu = menu.separator();
                    }
                    for p in &parents {
                        let pid = p.id.clone();
                        menu = menu.item(
                            PopupMenuItem::new(p.title.clone())
                                .checked(s.task.parent_id.as_deref() == Some(p.id.as_str()))
                                .on_click(on_patch(settings.clone(), s.id.clone(), move |s| {
                                    task_patch(s, |t| t.parent_id = Some(pid.clone()))
                                })),
                        );
                    }
                    menu
                }
            });

        let ws_name = |wid: &str| {
            workspaces
                .iter()
                .find(|w| w.id == wid)
                .map(|w| w.name.clone())
        };
        let ws_names = |ids: &[String]| {
            let list: Vec<String> = ids.iter().filter_map(|w| ws_name(w)).collect();
            if list.is_empty() {
                say!("なし").to_owned()
            } else {
                list.join(say!("、"))
            }
        };
        let shown_links: SharedString = match &t.linked_workspace_ids {
            Some(ids) => ws_names(ids).into(),
            None => say!(
                "ワークスペースの設定（{value}）",
                value = ws_names(&link_defaults)
            )
            .into(),
        };
        let links = workspace.map(|own| {
            let tree = super::skills::workspace_tree(&workspaces);
            let own = own.to_owned();
            button("schedule-links")
                .accessibility_label(say!("同期先: {shown_links}", shown_links))
                .outline()
                .small()
                .child(menu_face("folders", shown_links, cx))
                .pop_menu({
                    let (settings, s) = (settings.clone(), s.clone());
                    let defaults = link_defaults.clone();
                    let label = say!(
                        "ワークスペースの設定（{value}）",
                        value = ws_names(&link_defaults)
                    );
                    move |mut menu, _, _| {
                        menu = menu
                            .item(
                                PopupMenuItem::new(label.clone())
                                    .checked(s.task.linked_workspace_ids.is_none())
                                    .on_click(on_patch(settings.clone(), s.id.clone(), |s| {
                                        task_patch(s, |t| t.linked_workspace_ids = None)
                                    })),
                            )
                            .separator();
                        let current = s.task.linked_workspace_ids.as_ref().unwrap_or(&defaults);
                        for (w, depth) in tree.iter().filter(|(w, _)| w.id != own) {
                            let on = current.contains(&w.id);
                            let (link, defaults) = (w.id.clone(), defaults.clone());
                            menu = menu.item(
                                PopupMenuItem::new(format!("{}{}", "　".repeat(*depth), w.name))
                                    .checked(on)
                                    .on_click(on_patch(settings.clone(), s.id.clone(), move |s| {
                                        let now = s.task.linked_workspace_ids.as_ref();
                                        let next = with_item(now.unwrap_or(&defaults), &link, !on);
                                        task_patch(s, |t| t.linked_workspace_ids = Some(next))
                                    })),
                            );
                        }
                        menu
                    }
                })
        });

        let description = div()
            .id("schedule-description")
            .flex_1()
            .min_w_0()
            .child(
                Textarea::new(&self.schedule_inputs.description)
                    .aria_label(say!("説明"))
                    .small()
                    .bg(theme.background),
            )
            .test_support();

        let mut subtasks = col().w_full().gap_1();
        for (ix, title) in t.subtasks.iter().enumerate() {
            let (settings, id) = (settings.clone(), id.clone());
            subtasks = subtasks.child(
                row()
                    .gap_2()
                    .items_center()
                    .child(
                        app_icon("circle")
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(title.clone()),
                    )
                    .child(
                        remove_x(
                            ("schedule-sub-remove", ix),
                            say!("サブタスク「{title}」を外す", title),
                            move |_, _, cx| {
                                let _ = settings.update(cx, |this, cx| {
                                    this.patch_template(&id, cx, |t| {
                                        if ix < t.subtasks.len() {
                                            t.subtasks.remove(ix);
                                        }
                                    })
                                });
                            },
                            cx,
                        )
                        .test_support(),
                    ),
            );
        }
        let subtasks = subtasks.child(
            Input::new(&self.schedule_inputs.subtask)
                .id("schedule-subtask-input")
                .aria_label(say!("サブタスクを追加"))
                .small()
                .bg(theme.background),
        );

        let mut attachments = col().w_full().gap_1();
        for (ix, f) in files.iter().enumerate() {
            let file_id = f.id.clone();
            attachments = attachments.child(
                row()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(f.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(malakt_core::view::format_bytes(f.size)),
                    )
                    .child(feel::gloss(
                        button(("schedule-file-remove", ix))
                            .label(say!("外す"))
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let file_id = file_id.clone();
                                this.write_schedules(cx, |s| s.delete_schedule_file(&file_id));
                            })),
                    )),
            );
        }
        let attachments = attachments.child(
            row().child(feel::gloss(
                button("schedule-attach")
                    .icon(app_icon("paperclip"))
                    .label(say!("ファイルを添付"))
                    .ghost()
                    .xsmall()
                    .loading(self.schedule_attaching > 0)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.attach_schedule_files(window, cx)),
                    ),
            )),
        );

        let ai = div()
            .id("schedule-ai")
            .flex_1()
            .min_w_0()
            .child(
                Textarea::new(&self.schedule_ai)
                    .aria_label(say!("AI への指示"))
                    .small()
                    .bg(theme.background),
            )
            .test_support();
        col()
            .id("schedule-fields")
            .gap_2()
            .rounded(feel::md())
            .drag_over::<ExternalPaths>(crate::render::drop_tint)
            .on_drop(cx.listener({
                let id = s.id.clone();
                move |this, paths: &ExternalPaths, _, cx| {
                    this.attach_schedule_paths(&id, paths.paths(), cx);
                }
            }))
            .drag_over::<ExternalText>(crate::render::text_tint)
            .on_drop(cx.listener(|this, text: &ExternalText, _, cx| {
                this.drop_schedule_urls(text.text(), cx);
            }))
            .px_3()
            .pb_3()
            .pt_1()
            .child(field(say!("いつ"), when, cx))
            .child(field("URL", urls, cx))
            .child(field(say!("状態"), status, cx))
            .child(field(say!("優先度"), priority, cx))
            .child(field(say!("担当"), assignees, cx))
            .child(field(say!("開始日"), start, cx))
            .child(field(say!("期限"), due, cx))
            .when_some(alerts, |d, menu| d.child(field(say!("通知"), menu, cx)))
            .child(field(say!("進捗"), percent, cx))
            .child(field(say!("予想工数"), estimate_input, cx))
            .child(field(say!("所要時間"), basis, cx))
            .child(field(say!("ラベル"), categories, cx))
            .child(field(say!("親タスク"), parent_menu, cx))
            .when_some(links, |d, menu| d.child(field(say!("同期先"), menu, cx)))
            .child(field(say!("説明"), description, cx))
            .child(field(say!("サブタスク"), subtasks, cx))
            .child(field(say!("添付"), attachments, cx))
            .child(field(say!("AI への指示"), ai, cx))
            .when(!problems.is_empty(), |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(problems.join(say!("、"))),
                )
            })
            .test_support()
    }

    fn offset_menu(&self, s: &Schedule, which: Offset, cx: &mut Context<Self>) -> AnyElement {
        let settings = cx.entity().downgrade();
        let store = &crate::db::shared(cx).read(cx).store;
        let ws_due = which == Offset::Due
            && store
                .draft_for(s.workspace_id.as_deref(), "")
                .is_ok_and(|d| d.due.is_some());
        let (days, time, label, icon, key) = match which {
            Offset::Start => (
                s.task.start_days,
                s.task.start_time.clone(),
                s.start_label(),
                "calendar-arrow-up",
                "schedule-start",
            ),
            Offset::Due => (
                s.due_days,
                s.due_time.clone(),
                s.due_label(),
                "calendar",
                "schedule-due",
            ),
        };
        let none_label = if ws_due {
            say!("ワークスペースの設定")
        } else {
            say!("なし")
        };
        let shown: SharedString = label.unwrap_or_else(|| none_label.to_owned()).into();
        let name = match which {
            Offset::Start => say!("開始日"),
            Offset::Due => say!("期限"),
        };
        let patch = move |s: &Schedule, days: Option<Option<i64>>, time: Option<Option<String>>| {
            match which {
                Offset::Due => SchedulePatch {
                    due_days: days,
                    due_time: time,
                    ..SchedulePatch::default()
                },
                Offset::Start => task_patch(s, |t| {
                    if let Some(days) = days {
                        t.start_days = days;
                    }
                    if let Some(time) = time {
                        t.start_time = time;
                    }
                }),
            }
        };
        div()
            .flex()
            .child(
                button(key)
                    .accessibility_label(format!("{name}: {shown}"))
                    .outline()
                    .small()
                    .child(menu_face(icon, shown, cx))
                    .pop_menu({
                        let id = s.id.clone();
                        move |mut menu, window, cx| {
                            let set = |days: Option<i64>| {
                                on_patch(settings.clone(), id.clone(), move |s| {
                                    patch(s, Some(days), None)
                                })
                            };
                            menu = menu.item(
                                PopupMenuItem::new(none_label)
                                    .checked(days.is_none())
                                    .on_click(set(None)),
                            );
                            menu = menu.separator();
                            for n in DUE_DAYS {
                                menu = menu.item(
                                    PopupMenuItem::new(due_days_label(n))
                                        .checked(days == Some(n))
                                        .on_click(set(Some(n))),
                                );
                            }
                            if days.is_none() {
                                return menu;
                            }
                            let (settings, id, time) = (settings.clone(), id.clone(), time.clone());
                            menu.separator().submenu(
                                say!("時刻"),
                                window,
                                cx,
                                move |mut menu, _, _| {
                                    let set = |time: Option<String>| {
                                        on_patch(settings.clone(), id.clone(), move |s| {
                                            patch(s, None, Some(time.clone()))
                                        })
                                    };
                                    menu = menu.item(
                                        PopupMenuItem::new(say!("なし"))
                                            .checked(time.is_none())
                                            .on_click(set(None)),
                                    );
                                    for hour in DUE_HOURS {
                                        let value = format!("{hour:02}:00");
                                        menu = menu.item(
                                            PopupMenuItem::new(format!("{hour}:00"))
                                                .checked(time.as_deref() == Some(value.as_str()))
                                                .on_click(set(Some(value))),
                                        );
                                    }
                                    menu
                                },
                            )
                        }
                    }),
            )
            .into_any_element()
    }

    fn patch_template(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Template),
    ) -> bool {
        let Some(s) = self.schedule(id, cx) else {
            return false;
        };
        self.patch_schedule(id, task_patch(&s, f), cx)
    }
}
