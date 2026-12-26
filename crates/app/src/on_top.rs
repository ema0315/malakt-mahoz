use malakt_words::say;
use std::collections::{HashMap, HashSet};

use gpui_kit::component::notification::Notification;
use gpui_kit::component::WindowExt;
use gpui_kit::{AnyWindowHandle, App, Global, Window, WindowId};
use malakt_core::Store;
use serde_json::{json, Map, Value};

pub const SETTING: &str = "window.on_top";
pub const ASK_PREFIX: &str = "window.on_top.ask.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Task,
    Pomodoro,
    Timer,
    Chat,
    Shell,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Task,
        Kind::Pomodoro,
        Kind::Timer,
        Kind::Chat,
        Kind::Shell,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Kind::Task => "task",
            Kind::Pomodoro => "pomodoro",
            Kind::Timer => "timer",
            Kind::Chat => "chat",
            Kind::Shell => "shell",
        }
    }

    pub fn parse(key: &str) -> Result<Kind, String> {
        Kind::ALL
            .into_iter()
            .find(|kind| kind.key() == key)
            .ok_or_else(|| {
                say!(
                    "window は task / pomodoro / timer / chat / shell のどれかです: {key}",
                    key
                )
            })
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Task => say!("タスクのウィンドウ"),
            Kind::Pomodoro => say!("ポモドーロのウィンドウ"),
            Kind::Timer => say!("タイマーのウィンドウ"),
            Kind::Chat => say!("bots のウィンドウ"),
            Kind::Shell => say!("シェルのウィンドウ"),
        }
    }
}

#[derive(Default)]
pub(crate) struct Pinned {
    on: HashSet<WindowId>,
    kinds: HashMap<WindowId, Kind>,
}

impl Global for Pinned {}

pub fn is_on(window: &Window, cx: &App) -> bool {
    is_on_id(window.window_handle().window_id(), cx)
}

fn is_on_id(id: WindowId, cx: &App) -> bool {
    cx.try_global::<Pinned>()
        .is_some_and(|pinned| pinned.on.contains(&id))
}

pub fn set(window: &mut Window, on: bool, cx: &mut App) -> Result<(), String> {
    native(window, on)?;
    let id = window.window_handle().window_id();
    let pinned = cx.default_global::<Pinned>();
    if on {
        pinned.on.insert(id);
    } else {
        pinned.on.remove(&id);
    }
    let kind = pinned.kinds.get(&id).copied();
    window.refresh();
    match kind {
        Some(kind @ (Kind::Pomodoro | Kind::Timer | Kind::Chat | Kind::Shell)) => {
            remember(kind, on, cx)
        }
        _ => Ok(()),
    }
}

pub fn toggle(window: &mut Window, cx: &mut App) {
    let on = !is_on(window, cx);
    if let Err(error) = set(window, on, cx) {
        fail(window, error, cx);
    }
}

pub(crate) fn pin(
    size: gpui_kit::component::Size,
    window: &Window,
    cx: &App,
) -> Option<gpui_kit::AnyElement> {
    use gpui_kit::component::button::ButtonVariants;
    use gpui_kit::component::{ActiveTheme, Placement, Sizable};
    use gpui_kit::Styled;
    if !is_on(window, cx) {
        return None;
    }
    let primary = cx.theme().primary;
    Some(crate::feel::gloss(
        crate::press::button("window-on-top")
            .icon(crate::render::app_icon("pin").text_color(primary))
            .ghost()
            .with_size(size)
            .tooltip(say!("最前面の表示を解除"))
            .tooltip_placement(Placement::Bottom)
            .on_click(|_, window, cx| toggle(window, cx)),
    ))
}

fn fail(window: &mut Window, error: String, cx: &mut App) {
    window.push_notification(Notification::error(error).title(say!("最前面の表示")), cx);
}

pub fn opened(handle: AnyWindowHandle, kind: Kind, on: Option<bool>, cx: &mut App) {
    crate::far_drag::opened(handle, cx);
    crate::guard_close(handle, cx);
    crate::ipc::window_opened(handle, cx);
    cx.default_global::<Pinned>()
        .kinds
        .insert(handle.window_id(), kind);
    let on = on.unwrap_or_else(|| saved(kind, cx));
    if !on {
        return;
    }
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, cx| {
            if let Err(error) = set(window, true, cx) {
                fail(window, error, cx);
            }
        });
    });
}

pub fn saved(kind: Kind, cx: &App) -> bool {
    stored(&crate::db::shared(cx).read(cx).store)
        .ok()
        .and_then(|all| all.get(kind.key()).and_then(Value::as_bool))
        .unwrap_or(false)
}

