use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonRounded;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::Sizable;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::agent::{self, Cli};
use malakt_core::AgentRun;
use malakt_words::say;

use crate::ai_view::AiPane;
use crate::press::button;
use crate::render::app_icon;
use crate::scroll::Menus;
use crate::{feel, term};

pub fn chip(
    row_id: impl Into<ElementId>,
    button_id: impl Into<ElementId>,
    run: &AgentRun,
    small: bool,
    pane: Option<WeakEntity<AiPane>>,
    cx: &App,
) -> Option<AnyElement> {
    build(row_id.into(), button_id.into(), run, small, small, pane, cx)
}

pub fn chip_in_row(
    row_id: impl Into<ElementId>,
    button_id: impl Into<ElementId>,
    run: &AgentRun,
    pane: Option<WeakEntity<AiPane>>,
    cx: &App,
) -> Option<AnyElement> {
    build(row_id.into(), button_id.into(), run, true, false, pane, cx)
}

fn build(
    row_id: ElementId,
    button_id: ElementId,
    run: &AgentRun,
    small: bool,
    spaced: bool,
    pane: Option<WeakEntity<AiPane>>,
    cx: &App,
) -> Option<AnyElement> {
    let (cli, shown) = resume_command(run, cx)?;
    let run = run.clone();
    let copied = shown.clone();
    Some(
        div()
            .id(row_id)
            .flex()
            .flex_none()
            .when(spaced, |d| d.pt_1())
            .child(feel::gloss(
                button(button_id)
                    .outline()
                    .rounded(ButtonRounded::Large)
                    .when(small, |b| b.small())
                    .icon(app_icon("terminal"))
                    .when(spaced || !small, |b| {
                        b.label(say!("{service} で続ける", service = cli.label()))
                            .tooltip(shown)
                    })
                    .when(!spaced && small, |b| {
                        b.tooltip(say!("{service} で続ける", service = cli.label()))
                    })
                    .on_click(move |_, window, cx| continue_run(&run, pane.as_ref(), window, cx)),
            ))
            .test_support()
            .right_menu(move |menu, _, _| copy_menu(menu, copied.clone()))
            .into_any_element(),
    )
}

pub(crate) fn resume_command(run: &AgentRun, cx: &App) -> Option<(Cli, SharedString)> {
    let program = crate::ai::shared(cx).read(cx).agent_program.clone();
    let (cli, line) = resume_line(run, program.as_deref())?;
    Some((cli, line.into()))
}

pub(crate) fn resume_line(run: &AgentRun, program: Option<&str>) -> Option<(Cli, String)> {
    let cli = Cli::from_key(&run.cli)?;
    let program = program.unwrap_or(cli.program());
    let shell = term::shell_of_id(&run.shell);
    let line = agent::resume_line(&shell, cli, program, &run.id, run.inner.as_deref());
    Some((cli, line))
}

pub(crate) fn continue_run(
    run: &AgentRun,
    pane: Option<&WeakEntity<AiPane>>,
    window: &mut Window,
    cx: &mut App,
) {
    let program = crate::ai::shared(cx).read(cx).agent_program.clone();
    term::shared(cx).update(cx, |terms, cx| {
        terms.open_agent_run(run, program, cx);
    });
    match pane.and_then(WeakEntity::upgrade) {
        Some(pane) => pane.update(cx, |pane, cx| pane.show_terminal_here(window, cx)),
        None => crate::ai_tools::reveal_shell(window, cx),
    }
}

pub(crate) fn copy_menu(
    menu: gpui_kit::component::menu::PopupMenu,
    command: SharedString,
) -> gpui_kit::component::menu::PopupMenu {
    menu.item(
        PopupMenuItem::new(say!("再開のコマンドをコピー")).on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(command.to_string()))
        }),
    )
}
