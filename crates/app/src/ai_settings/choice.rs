//! bot やルーティンが使う AI を選ぶボタン。サービス・モデル・考える深さを、それぞれのメニューで選ぶ。

use std::rc::Rc;

use crate::press::button;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::Sizable;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::Effort;

use super::row;
use crate::ai::{Choice, Session};

/// 選んだ結果を受け取る。`None` は「選ばない」（ルーティンなら、その bot の AI で動く）。
pub type PickChoice = Rc<dyn Fn(Option<Choice>, &mut App)>;

/// 3 つのボタンの名前（サービス・モデル・考える深さ）。
pub type Names = [&'static str; 3];

/// AI を選ぶボタンの並び。`unset` があれば、サービスのメニューの先頭にその名前の「選ばない」が並び、
/// `choice` が `None` の間はそのボタンだけを出す。
pub fn buttons(
    names: Names,
    session: &Session,
    choice: Option<Choice>,
    unset: Option<&'static str>,
    pick: PickChoice,
) -> Div {
    let provider = choice
        .as_ref()
        .and_then(|c| session.provider_named(&c.provider));
    let service_label: SharedString = match (provider, unset) {
        (Some(p), _) => p.label().into(),
        (None, label) => label.unwrap_or_default().into(),
    };
    let services: Vec<(SharedString, Choice)> = session
        .providers()
        .into_iter()
        .map(|p| (p.label().into(), session.choice_of(p, None)))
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
                for (label, to) in &services {
                    let (pick, to) = (pick.clone(), to.clone());
                    let checked = chosen.as_ref().is_some_and(|c| c.provider == to.provider);
                    menu = menu.item(PopupMenuItem::new(label.clone()).checked(checked).on_click(
                        move |_, _, cx| {
                            // 同じサービスを選び直しても、モデルは変えない
                            if !checked {
                                pick(Some(to.clone()), cx)
                            }
                        },
                    ));
                }
                menu
            }
        });
    let mut out = row().gap_2().flex_wrap().child(service);
    let (Some(choice), Some(provider)) = (choice, provider) else {
        return out;
    };

    // おすすめのモデル、今のモデル、このサービスが今のサービスなら聞いた一覧のモデル
    let mut models: Vec<String> = provider.models().iter().map(|m| m.to_string()).collect();
    if provider == session.provider {
        models.extend(session.listed.iter().map(|m| m.to_string()));
    }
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
