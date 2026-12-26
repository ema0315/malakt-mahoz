use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::defaults::with_item;
use malakt_core::repeat::{self, every_label, Rule, Unit, HOURS, WEEKDAYS, WORKDAYS};
use malakt_words::{say, tell};

use crate::feel::{self, Lit};
use crate::render::{app_icon, px, remove_x, row};
use crate::state::{Detail, Editing, MainView};

type Change = dyn Fn(&Rule) -> Option<Rule>;

pub(crate) type Pick = std::rc::Rc<dyn Fn(&Change, &mut App)>;

fn choose(
    pick: &Pick,
    label: impl Into<SharedString>,
    checked: bool,
    change: impl Fn(&Rule) -> Option<Rule> + 'static,
) -> PopupMenuItem {
    let pick = pick.clone();
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(move |_, _, cx| pick(&change, cx))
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
            .item(choose(view, say!("なし"), current.is_none(), |_| None))
            .separator();
    }
    let presets = [
        Rule::daily(&base.from),
        Rule::workdays(&base.from),
        Rule::weekly(&base.from),
        Rule::monthly(&base.from),
        Rule::yearly(&base.from),
    ];
    for preset in presets {
        let checked = is(&preset);
        menu = menu.item(choose(view, preset.label(), checked, move |now| {
            Some(Rule {
                time: now.time.clone(),
                ..preset.clone()
            })
        }));
    }
    let Some(current) = current.cloned() else {
        return menu;
    };
    menu = menu.separator().submenu(say!("間隔"), window, cx, {
        let (view, current) = (view.clone(), current.clone());
        move |mut menu, _, _| {
            for every in current.unit.choices().iter().copied() {
                menu = menu.item(choose(
                    &view,
                    every_label(current.unit, every),
                    current.every == every,
                    move |now| {
                        Some(Rule {
                            every,
                            ..now.clone()
                        })
                    },
                ));
            }
            menu
        }
    });
    if current.unit == Unit::Week {
        menu = menu.submenu(say!("曜日"), window, cx, {
            let (view, current) = (view.clone(), current.clone());
            move |mut menu, _, _| {
                for (day, name) in WEEKDAYS.iter().enumerate() {
                    let day = day as u8;
                    let on = current.weekdays.contains(&day);
                    let item = if current.weekdays == [day] {
                        PopupMenuItem::new(say!("{name}曜", name = tell(name))).checked(true)
                    } else {
                        choose(&view, say!("{name}曜", name = tell(name)), on, move |now| {
                            let weekdays = with_item(&now.weekdays, &day, !on);
                            Some(Rule {
                                weekdays,
                                ..now.clone()
                            })
                        })
                    };
                    menu = menu.item(item);
                }
                menu.separator().item(choose(
                    &view,
                    say!("平日"),
                    current.weekdays == WORKDAYS,
                    |now| {
                        Some(Rule {
                            weekdays: WORKDAYS.to_vec(),
                            ..now.clone()
                        })
                    },
                ))
            }
        });
    }
    menu.submenu(say!("時刻"), window, cx, {
        let (view, current) = (view.clone(), current.clone());
        move |mut menu, _, _| {
            for hour in HOURS {
                let time = format!("{hour:02}:00");
                let value = (hour != 0).then(|| time.clone());
                menu = menu.item(choose(
                    &view,
                    format!("{hour}:00"),
                    current.time.as_deref().unwrap_or("00:00") == time,
                    move |now| {
                        Some(Rule {
                            time: value.clone(),
                            ..now.clone()
                        })
                    },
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
            .map_or_else(|| say!("なし").to_owned(), Rule::label);
        let view = cx.entity().downgrade();
        let pick: Pick = std::rc::Rc::new(move |change, cx| {
            let _ = view.update(cx, |this, cx| {
                if let Some(now) = this.repeat_base() {
                    this.set_repeat(change(&now), cx)
                }
            });
        });
        let menu = button("task-repeat")
            .accessibility_label(say!("繰り返し: {shown}", shown))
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
                            gpui_kit::component::tooltip::Tooltip::new(say!("次の回"))
                                .build(window, cx)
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
                            .aria_label(say!("AI への指示"))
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
                        .tooltip(say!("回を作ったときに AI に頼むこと"))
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
                        say!("AI への指示を外す"),
                        cx.listener(|this, _: &ClickEvent, _, cx| this.clear_repeat_ai(cx)),
                        cx,
                    )
                    .text_color(theme.muted_foreground)
                    .test_support(),
                ),
        )
    }
}
