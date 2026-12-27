use crate::press::button;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::*;
use malakt_core::autonomy::{level_id, Autonomy, LEVELS, OPERATIONS};
use malakt_words::{say, tell};
use serde_json::json;

use super::{col, fold_mark, row, AiSettings};
use crate::ai_view::icon_button;
use crate::feel;

fn levels(
    id: String,
    now: &'static str,
    offered: usize,
    change: serde_json::Value,
    cx: &mut Context<AiSettings>,
) -> Div {
    let shown = LEVELS.iter().skip(LEVELS.len() - offered);
    row()
        .gap_1()
        .flex_none()
        .children(shown.map(|(_, key, name)| {
            let mut change = change.clone();
            change["level"] = json!(key);
            let choice = button(SharedString::from(format!("{id}:{key}")))
                .label(tell(name))
                .xsmall();
            let choice = if *key == now {
                choice.primary()
            } else {
                choice.outline()
            };
            choice.on_click(cx.listener(move |this, _, _, cx| this.change_rules(&change, cx)))
        }))
}

fn line(label: impl IntoElement, end: impl IntoElement) -> Div {
    row()
        .w_full()
        .gap_2()
        .flex_wrap()
        .justify_between()
        .child(div().min_w_0().text_sm().child(label))
        .child(end)
}

impl AiSettings {
    fn change_rules(&mut self, change: &serde_json::Value, cx: &mut Context<Self>) {
        let failed = crate::db::shared(cx).update(cx, |db, cx| {
            let changed = Autonomy::change_saved(&mut db.store, change);
            cx.notify();
            changed.err()
        });
        self.session
            .update(cx, |s, _| s.error = failed.map(Into::into));
        cx.notify();
    }

    pub(super) fn add_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prefix = self.command_input.read(cx).value().trim().to_owned();
        if prefix.is_empty() {
            return;
        }
        self.change_rules(&json!({"command": prefix, "level": "ask"}), cx);
        self.command_input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    pub(super) fn autonomy_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let open = self.autonomy_open;
        let fold = button("ai-autonomy")
            .accessibility_label(say!("自動の範囲"))
            .ghost()
            .small()
            .child(fold_mark("ai-autonomy-mark", open, muted))
            .on_click(cx.listener(|this, _, _, cx| {
                this.autonomy_open = !this.autonomy_open;
                cx.notify();
            }));
        if !open {
            return fold.into_any_element();
        }
        let rules = Autonomy::load(&crate::db::shared(cx).read(cx).store).unwrap_or_default();
        let commands: Vec<Div> = rules
            .commands
            .iter()
            .enumerate()
            .map(|(at, command)| {
                let change = json!({"command": command.prefix});
                let id = format!("ai-rule-{at}");
                let mut removed = change.clone();
                removed["level"] = json!("standard");
                let remove = icon_button("ai-rule-remove", "x", say!("削除"))
                    .on_click(cx.listener(move |this, _, _, cx| this.change_rules(&removed, cx)));
                let now = level_id(Some(command.level));
                let end = row()
                    .gap_2()
                    .child(levels(id, now, 3, change, cx))
                    .child(div().id(("ai-rule-end", at)).child(remove));
                line(SharedString::from(command.prefix.clone()), end)
            })
            .collect();
        let operations: Vec<Div> = OPERATIONS
            .iter()
            .map(|(name, label)| {
                let now = level_id(rules.tools.get(*name).copied());
                let id = format!("ai-rule-{name}");
                let change = json!({"operation": name});
                line(tell(label), levels(id, now, LEVELS.len(), change, cx))
            })
            .collect();
        let heading = |text: &'static str| div().text_xs().text_color(muted).child(text);
        col()
            .w_full()
            .gap_1()
            .child(row().justify_end().child(fold))
            .child(heading(say!("コマンド")))
            .children(commands)
            .child(
                row()
                    .w_full()
                    .gap_2()
                    .child(
                        Input::new(&self.command_input)
                            .id("ai-rule-input")
                            .aria_label(say!("コマンドの先頭"))
                            .small()
                            .flex_1(),
                    )
                    .child(feel::gloss(
                        icon_button("ai-rule-add", "plus", say!("追加")).on_click(
                            cx.listener(|this, _, window, cx| this.add_command(window, cx)),
                        ),
                    )),
            )
            .child(heading(say!("操作")))
            .children(operations)
            .into_any_element()
    }
}
