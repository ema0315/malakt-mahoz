use std::path::Path;

use gpui_kit::App;
use malakt_core::{artifact, attachmentlink, commentlink, home, tasklink, wslink};

use crate::MainOp;

pub const POMODORO: &str = "malakt-mahoz://pomodoro";
pub const TIMER: &str = "malakt-mahoz://timer";

pub fn open_asked(dir: &Path, cx: &mut App) {
    if !crate::db::shared(cx).read(cx).unlocked || crate::ipc::is_child(cx) {
        return;
    }
    for url in home::take_opens(dir) {
        open(&url, cx);
    }
}

fn open(url: &str, cx: &mut App) {
    match url {
        POMODORO => return crate::pomodoro::show(cx),
        TIMER => return crate::timer::show(cx),
        home::SYNC_LINK => return crate::sync_window::open_anywhere(cx),
        _ => {}
    }
    let after = |prefix: &str| url.strip_prefix(prefix).map(str::to_owned);
    if let Some(id) = after(tasklink::PREFIX) {
        return crate::in_recent_task_window(&MainOp::OpenTask(id), cx);
    }
    if let Some(id) = after(wslink::PREFIX) {
        return crate::in_recent_task_window(&MainOp::OpenWorkspace(id), cx);
    }
    if crate::recent_task_window(cx).is_none() {
        if let Err(error) = crate::open_main_window_anywhere(None, cx) {
            eprintln!("ウィンドウを開けませんでした: {error}");
        }
    }
    if let Some(id) = commentlink::id_of(url) {
        crate::in_recent_task_window(&MainOp::OpenComment(id.to_owned()), cx);
    } else if let Some(id) = attachmentlink::id_of(url) {
        crate::in_recent_task_window(&MainOp::ViewAttachment(id.to_owned()), cx);
    } else if artifact::id_of(url).is_some() {
        if let Some(window) = crate::recent_task_window(cx) {
            let _ = window.update(cx, |_, window, cx| {
                crate::browser::open(url, window, cx);
                window.activate_window();
            });
        }
    }
}
