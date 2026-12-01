//! エージェントの CLI（Claude Code など）の会話の続きを開くチップ。チャットとコメントに出す。

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonRounded;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::Sizable;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::agent::{self, Cli};
use malakt_core::AgentRun;

use crate::press::button;
use crate::render::app_icon;
use crate::scroll::Menus;
use crate::{feel, term};

/// 押すと、会話を動かしたシェルの新しいターミナルで対話モード（`claude --resume <ID>` など）を開く。
/// 右クリックで、そのコマンドをコピーできる。知らない CLI の会話なら `None`。
pub fn chip(
    row_id: impl Into<ElementId>,
    button_id: impl Into<ElementId>,
    run: &AgentRun,
    small: bool,
    cx: &App,
) -> Option<AnyElement> {
    build(row_id.into(), button_id.into(), run, small, small, cx)
}

/// 行の中に並べる小さいチップ（並列で頼んだ作業の行）。
pub fn chip_in_row(
    row_id: impl Into<ElementId>,
    button_id: impl Into<ElementId>,
    run: &AgentRun,
    cx: &App,
) -> Option<AnyElement> {
    build(row_id.into(), button_id.into(), run, true, false, cx)
}

fn build(
    row_id: ElementId,
    button_id: ElementId,
    run: &AgentRun,
    small: bool,
    spaced: bool,
    cx: &App,
) -> Option<AnyElement> {
    let cli = Cli::from_key(&run.cli)?;
    // テストでは、CLI の代わりのプログラムを動かす
    let program = crate::ai::shared(cx).read(cx).agent_program.clone();
    let line = |shell: &malakt_ai::shell::Shell| {
        let program = program.as_deref().unwrap_or(cli.program());
        agent::resume_line(shell, cli, program, &run.id, run.inner.as_deref())
    };
    // コピーするコマンドは、会話を動かしたシェルの書き方にする
    let shown: SharedString = line(&term::shell_of_id(&run.shell)).into();
    let run = run.clone();
    let copied = shown.clone();
    Some(
        div()
            .id(row_id)
            .flex()
            .flex_none()
            // コメントでは、本文とくっつかないように少し空ける
            .when(spaced, |d| d.pt_1())
            .child(feel::gloss(
                button(button_id)
                    .outline()
                    .rounded(ButtonRounded::Large)
                    .when(small, |b| b.small())
                    .icon(app_icon("terminal"))
                    // 行の中ではアイコンだけにして、名前はホバーで出す（作業の名前を隠さない）
                    .when(spaced || !small, |b| {
                        b.label(format!("{} で続ける", cli.label())).tooltip(shown)
                    })
                    .when(!spaced && small, |b| {
                        b.tooltip(format!("{} で続ける", cli.label()))
                    })
                    .on_click(move |_, window, cx| {
                        term::shared(cx).update(cx, |terms, cx| {
                            terms.open_agent_run(&run, program.clone(), cx);
                        });
                        // 開けなかった理由も、ターミナルの所に出る
                        crate::ai_tools::reveal_shell(window, cx);
                    }),
            ))
            .test_support()
            .right_menu(move |menu, _, _| {
                let text = copied.clone();
                menu.item(
                    PopupMenuItem::new("再開のコマンドをコピー").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()))
                    }),
                )
            })
            .into_any_element(),
    )
}