fn remember(kind: Kind, on: bool, cx: &mut App) -> Result<(), String> {
    crate::db::shared(cx).update(cx, |db, _| save_kind(&mut db.store, kind, on))
}

fn save_kind(store: &mut Store, kind: Kind, on: bool) -> Result<(), String> {
    let mut map: Map<String, Value> = store
        .setting(SETTING)
        .map_err(|e| e.to_string())?
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    map.insert(kind.key().into(), Value::Bool(on));
    store
        .set_setting(SETTING, Some(&Value::Object(map).to_string()))
        .map_err(|e| {
            say!(
                "{window}を最前面に出すかを保存できませんでした: {e}",
                window = kind.label(),
                e
            )
        })
}

pub fn stored(store: &Store) -> Result<Map<String, Value>, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let mut all: Map<String, Value> = store
        .setting(SETTING)
        .map_err(core)?
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let main = store
        .setting(crate::session::SETTING)
        .map_err(core)?
        .and_then(|text| serde_json::from_str::<Vec<crate::session::WindowState>>(&text).ok())
        .and_then(|windows| windows.first().map(|w| w.on_top))
        .unwrap_or(false);
    all.insert(Kind::Task.key().into(), Value::Bool(main));
    let mut out = Map::new();
    for kind in Kind::ALL {
        let on = all
            .get(kind.key())
            .and_then(Value::as_bool)
            .unwrap_or(false);
        out.insert(kind.key().into(), Value::Bool(on));
    }
    Ok(out)
}

pub fn ask(store: &mut Store, kind: Kind, on: bool) -> Result<(), String> {
    store
        .set_setting(
            &format!("{ASK_PREFIX}{}", kind.key()),
            Some(if on { "1" } else { "0" }),
        )
        .map_err(|e| {
            say!(
                "{window}の切り替えを頼めませんでした: {e}",
                window = kind.label(),
                e
            )
        })
}

pub fn find(kind: Kind, cx: &App) -> Option<AnyWindowHandle> {
    let open = cx.windows();
    let handle = match kind {
        Kind::Task => crate::recent_task_window(cx),
        Kind::Pomodoro => crate::pomodoro::window(cx),
        Kind::Timer => crate::timer::window(cx),
        Kind::Chat => crate::ai::shared(cx)
            .read(cx)
            .chat_window
            .and_then(|r| crate::ipc::local_window(r, cx)),
        Kind::Shell => match crate::ai::shared(cx).read(cx).shell_place {
            crate::ai::ShellPlace::Window(handle) => crate::ipc::local_window(handle, cx),
            _ => None,
        },
    };
    handle.filter(|h| open.contains(h))
}

pub fn set_kind(
    kind: Kind,
    target: Option<AnyWindowHandle>,
    on: bool,
    cx: &mut App,
) -> Result<(), String> {
    match target.or_else(|| find(kind, cx)) {
        Some(handle) => handle
            .update(cx, |_, window, cx| set(window, on, cx))
            .map_err(|_| say!("{window}は閉じられました", window = kind.label()))?,
        None if kind == Kind::Task => Err(say!("タスクのウィンドウが開いていません").into()),
        None => remember(kind, on, cx),
    }
}

pub fn states(task: bool, cx: &App) -> Value {
    let mut out = Map::new();
    for kind in Kind::ALL {
        let on = match (kind, find(kind, cx)) {
            (Kind::Task, _) => task,
            (_, Some(handle)) => is_on_id(handle.window_id(), cx),
            (_, None) => saved(kind, cx),
        };
        out.insert(kind.key().into(), json!(on));
    }
    Value::Object(out)
}

pub fn answer_asks(cx: &mut App) {
    let mut asks = Vec::new();
    let result = crate::db::shared(cx).update(cx, |db, _| {
        for kind in Kind::ALL {
            let key = format!("{ASK_PREFIX}{}", kind.key());
            let Some(value) = db.store.setting(&key)? else {
                continue;
            };
            db.store.set_setting(&key, None)?;
            asks.push((kind, value == "1"));
        }
        Ok::<_, malakt_core::Error>(())
    });
    let mut failed: Vec<String> = Vec::new();
    if let Err(e) = result {
        failed.push(say!(
            "MCP からの最前面の表示の切り替えを読めませんでした: {e}",
            e
        ));
    }
    for (kind, on) in asks {
        if let Err(e) = set_kind(kind, None, on, cx) {
            failed.push(e);
        }
    }
    if failed.is_empty() {
        return;
    }
    if let Some(here) = crate::recent_windows(cx).into_iter().next() {
        let text = failed.join("\n");
        let _ = here.update(cx, |_, window, cx| fail(window, text, cx));
    }
}

