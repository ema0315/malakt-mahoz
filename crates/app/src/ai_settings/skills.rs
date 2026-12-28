use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::folders::{is_folder, FolderSkill};
use malakt_core::skills::{read_skill_files, AiSkill, Preset, SkillPatch};
use malakt_core::{Store, Workspace};
use malakt_words::{say, tell};

use super::{
    col, delete_button, fold_mark, name_input, name_label, newer, px, row, AiSettings,
    CONTROL_WIDTH,
};
use crate::feel::{self, Lit};
use crate::render::app_icon;

pub(super) fn workspace_tree(all: &[Workspace]) -> Vec<(Workspace, usize)> {
    fn walk(
        all: &[Workspace],
        parent: Option<&str>,
        depth: usize,
        out: &mut Vec<(Workspace, usize)>,
    ) {
        let mut children: Vec<&Workspace> = all
            .iter()
            .filter(|w| w.parent_id.as_deref() == parent)
            .collect();
        children.sort_by_key(|w| w.position);
        for w in children {
            out.push((w.clone(), depth));
            walk(all, Some(&w.id), depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(all, None, 0, &mut out);
    out
}

#[derive(Default)]
pub(super) struct Loaded {
    name: String,
    about: String,
    body: String,
}

impl AiSettings {
    pub fn show_skills(&mut self, scope: Option<String>, cx: &mut Context<Self>) {
        if self.skills_scope != scope {
            self.skills_scope = scope;
            self.skill_open = None;
        }
        self.skills_error = None;
        crate::skill_folders::refresh(cx);
        cx.notify();
    }

    fn write_skills<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Store) -> malakt_core::Result<R>,
    ) -> Option<R> {
        let result = crate::db::shared(cx).update(cx, |db, cx| {
            let result = db.store.undo_mark().and_then(|()| f(&mut db.store));
            let marked = db.store.undo_mark();
            cx.notify();
            result.and_then(|value| marked.map(|()| value))
        });
        match result {
            Ok(value) => {
                self.skills_error = None;
                cx.notify();
                Some(value)
            }
            Err(error) => {
                self.skills_error = Some(error.to_string().into());
                cx.notify();
                None
            }
        }
    }

    fn skill(&self, id: &str, cx: &App) -> Option<AiSkill> {
        crate::db::shared(cx).read(cx).store.ai_skill(id).ok()
    }

    pub fn add_skill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_open_skill(cx) {
            return;
        }
        let scope = self.skills_scope.clone();
        let Some(skill) = self.write_skills(cx, |s| s.create_ai_skill(scope.as_deref(), "", ""))
        else {
            return;
        };
        self.open_skill_now(&skill, window, cx);
        let input = self.skill_name.clone();
        cx.defer_in(window, move |this, window, cx| {
            if this.skill_open.is_none() {
                return;
            }
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        });
    }

    fn choose_skill_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(say!("取り込む").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match chosen.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.skills_error = Some(
                            say!("ファイルを選ぶ画面を開けませんでした。{error}", error).into(),
                        );
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| this.import_skill_files(&paths, cx));
        })
        .detach();
    }

    pub fn import_skill_files(&mut self, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        if !self.save_open_skill(cx) {
            return;
        }
        let scope = self.skills_scope.clone();
        let paths = paths.to_vec();
        let read = cx
            .background_executor()
            .spawn(async move { read_skill_files(&paths) });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                this.write_skills(cx, |s| s.add_read_ai_skills(scope.as_deref(), read?));
            });
        })
        .detach();
    }

    pub fn restore_default_skill(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if self.save_open_skill(cx) {
            self.write_skills(cx, |s| s.restore_default_ai_skill(key));
        }
    }

    fn open_skill_now(&mut self, skill: &AiSkill, window: &mut Window, cx: &mut Context<Self>) {
        self.skill_open = Some(skill.id.clone());
        let (name, body) = (skill.shown_name().to_owned(), skill.body.clone());
        let about = skill.shown_description().to_owned();
        self.skill_loaded = Loaded {
            name: name.clone(),
            about: about.clone(),
            body: body.clone(),
        };
        self.skill_about
            .update(cx, |s, cx| s.set_value(about, window, cx));
        self.skill_name
            .update(cx, |s, cx| s.set_value(name, window, cx));
        self.skill_body
            .update(cx, |s, cx| s.set_value(body, window, cx));
        cx.notify();
    }

    pub fn toggle_skill(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let same = self.skill_open.as_deref() == Some(id);
        if !self.save_open_skill(cx) {
            return;
        }
        if same {
            self.skill_open = None;
            cx.notify();
            return;
        }
        if is_folder(id) {
            self.skill_open = Some(id.to_owned());
            cx.notify();
        } else if let Some(skill) = self.skill(id, cx) {
            self.open_skill_now(&skill, window, cx);
        }
    }

    pub(super) fn save_open_skill(&mut self, cx: &mut Context<Self>) -> bool {
        self.save_skill_name(cx) && self.save_skill_about(cx) && self.save_skill_body(cx)
    }

    pub(super) fn save_skill_name(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(skill) = self.skill_open.clone().and_then(|id| self.skill(&id, cx)) else {
            return true;
        };
        let name = self.skill_name.read(cx).value().trim().to_owned();
        if name.is_empty() || name == skill.shown_name() || name == self.skill_loaded.name.trim() {
            return true;
        }
        let patch = SkillPatch {
            name: Some(name.clone()),
            ..SkillPatch::default()
        };
        let saved = self.set_skill(&skill.id, patch, cx);
        if saved {
            self.skill_loaded.name = name;
        }
        saved
    }

    pub(super) fn save_skill_about(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(skill) = self.skill_open.clone().and_then(|id| self.skill(&id, cx)) else {
            return true;
        };
        let about = self.skill_about.read(cx).value().trim().to_owned();
        if about == skill.shown_description() || about == self.skill_loaded.about.trim() {
            return true;
        }
        let patch = SkillPatch {
            description: Some(about.clone()),
            ..SkillPatch::default()
        };
        let saved = self.set_skill(&skill.id, patch, cx);
        if saved {
            self.skill_loaded.about = about;
        }
        saved
    }

    pub(super) fn save_skill_body(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(skill) = self.skill_open.clone().and_then(|id| self.skill(&id, cx)) else {
            return true;
        };
        let body = self.skill_body.read(cx).value().to_string();
        if body.trim() == skill.body || body.trim() == self.skill_loaded.body.trim() {
            return true;
        }
        let patch = SkillPatch {
            body: Some(body.clone()),
            ..SkillPatch::default()
        };
        let saved = self.set_skill(&skill.id, patch, cx);
        if saved {
            self.skill_loaded.body = body;
        }
        saved
    }

    pub(super) fn reload_open_skill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(skill) = self.skill_open.clone().and_then(|id| self.skill(&id, cx)) else {
            return;
        };
        let shown = self.skill_name.read(cx).value();
        let name = skill.shown_name().to_owned();
        if let Some(name) = newer(&shown, &mut self.skill_loaded.name, name) {
            self.skill_name
                .update(cx, |s, cx| s.set_value(name, window, cx));
        }
        let shown = self.skill_about.read(cx).value();
        let about = skill.shown_description().to_owned();
        if let Some(about) = newer(&shown, &mut self.skill_loaded.about, about) {
            self.skill_about
                .update(cx, |s, cx| s.set_value(about, window, cx));
        }
        let shown = self.skill_body.read(cx).value();
        if let Some(body) = newer(&shown, &mut self.skill_loaded.body, skill.body) {
            self.skill_body
                .update(cx, |s, cx| s.set_value(body, window, cx));
        }
    }

    pub fn cancel_skill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_keys(window, cx);
        let Some(id) = self.skill_open.take() else {
            cx.propagate();
            return;
        };
        if let Some(skill) = self.skill(&id, cx) {
            let name = skill.shown_name().to_owned();
            self.skill_name
                .update(cx, |s, cx| s.set_value(name, window, cx));
            let about = skill.shown_description().to_owned();
            self.skill_about
                .update(cx, |s, cx| s.set_value(about, window, cx));
            self.skill_body
                .update(cx, |s, cx| s.set_value(skill.body, window, cx));
        }
        self.skills_error = None;
        cx.notify();
    }

    fn set_skill(&mut self, id: &str, patch: SkillPatch, cx: &mut Context<Self>) -> bool {
        let id = id.to_owned();
        self.write_skills(cx, |s| s.update_ai_skill(&id, &patch))
            .is_some()
    }

    fn delete_skill(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.skill_open.as_deref() == Some(id) {
            self.skill_open = None;
        }
        let id = id.to_owned();
        self.write_skills(cx, |s| s.delete_ai_skill(&id));
    }

    pub fn skills_editor(&self, picker: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let store = &crate::db::shared(cx).read(cx).store;
        let scope = self.skills_scope.clone();
        let loaded = store.workspaces().and_then(|all| {
            let folders = match &scope {
                None => store.folder_skills()?,
                Some(_) => Vec::new(),
            };
            Ok((all, store.ai_skills(scope.as_deref())?, folders))
        });
        let lost = match &scope {
            None => store.missing_default_ai_skills().unwrap_or_default(),
            Some(_) => Vec::new(),
        };
        let (workspaces, skills, folders) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                return div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(say!("スキルを読めませんでした: {error}", error))
                    .into_any_element();
            }
        };
        let scope = scope.filter(|id| workspaces.iter().any(|w| &w.id == id));
        let tree = workspace_tree(&workspaces);
        let shown: SharedString = match &scope {
            None => say!("すべてのワークスペース").into(),
            Some(id) => tree
                .iter()
                .find(|(w, _)| &w.id == id)
                .map(|(w, _)| w.name.clone())
                .unwrap_or_default()
                .into(),
        };
        let settings = cx.entity().downgrade();
        let scope_menu = button("ai-skills-scope")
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
                    let choices =
                        std::iter::once((None, say!("すべてのワークスペース").to_owned(), 0))
                            .chain(
                                tree.iter()
                                    .map(|(w, depth)| (Some(w.id.clone()), w.name.clone(), *depth)),
                            );
                    for (id, name, depth) in choices {
                        let settings = settings.clone();
                        let checked = id == scope;
                        let label = format!("{}{name}", "　".repeat(depth));
                        menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                            move |_, _, cx| {
                                let _ = settings.update(cx, |this, cx| {
                                    if this.save_open_skill(cx) {
                                        this.show_skills(id.clone(), cx)
                                    }
                                });
                            },
                        ));
                    }
                    menu
                }
            });
        let add = feel::gloss(
            button("ai-skill-add")
                .icon(app_icon("plus"))
                .tooltip(say!("スキルを追加"))
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.add_skill(window, cx))),
        );
        let import = feel::gloss(
            button("ai-skill-import")
                .icon(app_icon("upload"))
                .label(say!("ファイルから取り込む"))
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.choose_skill_files(window, cx))),
        );
        let top = row()
            .gap_1()
            .when(picker, |d| {
                d.child(div().w(CONTROL_WIDTH).min_w_0().child(scope_menu))
            })
            .child(div().flex_1())
            .child(import)
            .child(add);

        let mut list = col()
            .id("ai-skills")
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .overflow_hidden();
        for (ix, skill) in skills.iter().enumerate() {
            list = list.child(self.skill_row(ix, skill, cx));
        }
        for (ix, one) in folders.iter().enumerate() {
            list = list.child(self.folder_skill_row(ix, skills.len() + ix > 0, one, cx));
        }
        for (ix, preset) in lost.iter().enumerate() {
            list = list.child(self.lost_skill_row(
                ix,
                skills.len() + folders.len() + ix > 0,
                preset,
                cx,
            ));
        }
        col()
            .id("ai-skills-drop")
            .w_full()
            .gap_2()
            .drag_over::<ExternalPaths>(crate::render::drop_tint)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.import_skill_files(paths.paths(), cx)
            }))
            .child(top)
            .when(
                !(skills.is_empty() && folders.is_empty() && lost.is_empty()),
                |d| d.child(list.test_support()),
            )
            .when_some(self.skills_error.clone(), |d, error| {
                d.child(
                    div()
                        .id("ai-skills-error")
                        .text_xs()
                        .text_color(theme.danger)
                        .child(error)
                        .test_support(),
                )
            })
            .test_support()
            .into_any_element()
    }

    fn lost_skill_row(
        &self,
        ix: usize,
        lined: bool,
        preset: &'static Preset,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let restore = button(("ai-skill-restore", ix))
            .icon(app_icon("rotate-ccw"))
            .tooltip(say!("戻す"))
            .ghost()
            .xsmall()
            .on_click(
                cx.listener(move |this, _, _, cx| this.restore_default_skill(preset.key, cx)),
            );
        let head = row()
            .flex_1()
            .min_w_0()
            .gap_2()
            .py_1()
            .child(
                div()
                    .flex_none()
                    .child(app_icon("trash").small().text_color(theme.muted_foreground)),
            )
            .child(name_label(
                tell(preset.name).to_owned(),
                false,
                theme.muted_foreground,
            ));
        let line = row()
            .id(("ai-skill-lost", ix))
            .gap_1()
            .px_3()
            .min_h(px(36.))
            .child(head)
            .child(feel::gloss(restore))
            .test_support();
        col()
            .when(lined, |d| d.border_t_1().border_color(theme.border))
            .child(line)
            .into_any_element()
    }

    fn switch(&self, id: impl Into<ElementId>, skill: &AiSkill, cx: &mut Context<Self>) -> Switch {
        let key = skill.id.clone();
        Switch::new(id)
            .small()
            .relative()
            .top(px(4.))
            .checked(skill.enabled)
            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                let patch = SkillPatch {
                    enabled: Some(*on),
                    ..SkillPatch::default()
                };
                this.set_skill(&key, patch, cx);
            }))
    }

    fn folder_skill_row(
        &self,
        ix: usize,
        lined: bool,
        one: &FolderSkill,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let skill = &one.skill;
        let id = skill.id.clone();
        let open = self.skill_open.as_deref() == Some(id.as_str());
        let head = row()
            .id(("ai-folder-skill", ix))
            .flex_1()
            .min_w_0()
            .gap_2()
            .py_1()
            .cursor_pointer()
            .child(fold_mark(
                ("ai-folder-skill-fold", ix),
                open,
                theme.muted_foreground,
            ))
            .child(
                div().flex_none().child(
                    app_icon("folder")
                        .small()
                        .text_color(theme.muted_foreground),
                ),
            )
            .child(name_label(
                skill.name.clone(),
                skill.enabled,
                theme.muted_foreground,
            ))
            .on_click(cx.listener(move |this, _, window, cx| this.toggle_skill(&id, window, cx)))
            .test_support();
        let line = row()
            .gap_1()
            .px_3()
            .min_h(px(36.))
            .lit(theme.muted, cx)
            .child(head)
            .child(self.switch(("ai-folder-skill-on", ix), skill, cx))
            .child(div().flex_none().size_5());
        let words = || div().w_full().text_sm();
        col()
            .when(lined, |d| d.border_t_1().border_color(theme.border))
            .when(open, |d| d.bg(theme.accent.opacity(0.4)))
            .child(line)
            .when(open, |d| {
                d.child(
                    col()
                        .id("ai-folder-skill-body")
                        .px_3()
                        .pb_3()
                        .gap_2()
                        .max_h(px(300.))
                        .overflow_y_scroll()
                        .child(
                            div()
                                .w_full()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(one.shown.clone()),
                        )
                        .when(!skill.description.is_empty(), |d| {
                            d.child(words().child(skill.description.clone()))
                        })
                        .when(!skill.body.is_empty(), |d| {
                            d.child(words().child(skill.body.clone()))
                        })
                        .test_support(),
                )
            })
            .into_any_element()
    }

    fn skill_row(&self, ix: usize, skill: &AiSkill, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let open = self.skill_open.as_deref() == Some(skill.id.as_str());
        let id = skill.id.clone();
        let group = SharedString::from(format!("ai-skill-{ix}"));
        let name = if open {
            name_input(
                &self.skill_name,
                "ai-skill-name",
                say!("スキルの名前"),
                &theme,
            )
        } else {
            name_label(
                skill.shown_name().to_owned(),
                skill.enabled,
                theme.muted_foreground,
            )
        };
        let head = row()
            .id(("ai-skill", ix))
            .flex_1()
            .min_w_0()
            .gap_2()
            .py_1()
            .cursor_pointer()
            .child(fold_mark(
                ("ai-skill-fold", ix),
                open,
                theme.muted_foreground,
            ))
            .child(name)
            .on_click(cx.listener({
                let id = id.clone();
                move |this, _: &ClickEvent, window, cx| {
                    if this.skill_open.as_deref() == Some(id.as_str())
                        && this.skill_name.read(cx).focus_handle(cx).is_focused(window)
                    {
                        return;
                    }
                    this.toggle_skill(&id, window, cx)
                }
            }))
            .test_support();
        let on = self.switch(("ai-skill-on", ix), skill, cx);
        let delete =
            delete_button(("ai-skill-delete", ix), open, group.clone()).on_click(cx.listener({
                let id = id.clone();
                move |this, _, _, cx| this.delete_skill(&id, cx)
            }));
        let line = row()
            .group(group)
            .gap_1()
            .px_3()
            .min_h(px(36.))
            .lit(theme.muted, cx)
            .child(head)
            .child(on)
            .child(feel::gloss(delete));
        col()
            .when(ix > 0, |d| d.border_t_1().border_color(theme.border))
            .when(open, |d| d.bg(theme.accent.opacity(0.4)))
            .child(line)
            .when(open, |d| {
                d.child(
                    div().px_3().pb_2().child(
                        Input::new(&self.skill_about)
                            .id("ai-skill-about")
                            .aria_label(say!("使うとき"))
                            .text_sm()
                            .bg(theme.background),
                    ),
                )
                .child(
                    div()
                        .id("ai-skill-body")
                        .px_3()
                        .pb_3()
                        .child(
                            Textarea::new(&self.skill_body)
                                .h(px(200.))
                                .bg(theme.background),
                        )
                        .test_support(),
                )
            })
            .on_action(
                cx.listener(|this, _: &crate::Dismiss, window, cx| this.cancel_skill(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                    this.cancel_skill(window, cx)
                }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::workspace_tree;
    use malakt_core::Store;

    #[test]
    fn workspaces_are_listed_parent_first() {
        let mut store = Store::open_in_memory().unwrap();
        let work = store.create_workspace(None, "仕事").unwrap();
        store.create_workspace(None, "家").unwrap();
        store.create_workspace(Some(&work.id), "チーム").unwrap();
        let tree: Vec<(String, usize)> = workspace_tree(&store.workspaces().unwrap())
            .into_iter()
            .map(|(w, depth)| (w.name, depth))
            .collect();
        assert_eq!(
            tree,
            vec![
                ("仕事".to_owned(), 0),
                ("チーム".to_owned(), 1),
                ("家".to_owned(), 0)
            ]
        );
    }
}
