use std::rc::Rc;

use crate::press::button;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::Sizable;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::provider::Access;
use malakt_ai::Effort;

use super::row;
use crate::ai::{Choice, Session};

pub type PickChoice = Rc<dyn Fn(Option<Choice>, &mut App)>;

pub type Names = [&'static str; 4];

pub fn buttons(
    names: Names,
    session: &Session,
    choice: Option<Choice>,
    unset: Option<&'static str>,
    pick: PickChoice,
    cx: &App,
) -> Div {
    let provider = choice
        .as_ref()
        .and_then(|c| session.provider_named(&c.provider));
    let service_label: SharedString = match (provider, unset) {
        (Some(p), _) => p.label().into(),
        (None, label) => label.unwrap_or_default().into(),
    };
    let providers = session.providers();
    let services: Vec<(SharedString, Vec<(SharedString, Choice)>)> = Access::ALL
        .into_iter()
        .map(|access| {
            (
                SharedString::from(access.group()),
                providers
                    .iter()
                    .filter(|p| p.access() == access)
                    .map(|p| (p.label().into(), session.choice_of(*p, None)))
                    .collect::<Vec<_>>(),
            )
        })
        .filter(|(_, rows)| !rows.is_empty())
        .collect();
    let service = button(names[0])
        .accessibility_label(format!("サービス: {service_label}"))
        .label(service_label)
        .outline()
        .small()
        .dropdown_caret(true)
        .tooltip("サービス")
        .pop_menu({
            let (pick, chosen) = (pick.clone(), choice.clone());
            move |mut menu, _, _| {
                if let Some(label) = unset {
                    let pick = pick.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(chosen.is_none())
                            .on_click(move |_, _, cx| pick(None, cx)),
                    );
                }
                for (group, rows) in &services {
                    menu = menu.label(group.clone());
                    for (label, to) in rows {
                        let (pick, to) = (pick.clone(), to.clone());
                        let checked = chosen.as_ref().is_some_and(|c| c.provider == to.provider);
                        menu =
                            menu.item(PopupMenuItem::new(label.clone()).checked(checked).on_click(
                                move |_, _, cx| {
                                    if !checked {
                                        pick(Some(to.clone()), cx)
                                    }
                                },
                            ));
                    }
                }
                menu
            }
        });
    let mut out = row().gap_2().flex_wrap().child(service);
    let (Some(choice), Some(provider)) = (choice, provider) else {
        return out;
    };

    let mut models: Vec<String> = if provider == session.provider {
        let mut models: Vec<String> = session
            .recommended_models()
            .iter()
            .map(|m| m.to_string())
            .collect();
        models.extend(session.listed.iter().map(|m| m.to_string()));
        models
    } else {
        provider.models().iter().map(|m| m.to_string()).collect()
    };
    models.push(choice.model.clone());
    let mut seen = std::collections::HashSet::new();
    models.retain(|m| !m.is_empty() && seen.insert(m.clone()));
    let models: Vec<(SharedString, Choice)> = models
        .into_iter()
        .map(|m| {
            (
                session.model_label(&m),
                session.choice_of(provider, Some(&m)),
            )
        })
        .collect();
    let model_label = session.model_label(&choice.model);
    let model = button(names[1])
        .accessibility_label(format!("モデル: {model_label}"))
        .label(model_label)
        .outline()
        .small()
        .dropdown_caret(true)
        .tooltip("モデル")
        .pop_menu({
            let (pick, chosen) = (pick.clone(), choice.clone());
            move |mut menu, _, _| {
                for (label, to) in &models {
                    let (pick, to) = (pick.clone(), to.clone());
                    let checked = to.model == chosen.model;
                    menu = menu.item(PopupMenuItem::new(label.clone()).checked(checked).on_click(
                        move |_, _, cx| {
                            if !checked {
                                pick(Some(to.clone()), cx)
                            }
                        },
                    ));
                }
                menu
            }
        });
    out = out.child(model);

    if provider.is_agent() {
        let shown = crate::term::profile_label(choice.shell.as_deref(), cx);
        let shell = button(names[3])
            .accessibility_label(format!("シェル: {shown}"))
            .label(shown)
            .outline()
            .small()
            .dropdown_caret(true)
            .tooltip("シェル")
            .pop_menu({
                let (pick, chosen) = (pick.clone(), choice.clone());
                move |mut menu, _, cx| {
                    for (label, id) in crate::term::shell_choices(cx) {
                        let pick = pick.clone();
                        let checked = id == chosen.shell;
                        let to = Choice {
                            shell: id,
                            ..chosen.clone()
                        };
                        menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                            move |_, _, cx| {
                                if !checked {
                                    pick(Some(to.clone()), cx)
                                }
                            },
                        ));
                    }
                    menu
                }
            });
        out = out.child(shell);
    }

    out.when(provider.supports_effort(), |d| {
        let effort = button(names[2])
            .accessibility_label(format!("考える深さ: {}", choice.effort.label()))
            .label(choice.effort.label())
            .outline()
            .small()
            .dropdown_caret(true)
            .tooltip("考える深さ")
            .pop_menu({
                let chosen = choice.clone();
                move |mut menu, _, _| {
                    for effort in Effort::ALL {
                        let pick = pick.clone();
                        let to = Choice {
                            effort,
                            ..chosen.clone()
                        };
                        menu = menu.item(
                            PopupMenuItem::new(effort.label())
                                .checked(effort == chosen.effort)
                                .on_click(move |_, _, cx| pick(Some(to.clone()), cx)),
                        );
                    }
                    menu
                }
            });
        d.child(effort)
    })
}