fn native(window: &Window, on: bool) -> Result<(), String> {
    use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle};
    let raw = match HasWindowHandle::window_handle(window) {
        Ok(handle) => handle.as_raw(),
        Err(HandleError::NotSupported) => return Ok(()),
        Err(e) => return Err(say!("ウィンドウの番号を読めませんでした: {e}", e)),
    };
    match raw {
        #[cfg(target_os = "windows")]
        RawWindowHandle::Win32(handle) => windows(handle.hwnd.get(), on),
        #[cfg(target_os = "macos")]
        RawWindowHandle::AppKit(handle) => macos(handle.ns_view.as_ptr(), on),
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xcb(handle) => x11(u32::from(handle.window), on),
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xlib(handle) => x11(handle.window as u32, on),
        #[cfg(target_os = "linux")]
        RawWindowHandle::Wayland(_) => Err(say!(
            "Wayland では、ウィンドウを最前面に表示できません（X11 のセッションで使えます）"
        )
        .into()),
        _ => Err(say!("この OS では、ウィンドウを最前面に表示できません").into()),
    }
}

#[cfg(target_os = "windows")]
fn windows(hwnd: isize, on: bool) -> Result<(), String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };
    let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe {
        SetWindowPos(
            HWND(hwnd as *mut core::ffi::c_void),
            Some(after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
    .map_err(|e| say!("ウィンドウを最前面に表示できませんでした: {e}", e))
}

#[cfg(target_os = "macos")]
fn macos(view: *mut core::ffi::c_void, on: bool) -> Result<(), String> {
    const NORMAL: isize = 0;
    const FLOATING: isize = 3;
    let view = view.cast::<objc2::runtime::AnyObject>();
    unsafe {
        let native: *mut objc2::runtime::AnyObject = objc2::msg_send![view, window];
        if native.is_null() {
            return Err(say!(
                "ウィンドウを最前面に表示できませんでした: ウィンドウが見つかりません"
            )
            .into());
        }
        let level = if on { FLOATING } else { NORMAL };
        let _: () = objc2::msg_send![native, setLevel: level];
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn x11(window: u32, on: bool) -> Result<(), String> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask};
    let failed =
        |e: &dyn std::fmt::Display| say!("ウィンドウを最前面に表示できませんでした: {e}", e);
    let (conn, screen) = x11rb::connect(None).map_err(|e| failed(&e))?;
    let root = conn.setup().roots[screen].root;
    let atom = |name: &[u8]| -> Result<u32, String> {
        Ok(conn
            .intern_atom(false, name)
            .map_err(|e| failed(&e))?
            .reply()
            .map_err(|e| failed(&e))?
            .atom)
    };
    let state = atom(b"_NET_WM_STATE")?;
    let above = atom(b"_NET_WM_STATE_ABOVE")?;
    let event = ClientMessageEvent::new(32, window, state, [u32::from(on), above, 0, 1, 0]);
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        event,
    )
    .map_err(|e| failed(&e))?;
    conn.flush().map_err(|e| failed(&e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{ask, stored, Kind, ASK_PREFIX};

    #[test]
    fn every_kind_names_its_window() {
        let labels: Vec<&str> = Kind::ALL.iter().map(|k| k.label()).collect();
        assert_eq!(
            labels,
            [
                "タスクのウィンドウ",
                "ポモドーロのウィンドウ",
                "タイマーのウィンドウ",
                "bots のウィンドウ",
                "シェルのウィンドウ",
            ]
        );
    }

    #[test]
    fn kinds_round_trip() {
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.key()), Ok(kind));
        }
        assert!(Kind::parse("popup").is_err());
    }

    #[test]
    fn stored_reads_the_main_window_and_the_other_kinds() {
        let mut store = malakt_core::Store::open_in_memory().unwrap();
        let all = stored(&store).unwrap();
        assert!(Kind::ALL.iter().all(|k| all[k.key()] == false));
        store
            .set_setting(super::SETTING, Some(r#"{"pomodoro":true}"#))
            .unwrap();
        store
            .set_setting(
                crate::session::SETTING,
                Some(r#"[{"on_top":true},{"on_top":false}]"#),
            )
            .unwrap();
        let all = stored(&store).unwrap();
        assert_eq!(all["task"], true);
        assert_eq!(all["pomodoro"], true);
        assert_eq!(all["chat"], false);
        ask(&mut store, Kind::Shell, true).unwrap();
        assert_eq!(
            store
                .setting(&format!("{ASK_PREFIX}shell"))
                .unwrap()
                .as_deref(),
            Some("1")
        );
    }
}
