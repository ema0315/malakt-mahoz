use malakt_words::say;
use std::rc::Rc;

use crate::press::button;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::Sizable;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::{Effort, Provider};

use super::row;
use crate::ai::agents::{self, Target};
use crate::ai::{Choice, Session};

pub type PickChoice = Rc<dyn Fn(Option<Choice>, &mut App)>;

pub type SetUp = Rc<dyn Fn(Provider, Option<String>, &mut App)>;

pub type Names = [&'static str; 6];

type Group = (SharedString, Vec<(Provider, bool, Choice)>);

pub fn buttons(
    names: Names,
    talk: &Entity<Session>,
    choice: Option<Choice>,
    unset: Option<&'static str>,
    (pick, set_up): (PickChoice, SetUp),
    cx: &App,
) -> Div {
    let session = talk.read(cx);
    let provider = choice
        .as_ref()
        .and_then(|c| session.provider_named(&c.provider));
    let service_label: SharedString = match (provider, unset) {
        (Some(p), _) => p.full_label().into(),
        (None, label) => label.unwrap_or_default().into(),
    };
    let to = |p: Provider| session.choice_beside(p, choice.as_ref());
    let set = |p: &Provider| session.is_set_in(*p, to(*p).shell.as_deref());
    let services: Vec<Group> = crate::ai_pick::service_groups(session, set, |_| true)
        .into_iter()
        .map(|(group, services)| {
            let rows = services.into_iter();
            let asks = |p: Provider| session.asks_setup(p, to(p).shell.as_deref());
            (group, rows.map(|p| (p, asks(p), to(p))).collect())
        })
        .collect();
    let service =
        button(names[0]).accessibility_label(say!("サービス: {service_label}", service_label));
    let service = match provider {
        Some(p) => service.child(crate::ai_pick::service_name(p, true)),
        None => service.label(service_label),
    };
    let service = service
        .outline()
        .small()
        .dropdown_caret(true)
        .tooltip(say!("サービス"))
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
                    for (provider, asks, to) in rows {
                        let (provider, asks) = (*provider, *asks);
                        let (pick, to, set_up) = (pick.clone(), to.clone(), set_up.clone());
                        let checked = chosen.as_ref().is_some_and(|c| c.provider == to.provider);
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                crate::ai_pick::service_name(provider, true)
                                    .id(provider.as_str())
                                    .aria_label(provider.full_label())
                                    .flex_1()
                                    .justify_between()
                                    .test_support()
                            })
                            .checked(checked)
                            .on_click(move |_, _, cx| {
                                if asks {
                                    set_up(provider, to.shell.clone(), cx)
                                } else if !checked {
                                    pick(Some(to.clone()), cx)
                                }
                            }),
                        );
                    }
                }
                menu
            }
        });
    let mut out = row().gap_2().flex_wrap().items_center().child(service);
    let (Some(choice), Some(provider)) = (choice, provider) else {
        return out;
    };

    let target = Target {
        provider,
        shell: choice.shell.clone(),
        model: choice.model.clone(),
    };
    let agent = provider
        .is_agent()
        .then(|| agents::models(session, &target, cx).unwrap_or_default());
    let label = |id: &str| -> SharedString {
        let named = agent
            .as_ref()
            .and_then(|known| known.iter().find(|m| m.id == id)?.name.clone());
        match named {
            Some(name) => name.into(),
            None if id.is_empty() && agent.is_some() => {
                agents::default_label(agent.as_deref().map_or(&[], Vec::as_slice))
            }
            None => session.model_label(id),
        }
    };
    let mut models: Vec<String> = if let Some(known) = &agent {
        known.iter().map(|m| m.id.clone()).collect()
    } else {
        session
            .recommended_models_of(provider)
            .into_iter()
            .chain(session.listed_models_of(provider))
            .map(|m| m.to_string())
            .collect()
    };
    models.push(choice.model.clone());
    let mut seen = std::collections::HashSet::new();
    models.retain(|m| {
        (!m.is_empty() || agent.is_some() && choice.model.is_empty()) && seen.insert(m.clone())
    });
    let models: Vec<(SharedString, Choice)> = models
        .into_iter()
        .map(|m| {
            let to = Choice {
                shell: choice.shell.clone(),
                ..session.choice_of(provider, Some(&m))
            };
            (label(&m), to)
        })
        .collect();
    let model_label = label(&choice.model);
    let model = button(names[1])
        .accessibility_label(say!("モデル: {model_label}", model_label))
        .label(model_label)
        .outline()
        .small()
        .dropdown_caret(true)
        .tooltip(say!("モデル"))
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
        let shown = crate::term::agent_shell_label(choice.shell.as_deref(), cx);
        let shell = button(names[3])
            .accessibility_label(say!("シェル: {shown}", shown))
            .label(shown)
            .outline()
            .small()
            .dropdown_caret(true)
            .tooltip(say!("シェル"))
            .pop_menu({
                let (pick, chosen) = (pick.clone(), choice.clone());
                move |mut menu, _, cx| {
                    for (label, id) in crate::term::agent_shell_choices(cx) {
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

    let efforts = match &agent {
        None if !provider.supports_effort() => Vec::new(),
        _ => session.efforts_of(&choice, cx),
    };
    out = out.when(!efforts.is_empty(), |d| {
        let shown = Some(choice.effort)
            .filter(|e| efforts.contains(e))
            .unwrap_or(Effort::Default);
        let effort = button(names[2])
            .accessibility_label(say!("考える深さ: {value}", value = shown.label()))
            .label(shown.label())
            .outline()
            .small()
            .dropdown_caret(true)
            .tooltip(say!("考える深さ"))
            .pop_menu({
                let chosen = choice.clone();
                move |mut menu, _, _| {
                    for effort in efforts.iter().copied() {
                        let pick = pick.clone();
                        let to = Choice {
                            effort,
                            ..chosen.clone()
                        };
                        menu = menu.item(
                            PopupMenuItem::new(effort.label())
                                .checked(effort == shown)
                                .on_click(move |_, _, cx| pick(Some(to.clone()), cx)),
                        );
                    }
                    menu
                }
            });
        d.child(effort)
    });
    if agent.is_none() {
        return out;
    }
    let busy = session.agents_news.busy(&target);
    let fault = session.agents_news.fault(&target).filter(|_| !busy);
    let talk = talk.clone();
    out = out.child(crate::ai_pick::refresh(names[4], busy, move |cx| {
        talk.update(cx, |s, cx| s.want_choice_models(&choice, true, cx))
    }));
    super::col()
        .child(out)
        .children(fault.map(|fault| crate::ai_pick::fault_line(names[5], fault, cx)))
}
