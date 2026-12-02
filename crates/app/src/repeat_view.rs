use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::repeat::{self, Rule, Unit, WEEKDAYS, WORKDAYS};

use crate::feel::{self, Lit};
use crate::render::{app_icon, px, remove_x, row};
use crate::state::{Detail, Editing, MainView};

const HOURS: [u32; 11] = [0, 6, 7, 8, 9, 10, 12, 13, 15, 17, 18];

fn every_label(unit: Unit, every: u32) -> String {
    match (unit, every) {
        (Unit::Day, 1) => "毎日".into(),
        (Unit::Week, 1) => "毎週".into(),
        (Unit::Month, 1) => "毎月".into(),
        (Unit::Year, 1) => "毎年".into(),
        (unit, n) => format!("{n} {}ごと", unit.label()),
    }
}

pub(crate) type Pick = std::rc::Rc<dyn Fn(Option<Rule>, &mut App)>;

fn choose(
    pick: &Pick,
    label: impl Into<SharedString>,
    checked: bool,
    rule: Option<Rule>,
) -> PopupMenuItem {
    let pick = pick.clone();
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(move |_, _, cx| pick(rule.clone(), cx))
}

pub(crate) fn repeat_menu(
    mut menu: PopupMenu,
    view: &Pick,
    base: &Rule,
    current: Option<&Rule>,
    none: bool,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let is = |rule: &Rule| {
        current.is_some_and(|c| c.unit == rule.unit && c.every == 1 && c.weekdays == rule.weekdays)
    };
    if none {
        menu = menu
            .item(choose(view, "なし", current.is_none(), None))
            .separator();
    }
    let keep_time = |rule: Rule| Rule {
        time: base.time.clone(),
        ..rule
    };
    let presets = [
        Rule::daily(&base.from),
        Rule::workdays(&base.from),
        Rule::weekly(&base.from),
        Rule::monthly(&base.from),
        Rule::yearly(&base.from),
    ];
    for preset in presets {
        let checked = is(&preset);
        menu = menu.item(choose(
            view,
            preset.label(),
            checked,
            Some(keep_time(preset)),
        ));
    }
    let Some(current) = current.cloned() else {
        return menu;
    };
    menu = menu.separator().submenu("間隔", window, cx, {
        let (view, current) = (view.clone(), current.clone());
        move |mut menu, _, _| {
            for every in current.unit.choices().iter().copied() {
                let rule = Rule {
                    every,
                    ..current.clone()
                };
                menu = menu.item(choose(
                    &view,
                    every_label(current.unit, every),
                    current.every == every,
                    Some(rule),
                ));
            }
            menu
        }
    });
    if current.unit == Unit::Week {
        menu = menu.submenu("曜日", window, cx, {
            let (view, current) = (view.clone(), current.clone());
            move |mut menu, _, _| {
                for (day, name) in WEEKDAYS.iter().enumerate() {
                    let day = day as u8;
                    let on = current.weekdays.contains(&day);
                    let mut weekdays: Vec<u8> = current.weekdays.clone();
                    if on {
                        weekdays.retain(|d| *d != day);
                    } else {
                        weekdays.push(day);
                    }
                    let rule = (!weekdays.is_empty()).then(|| Rule {
                        weekdays,
                        ..current.clone()
                    });
                    let item = match rule {
                        Some(rule) => choose(&view, format!("{name}曜"), on, Some(rule)),
                        None => PopupMenuItem::new(format!("{name}曜")).checked(true),
                    };
                    menu = menu.item(item);
                }
                menu.separator().item(choose(
                    &view,
                    "平日",
                    current.weekdays == WORKDAYS,
                    Some(Rule {
                        weekdays: WORKDAYS.to_vec(),
                        ..current.clone()
                    }),
                ))
            }
        });
    }
    menu.submenu("時刻", window, cx, {
        let (view, current) = (view.clone(), current.clone());
        move |mut menu, _, _| {
            for hour in HOURS {
                let time = format!("{hour:02}:00");
                let value = (hour != 0).then(|| time.clone());
                menu = menu.item(choose(
                    &view,
                    format!("{hour}:00"),
                    current.time.as_deref().unwrap_or("00:00") == time,
                    Some(Rule {
                        time: value,
                        ..current.clone()
                    }),
                ));
            }
            menu
        }
    })
}

