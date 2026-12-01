//! 別のプロセスで開くウィンドウ（子のプロセス）。
//!
//! 親のプロセス（最初に起動したアプリ）が bot・ターミナル・同期を動かし、bots のウィンドウや並列の
//! 会話のウィンドウは、それぞれ別のプロセスで開く。どのプロセスも自分の UI スレッドで描くので、
//! 重いウィンドウがほかのウィンドウを待たせない。子は親の中身の写しを出し、操作は親に送る（[`crate::ipc`]）。

use gpui_kit::*;

/// 失敗の理由。
fn fail(why: String) -> std::io::Error {
    std::io::Error::other(why)
}

use crate::ipc::{self, host};
use crate::PaneMode;

/// 子のプロセスで開くもの。起動の引数（`--window` の次）にする。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    /// bots のウィンドウ
    Bots,
    /// 並列の会話のウィンドウ。開く会話
    Threads(String),
    /// シェルの場所（ターミナルとブラウザのタブ）だけのウィンドウ
    Shell,
}

impl Open {
    pub fn arg(&self) -> String {
        match self {
            Open::Bots => "bots".to_owned(),
            Open::Threads(chat) => format!("threads:{chat}"),
            Open::Shell => "shell".to_owned(),
        }
    }

    pub fn parse(arg: &str) -> Option<Self> {
        match arg {
            "bots" => Some(Open::Bots),
            "shell" => Some(Open::Shell),
            _ => arg
                .strip_prefix("threads:")
                .map(|chat| Open::Threads(chat.to_owned())),
        }
    }
}

/// `what` を別のプロセスで開く。親なら子のプロセスを起動し、子なら親に頼む。別のプロセスで開か
/// ない（1 つのプロセスで動かしている）なら `Ok(false)` で、呼んだ側がこのプロセスで開く。
pub fn open_elsewhere(what: &Open, cx: &mut App) -> Result<bool> {
    if ipc::is_child(cx) {
        return Ok(ipc::tell_parent(
            serde_json::json!({ "spawn": what.arg() }),
            cx,
        ));
    }
    if !host::enabled(cx) {
        return Ok(false);
    }
    host::spawn(&what.arg(), cx)
        .map_err(|e| fail(format!("ウィンドウのプロセスを起動できませんでした: {e}")))?;
    Ok(true)
}

/// 子から頼まれたウィンドウを、子のプロセスで開く（親）。
pub fn serve(cx: &mut App) {
    ipc::on_window(
        |note, _, cx| {
            let Some(what) = note.get("spawn").and_then(|v| v.as_str()) else {
                return;
            };
            let Some(open) = Open::parse(what) else {
                eprintln!("別のウィンドウから、知らないウィンドウを頼まれました: {what}");
                return;
            };
            if let Err(error) = open_elsewhere(&open, cx) {
                crate::ai::shared(cx)
                    .update(cx, |s, cx| s.set_error(Some(error.to_string().into()), cx));
            }
        },
        cx,
    );
}

/// 子のプロセスとして動く。`what` を開き、そのウィンドウを閉じるか親が終わったら終わる。
/// 親から起動されていなければ、理由を返す。
pub fn run(what: &str, store: malakt_core::Store) -> Result<()> {
    let open = Open::parse(what).ok_or_else(|| fail(format!("開くものが分かりません: {what}")))?;
    let (id, peer, inbox) = host::connect()
        .ok_or_else(|| {
            fail(format!(
                "アプリから起動されていません（{} がありません）",
                host::ENV
            ))
        })?
        .map_err(|e| fail(format!("アプリにつなげませんでした: {e}")))?;
    gpui_kit::application()
        .with_assets(crate::Assets)
        .run(move |cx| {
            // 親がいなくなったら、このウィンドウも閉じる
            ipc::attach_parent(peer, inbox, id, |cx| cx.quit(), cx);
            crate::init(store, cx);
            crate::browser::use_system_browser(cx);
            crate::db::watch(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            ipc::when_ready(
                move |cx| {
                    if let Err(error) = open_here(&open, cx) {
                        eprintln!("{error}");
                        crate::ai::shared(cx).update(cx, |s, cx| {
                            s.set_error(
                                Some(format!("ウィンドウを開けませんでした: {error}").into()),
                                cx,
                            )
                        });
                        cx.quit();
                    }
                },
                cx,
            );
        });
    Ok(())
}

/// このプロセスで開く。開いたウィンドウは、bot の会話に知らせる（親がそこを指せるように）。
pub fn open_here(open: &Open, cx: &mut App) -> Result<()> {
    match open {
        Open::Bots => {
            let handle = crate::open_ai_window(PaneMode::ChatWindow, cx)?;
            let at = ipc::win_ref(handle, cx);
            crate::ai::shared(cx).update(cx, |s, cx| s.set_chat_window(Some(at), cx));
            handle.update(cx, |_, window, _| window.activate_window())?;
        }
        Open::Threads(chat) => crate::open_threads_in(chat, false, cx)?,
        Open::Shell => {
            let handle = crate::open_ai_window(PaneMode::ShellWindow, cx)?;
            let at = ipc::win_ref(handle, cx);
            crate::ai::shared(cx).update(cx, |s, cx| {
                s.set_shell_place(crate::ai::ShellPlace::Window(at), cx)
            });
            handle.update(cx, |_, window, _| window.activate_window())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Open;

    #[test]
    fn every_window_survives_the_command_line() {
        for open in [Open::Bots, Open::Threads("q7zt3wkp".into()), Open::Shell] {
            assert_eq!(Open::parse(&open.arg()), Some(open));
        }
        assert_eq!(Open::parse("m2vx8rjd"), None);
    }
}
