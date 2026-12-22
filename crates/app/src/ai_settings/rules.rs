use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::rules::{AiRule, Apply, Preset, RulePatch};
use malakt_core::{Store, Workspace};

use super::{
    col, delete_button, fold_mark, name_input, name_label, px, row, AiSettings, CONTROL_WIDTH,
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

impl AiSettings {
    pub fn show_rules(&mut self, scope: Option<String>, cx: &mut Context<Self>) {
        if self.rules_scope != scope {
            self.rules_scope = scope;
            self.rule_open = None;
        }
        self.rules_error = None;
        cx.notify();
    }

    fn write_rules<R>(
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
                self.rules_error = None;
                cx.notify();
                Some(value)
            }
            Err(error) => {
                self.rules_error = Some(error.to_string().into());
                cx.notify();
                None
            }
        }
    }

    fn rule(&self, id: &str, cx: &App) -> Option<AiRule> {
        crate::db::shared(cx).read(cx).store.ai_rule(id).ok()
    }

    pub fn add_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_open_rule(cx);
        let scope = self.rules_scope.clone();
        let Some(rule) = self.write_rules(cx, |s| s.create_ai_rule(scope.as_deref(), "", ""))
        else {
            return;
        };
        self.open_rule_now(&rule, window, cx);
        let input = self.rule_name.clone();
        cx.defer_in(window, move |this, window, cx| {
            if this.rule_open.is_none() {
                return;
            }
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        });
    }

    pub fn restore_default_rule(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.save_open_rule(cx);
        self.write_rules(cx, |s| s.restore_default_ai_rule(key));
    }

    fn open_rule_now(&mut self, rule: &AiRule, window: &mut Window, cx: &mut Context<Self>) {
        self.rule_open = Some(rule.id.clone());
        let (name, body) = (rule.name.clone(), rule.body.clone());
        self.rule_loaded = (name.clone(), body.clone());
        self.rule_name
            .update(cx, |s, cx| s.set_value(name, window, cx));
        self.rule_body
            .update(cx, |s, cx| s.set_value(body, window, cx));
        cx.notify();
    }

    pub fn toggle_rule(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let same = self.rule_open.as_deref() == Some(id);
        self.save_open_rule(cx);
        if same {
            self.rule_open = None;
            cx.notify();
            return;
        }
        if let Some(rule) = self.rule(id, cx) {
            self.open_rule_now(&rule, window, cx);
        }
    }

    pub(super) fn save_open_rule(&mut self, cx: &mut Context<Self>) {
        self.save_rule_name(cx);
        self.save_rule_body(cx);
    }

    pub(super) fn save_rule_name(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.rule_open.clone() else {
            return;
        };
        let Some(rule) = self.rule(&id, cx) else {
            return;
        };
        let name = self.rule_name.read(cx).value().trim().to_owned();
        if name.is_empty() || name == rule.name || name == self.rule_loaded.0.trim() {
            return;
        }
        self.rule_loaded.0 = name.clone();
        self.write_rules(cx, |s| {
            s.update_ai_rule(
                &id,
                &RulePatch {
                    name: Some(name),
                    ..RulePatch::default()
                },
            )
        });
    }

    pub(super) fn save_rule_body(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.rule_open.clone() else {
            return;
        };
        let Some(rule) = self.rule(&id, cx) else {
            return;
        };
        let body = self.rule_body.read(cx).value().to_string();
        if body.trim() == rule.body || body.trim() == self.rule_loaded.1.trim() {
            return;
        }
        self.rule_loaded.1 = body.clone();
        self.write_rules(cx, |s| {
            s.update_ai_rule(
                &id,
                &RulePatch {
                    body: Some(body),
                    ..RulePatch::default()
                },
            )
        });
    }

    pub(super) fn reload_open_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rule) = self.rule_open.clone().and_then(|id| self.rule(&id, cx)) else {
            return;
        };
        if self.rule_name.read(cx).value().trim() == self.rule_loaded.0.trim()
            && rule.name != self.rule_loaded.0.trim()
        {
            self.rule_loaded.0 = rule.name.clone();
            self.rule_name
                .update(cx, |s, cx| s.set_value(rule.name, window, cx));
        }
        if self.rule_body.read(cx).value().trim() == self.rule_loaded.1.trim()
            && rule.body != self.rule_loaded.1.trim()
        {
            self.rule_loaded.1 = rule.body.clone();
            self.rule_body
                .update(cx, |s, cx| s.set_value(rule.body, window, cx));
        }
    }

    pub fn cancel_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_keys(window, cx);
        let Some(id) = self.rule_open.take() else {
            cx.propagate();
            return;
        };
        if let Some(rule) = self.rule(&id, cx) {
            self.rule_name
                .update(cx, |s, cx| s.set_value(rule.name, window, cx));
            self.rule_body
                .update(cx, |s, cx| s.set_value(rule.body, window, cx));
        }
        self.rules_error = None;
        cx.notify();
    }

    fn set_rule(&mut self, id: &str, patch: RulePatch, cx: &mut Context<Self>) {
        let id = id.to_owned();
        self.write_rules(cx, |s| s.update_ai_rule(&id, &patch));
    }

    fn delete_rule(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.rule_open.as_deref() == Some(id) {
            self.rule_open = None;
        }
        let id = id.to_owned();
        self.write_rules(cx, |s| s.delete_ai_rule(&id));
    }

    pub fn rules_editor(&self, picker: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let store = &crate::db::shared(cx).read(cx).store;
        let scope = self.rules_scope.clone();
        let loaded = store
            .workspaces()
            .and_then(|all| Ok((all, store.ai_rules(scope.as_deref())?)));
        let lost = match &scope {
            None => store.missing_default_ai_rules().unwrap_or_default(),
            Some(_) => Vec::new(),
        };
        let (workspaces, rules) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                return div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(format!("AI のルールを読めませんでした: {error}"))
                    .into_any_element();
            }
        };
        let scope = scope.filter(|id| workspaces.iter().any(|w| &w.id == id));
        let tree = workspace_tree(&workspaces);
        let shown: SharedString = match &scope {
            None => "すべてのワークスペース".into(),
            Some(id) => tree
                .iter()
                .find(|(w, _)| &w.id == id)
                .map(|(w, _)| w.name.clone())
                .unwrap_or_default()
                .into(),
        };
        let settings = cx.entity().downgrade();
        let scope_menu = button("ai-rules-scope")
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
                    let choices = std::iter::once((None, "すべてのワークスペース".to_owned(), 0))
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
                                    this.save_open_rule(cx);
                                    this.show_rules(id.clone(), cx)
                                });
                            },
                        ));
                    }
                    menu
                }
            });
        let add = feel::gloss(
            button("ai-rule-add")
                .icon(app_icon("plus"))
                .tooltip("ルールを追加")
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.add_rule(window, cx))),
        );
        let top = row()
            .gap_1()
            .when(picker, |d| {
                d.child(div().w(CONTROL_WIDTH).min_w_0().child(scope_menu))
            })
            .child(div().flex_1())
            .child(add);

        let mut list = col()
            .id("ai-rules")
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .overflow_hidden();
        for (ix, rule) in rules.iter().enumerate() {
            list = list.child(self.rule_row(ix, rule, cx));
        }
        for (ix, preset) in lost.iter().enumerate() {
            list = list.child(self.lost_rule_row(ix, rules.len() + ix > 0, preset, cx));
        }
        col()
            .w_full()
            .gap_2()
            .child(top)
            .when(!rules.is_empty() || !lost.is_empty(), |d| {
                d.child(list.test_support())
            })
            .when_some(self.rules_error.clone(), |d, error| {
                d.child(
                    div()
                        .id("ai-rules-error")
                        .text_xs()
                        .text_color(theme.danger)
                        .child(error)
                        .test_support(),
                )
            })
            .into_any_element()
    }

    fn lost_rule_row(
        &self,
        ix: usize,
        lined: bool,
        preset: &'static Preset,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let restore = button(("ai-rule-restore", ix))
            .icon(app_icon("rotate-ccw"))
            .tooltip("戻す")
            .ghost()
            .xsmall()
            .on_click(cx.listener(move |this, _, _, cx| this.restore_default_rule(preset.key, cx)));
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
            .child(name_label(preset.name, false, theme.muted_foreground));
        let line = row()
            .id(("ai-rule-lost", ix))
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

    fn rule_row(&self, ix: usize, rule: &AiRule, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let open = self.rule_open.as_deref() == Some(rule.id.as_str());
        let id = rule.id.clone();
        let group = SharedString::from(format!("ai-rule-{ix}"));
        let name = if open {
            name_input(&self.rule_name, "ai-rule-name", "ルールの名前", &theme)
        } else {
            name_label(rule.name.clone(), rule.enabled, theme.muted_foreground)
        };
        let head = row()
            .id(("ai-rule", ix))
            .flex_1()
            .min_w_0()
            .gap_2()
            .py_1()
            .cursor_pointer()
            .child(fold_mark(
                ("ai-rule-fold", ix),
                open,
                theme.muted_foreground,
            ))
            .child(name)
            .on_click(cx.listener({
                let id = id.clone();
                move |this, _: &ClickEvent, window, cx| {
                    if this.rule_open.as_deref() == Some(id.as_str())
                        && this.rule_name.read(cx).focus_handle(cx).is_focused(window)
                    {
                        return;
                    }
                    this.toggle_rule(&id, window, cx)
                }
            }))
            .test_support();
        let settings = cx.entity().downgrade();
        let current = rule.apply;
        let enabled = rule.enabled;
        let apply = button(("ai-rule-apply", ix))
            .ghost()
            .xsmall()
            .label(if enabled { current.label() } else { "なし" })
            .when(!enabled, |b| b.text_color(theme.muted_foreground))
            .dropdown_caret(true)
            .tooltip("使う場面")
            .pop_menu({
                let id = id.clone();
                move |mut menu, _, _| {
                    let choices = Apply::ALL
                        .into_iter()
                        .map(|choice| (choice.label(), Some(choice)))
                        .chain([("なし", None)]);
                    for (ix, (label, choice)) in choices.enumerate() {
                        if ix == Apply::ALL.len() {
                            menu = menu.separator();
                        }
                        let settings = settings.clone();
                        let id = id.clone();
                        let checked = match choice {
                            Some(choice) => enabled && choice == current,
                            None => !enabled,
                        };
                        menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                            move |_, _, cx| {
                                let _ = settings.update(cx, |this, cx| {
                                    this.set_rule(
                                        &id,
                                        RulePatch {
                                            apply: choice,
                                            enabled: Some(choice.is_some()),
                                            ..RulePatch::default()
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
            delete_button(("ai-rule-delete", ix), open, group.clone()).on_click(cx.listener({
                let id = id.clone();
                move |this, _, _, cx| this.delete_rule(&id, cx)
            }));
        let line = row()
            .group(group)
            .gap_1()
            .px_3()
            .min_h(px(36.))
            .lit(theme.muted, cx)
            .child(head)
            .child(apply)
            .child(feel::gloss(delete));
        col()
            .when(ix > 0, |d| d.border_t_1().border_color(theme.border))
            .when(open, |d| d.bg(theme.accent.opacity(0.4)))
            .child(line)
            .when(open, |d| {
                d.child(
                    div()
                        .id("ai-rule-body")
                        .px_3()
                        .pb_3()
                        .child(
                            Textarea::new(&self.rule_body)
                                .h(px(120.))
                                .bg(theme.background),
                        )
                        .test_support(),
                )
            })
            .on_action(
                cx.listener(|this, _: &crate::Dismiss, window, cx| this.cancel_rule(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &gpui_kit::base::actions::Cancel, window, cx| {
                    this.cancel_rule(window, cx)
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