impl MainView {
    pub(crate) fn repeat_property(&self, detail: &Detail, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let current = detail.repeat.as_ref().map(|r| r.rule.clone());
        let base = self
            .repeat_base()
            .unwrap_or_else(|| Rule::daily(&malakt_core::view::today()));
        let shown = current
            .as_ref()
            .map_or_else(|| "なし".to_owned(), Rule::label);
        let view = cx.entity().downgrade();
        let pick: Pick = std::rc::Rc::new(move |rule, cx| {
            let _ = view.update(cx, |this, cx| this.set_repeat(rule, cx));
        });
        let menu = button("task-repeat")
            .accessibility_label(format!("繰り返し: {shown}"))
            .outline()
            .small()
            .child(
                row()
                    .min_w_0()
                    .gap_2()
                    .child(
                        app_icon("repeat")
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .child(div().min_w_0().truncate().child(shown))
                    .child(
                        app_icon("chevron-down")
                            .small()
                            .text_color(theme.muted_foreground),
                    ),
            )
            .pop_menu(move |menu, window, cx| {
                repeat_menu(menu, &pick, &base, current.as_ref(), true, window, cx)
            });
        row()
            .gap_2()
            .flex_wrap()
            .child(div().flex().child(menu))
            .when_some(detail.repeat.as_ref(), |d, r| {
                d.child(
                    div()
                        .id("repeat-next")
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(repeat::next_label(&r.next_at))
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("次の回").build(window, cx)
                        })
                        .test_support(),
                )
            })
    }

    pub(crate) fn repeat_ai_property(
        &self,
        detail: &Detail,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let r = detail.repeat.as_ref()?;
        let theme = cx.theme().clone();
        if self.editing == Some(Editing::RepeatAi) {
            return Some(
                div()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                        this.save_repeat_ai(window, cx);
                    }))
                    .child(
                        Textarea::new(&self.inputs.repeat_ai)
                            .aria_label("AI への指示")
                            .small()
                            .bg(theme.background)
                            .border_color(theme.ring),
                    ),
            );
        }
        if r.ai.is_empty() {
            return Some(
                row().child(feel::gloss(
                    button("repeat-ai-add")
                        .icon(app_icon("bot"))
                        .ghost()
                        .xsmall()
                        .tooltip("回を作ったときに AI に頼むこと")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_editing(Editing::RepeatAi, window, cx)
                        })),
                )),
            );
        }
        Some(
            row()
                .flex_1()
                .min_w_0()
                .gap_1()
                .items_start()
                .child(
                    div()
                        .id("repeat-ai-text")
                        .flex_1()
                        .min_w_0()
                        .mx(px(-8.))
                        .px_2()
                        .py_0p5()
                        .rounded(feel::md())
                        .text_sm()
                        .cursor_text()
                        .lit(theme.secondary_hover, cx)
                        .child(r.ai.clone())
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.start_editing(Editing::RepeatAi, window, cx)
                        }))
                        .test_support(),
                )
                .child(
                    remove_x(
                        "repeat-ai-remove",
                        "AI への指示を外す",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.clear_repeat_ai(cx)),
                        cx,
                    )
                    .text_color(theme.muted_foreground)
                    .test_support(),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::every_label;
    use malakt_core::repeat::Unit;

    #[test]
    fn interval_labels() {
        assert_eq!(every_label(Unit::Week, 1), "毎週");
        assert_eq!(every_label(Unit::Week, 2), "2 週間ごと");
        assert_eq!(every_label(Unit::Month, 3), "3 か月ごと");
        assert_eq!(every_label(Unit::Day, 10), "10 日ごと");
    }
}
