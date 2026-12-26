use gpui_kit::*;
use malakt_words::say;

fn fail(why: String) -> std::io::Error {
    std::io::Error::other(why)
}

use crate::ipc::{self, host};
use crate::session::WindowState;
use crate::PaneMode;

#[derive(Debug, Clone, PartialEq)]
pub enum Open {
    Bots,
    Threads(String),
    Shell,
    Sync,
    Main(Option<Box<WindowState>>),
    Behind(Box<WindowState>),
}

impl Open {
    pub fn arg(&self) -> String {
        match self {
            Open::Bots => "bots".to_owned(),
            Open::Threads(chat) => format!("threads:{chat}"),
            Open::Shell => "shell".to_owned(),
            Open::Sync => "sync".to_owned(),
            Open::Main(None) => "main".to_owned(),
            Open::Main(Some(state)) => state_arg("main", state),
            Open::Behind(state) => state_arg("behind", state),
        }
    }

    pub fn parse(arg: &str) -> Option<Self> {
        match arg {
            "bots" => Some(Open::Bots),
            "shell" => Some(Open::Shell),
            "sync" => Some(Open::Sync),
            "main" => Some(Open::Main(None)),
            _ => {
                if let Some(json) = arg.strip_prefix("main:") {
                    return parse_state(json).map(|state| Open::Main(Some(state)));
                }
                if let Some(json) = arg.strip_prefix("behind:") {
                    return parse_state(json).map(Open::Behind);
                }
                arg.strip_prefix("threads:")
                    .map(|chat| Open::Threads(chat.to_owned()))
            }
        }
    }
}

fn state_arg(kind: &str, state: &WindowState) -> String {
    match serde_json::to_string(state) {
        Ok(json) => format!("{kind}:{json}"),
        Err(error) => {
            eprintln!(
                "{}",
                say!("開く画面を起動の引数にできませんでした: {error}", error)
            );
            "main".to_owned()
        }
    }
}

fn parse_state(json: &str) -> Option<Box<WindowState>> {
    match serde_json::from_str::<WindowState>(json) {
        Ok(state) => Some(Box::new(state)),
        Err(error) => {
            eprintln!("{}", say!("開く画面を読めませんでした: {error}", error));
            None
        }
    }
}

pub fn open_elsewhere(what: &Open, cx: &mut App) -> Result<bool> {
    if ipc::is_child(cx) {
        return Ok(ipc::tell_parent(
            serde_json::json!({ "spawn": what.arg() }),
            cx,
        ));
    }
    Ok(spawn_elsewhere(what, cx)?.is_some())
}

pub fn spawn_elsewhere(what: &Open, cx: &mut App) -> Result<Option<u64>> {
    if !host::enabled(cx) {
        return Ok(None);
    }
    let proc = host::spawn(&what.arg(), cx)
        .map_err(|e| fail(say!("ウィンドウのプロセスを起動できませんでした: {e}", e)))?;
    Ok(Some(proc))
}

pub fn serve(cx: &mut App) {
    crate::session::serve_children(cx);
    ipc::on_window(
        |note, from, cx| {
            if note.get("closed_window").is_some() || note.get("closed").is_some() {
                crate::quit_if_no_windows(cx);
            }
            if let Some(from) = from {
                if crate::session::take_from_child(&note, from, cx) {
                    return;
                }
            }
            if note.get("quit").is_some() {
                crate::quit_app(cx);
                return;
            }
            let Some(what) = note.get("spawn").and_then(|v| v.as_str()) else {
                return;
            };
            let Some(open) = Open::parse(what) else {
                eprintln!(
                    "{}",
                    say!(
                        "別のウィンドウから、知らないウィンドウを頼まれました: {what}",
                        what
                    )
                );
                return;
            };
            if open == Open::Sync {
                crate::sync_window::open_anywhere(cx);
                return;
            }
            if let Err(error) = open_elsewhere(&open, cx) {
                crate::ai::shared(cx)
                    .update(cx, |s, cx| s.set_error(Some(error.to_string().into()), cx));
            }
        },
        cx,
    );
}

pub fn run(what: &str, store: malakt_core::Store) -> Result<()> {
    let open =
        Open::parse(what).ok_or_else(|| fail(say!("開くものが分かりません: {what}", what)))?;
    let (id, peer, inbox) = host::connect()
        .ok_or_else(|| {
            fail(say!(
                "アプリから起動されていません（{name} がありません）",
                name = host::ENV
            ))
        })?
        .map_err(|e| fail(say!("アプリにつなげませんでした: {e}", e)))?;
    gpui_kit::application()
        .with_assets(crate::Assets)
        .run(move |cx| {
            #[cfg(feature = "hangs")]
            crate::hangs::start(cx);
            ipc::attach_parent(peer, inbox, id, |cx| cx.quit(), cx);
            crate::init(store, cx);
            crate::browser::use_system_browser(cx);
            crate::skill_folders::connect(malakt_ai::tools::skill_home(), cx);
            crate::caldav::connect_system(cx);
            crate::autostart::use_system_here(cx);
            malakt_guard::start();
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
                                Some(say!("ウィンドウを開けませんでした: {error}", error).into()),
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
                let of = s.shell_of.clone();
                s.put_shell(crate::ai::ShellPlace::Window(at), of, cx)
            });
            handle.update(cx, |_, window, _| window.activate_window())?;
        }
        Open::Sync => {
            crate::sync_window::open(cx)?;
        }
        Open::Main(state) => {
            let (handle, _) = crate::open_window_with(state.as_deref().cloned(), cx)?;
            handle.update(cx, |_, window, _| window.activate_window())?;
        }
        Open::Behind(state) => {
            crate::open_window_behind((**state).clone(), cx)?;
            ipc::allow_foreground();
            ipc::tell_parent(serde_json::json!({ "behind": true }), cx);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Open;

    #[test]
    fn every_window_survives_the_command_line() {
        let state = crate::session::WindowState {
            nav: "ws:k3vq9mzt".into(),
            panel: Some("x8rd2wnf".into()),
            task: true,
            bounds: Some([12., 34., 560., 780.]),
            ..Default::default()
        };
        for open in [
            Open::Bots,
            Open::Threads("q7zt3wkp".into()),
            Open::Shell,
            Open::Sync,
            Open::Main(None),
            Open::Main(Some(Box::new(state.clone()))),
            Open::Behind(Box::new(state)),
        ] {
            assert_eq!(Open::parse(&open.arg()), Some(open));
        }
        assert_eq!(Open::parse("main:{"), None);
        assert_eq!(Open::parse("m2vx8rjd"), None);
    }
}
