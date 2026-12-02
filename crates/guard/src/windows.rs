use std::collections::HashMap;
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetAsyncKeyState, IsWindowEnabled, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetCursorPos, GetSystemMetrics, GetWindow, GetWindowLongPtrW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, PostMessageW,
    SendMessageTimeoutW, SetWindowLongPtrW, SetWindowPos, WindowFromPoint, GA_ROOT, GWL_STYLE,
    GW_HWNDNEXT, GW_OWNER, SMTO_ABORTIFHUNG, SM_SWAPBUTTON, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WM_CLOSE, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_MOVE,
    WM_NCDESTROY, WM_NULL,
};

use crate::{Clicks, Hwnd, Moving, Rect, Step, Stuck};

const POLL: Duration = Duration::from_millis(15);
const SWEEP: Duration = Duration::from_millis(500);
const DEPTH: usize = 4096;

static CLOSE: Mutex<Option<HashMap<Hwnd, Rect>>> = Mutex::new(None);

fn handle(hwnd: Hwnd) -> HWND {
    HWND(hwnd as *mut core::ffi::c_void)
}

fn number(hwnd: HWND) -> Hwnd {
    hwnd.0 as Hwnd
}

pub fn close_button(hwnd: Hwnd, rect: Rect) {
    CLOSE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(HashMap::new)
        .insert(hwnd, rect);
}

pub fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("window-guard".into())
            .spawn(watch);
    });
}

fn watch() {
    let mut clicks = Clicks::default();
    let mut stuck = Stuck::default();
    let mut down = false;
    let mut swept = Instant::now();
    loop {
        std::thread::sleep(POLL);
        let now = Instant::now();
        let pressed = button_down();
        if pressed != down {
            down = pressed;
            let on = close_at_cursor();
            if pressed {
                clicks.press(on);
            } else {
                let enabled = on.is_some_and(enabled);
                if let Some(step) = clicks.release(now, on, enabled) {
                    act(step);
                }
            }
        }
        for step in clicks.tick(now, open) {
            act(step);
        }
        if now.duration_since(swept) >= SWEEP {
            swept = now;
            forget_closed();
            for hwnd in stuck.tick(now, &blocked()) {
                enable(hwnd);
            }
        }
    }
}

fn act(step: Step) {
    match step {
        Step::Close(hwnd) => unsafe {
            let _ = PostMessageW(Some(handle(hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0));
        },
        Step::Exit => std::process::exit(0),
    }
}

fn button_down() -> bool {
    let key = if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        VK_RBUTTON
    } else {
        VK_LBUTTON
    };
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

fn open(hwnd: Hwnd) -> bool {
    let hwnd = handle(hwnd);
    unsafe { IsWindow(Some(hwnd)).as_bool() && IsWindowVisible(hwnd).as_bool() }
}

fn enabled(hwnd: Hwnd) -> bool {
    unsafe { IsWindowEnabled(handle(hwnd)).as_bool() }
}

fn forget_closed() {
    if let Some(close) = CLOSE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
    {
        close.retain(|hwnd, _| unsafe { IsWindow(Some(handle(*hwnd))).as_bool() });
    }
}

fn close_at_cursor() -> Option<Hwnd> {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.ok()?;
    let close: Vec<(Hwnd, Rect)> = CLOSE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()?
        .iter()
        .map(|(hwnd, rect)| (*hwnd, *rect))
        .collect();
    let under = unsafe { GetAncestor(WindowFromPoint(at), GA_ROOT) };
    close
        .into_iter()
        .map(|(hwnd, rect)| (handle(hwnd), rect))
        .find_map(|(hwnd, rect)| {
            if !open(number(hwnd)) || unsafe { IsIconic(hwnd).as_bool() } {
                return None;
            }
            let mut origin = POINT::default();
            if !unsafe { ClientToScreen(hwnd, &mut origin).as_bool() } {
                return None;
            }
            if !rect.moved(origin.x, origin.y).contains(at.x, at.y) {
                return None;
            }
            let shown = if enabled(number(hwnd)) {
                under == hwnd
            } else {
                above(hwnd, under)
            };
            shown.then_some(number(hwnd))
        })
}

fn above(hwnd: HWND, under: HWND) -> bool {
    if under.is_invalid() {
        return true;
    }
    let mut next = hwnd;
    for _ in 0..DEPTH {
        next = match unsafe { GetWindow(next, GW_HWNDNEXT) } {
            Ok(next) if !next.is_invalid() => next,
            _ => return false,
        };
        if next == under {
            return true;
        }
    }
    false
}

struct Seen {
    hwnd: HWND,
    owner: HWND,
    mine: bool,
}

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    let list = unsafe { &mut *(list.0 as *mut Vec<Seen>) };
    if unsafe { IsWindowVisible(hwnd).as_bool() } {
        let mut process = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
        list.push(Seen {
            hwnd,
            owner: unsafe { GetWindow(hwnd, GW_OWNER) }.unwrap_or_default(),
            mine: process == unsafe { GetCurrentProcessId() },
        });
    }
    BOOL(1)
}

fn blocked() -> Vec<Hwnd> {
    let mut seen: Vec<Seen> = Vec::new();
    if unsafe { EnumWindows(Some(collect), LPARAM(&mut seen as *mut Vec<Seen> as isize)) }.is_err()
    {
        return Vec::new();
    }
    seen.iter()
        .filter(|w| w.mine && !enabled(number(w.hwnd)))
        .filter(|w| !seen.iter().any(|other| other.owner == w.hwnd))
        .map(|w| number(w.hwnd))
        .collect()
}

fn enable(hwnd: Hwnd) {
    let hwnd = handle(hwnd);
    let mut answer = 0usize;
    let alive = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            200,
            Some(&mut answer),
        )
    };
    if alive.0 != 0 {
        let _ = unsafe { EnableWindow(hwnd, true) };
    }
}

static MOVING: Mutex<Option<HashMap<Hwnd, Moving>>> = Mutex::new(None);
const MOVE_HOOK: usize = 0x6d61_6c6b;

fn moving<T>(hwnd: HWND, change: impl FnOnce(&mut Moving) -> T) -> Option<T> {
    MOVING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()?
        .get_mut(&number(hwnd))
        .map(change)
}

pub fn smooth_move(hwnd: Hwnd) {
    {
        let mut hooked = MOVING.lock().unwrap_or_else(PoisonError::into_inner);
        let hooked = hooked.get_or_insert_with(HashMap::new);
        if hooked.contains_key(&hwnd) {
            return;
        }
        hooked.insert(hwnd, Moving::default());
    }
    caption(handle(hwnd));
    if !unsafe { SetWindowSubclass(handle(hwnd), Some(hold_moves), MOVE_HOOK, 0) }.as_bool() {
        forget_moving(handle(hwnd));
    }
}

fn caption(hwnd: HWND) {
    let Some(style) = crate::captioned(unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) }) else {
        return;
    };
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn forget_moving(hwnd: HWND) {
    if let Some(hooked) = MOVING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
    {
        hooked.remove(&number(hwnd));
    }
}

unsafe extern "system" fn hold_moves(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match message {
        WM_ENTERSIZEMOVE => {
            moving(hwnd, Moving::begin);
        }
        WM_MOVE => {
            if moving(hwnd, Moving::moved) == Some(true) {
                return LRESULT(0);
            }
        }
        WM_EXITSIZEMOVE => {
            if moving(hwnd, Moving::end) == Some(true) {
                let mut origin = POINT::default();
                if unsafe { ClientToScreen(hwnd, &mut origin).as_bool() } {
                    let place = (origin.x as u16 as u32) | ((origin.y as u16 as u32) << 16);
                    unsafe { DefSubclassProc(hwnd, WM_MOVE, WPARAM(0), LPARAM(place as isize)) };
                }
            }
        }
        WM_NCDESTROY => {
            forget_moving(hwnd);
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(hold_moves), MOVE_HOOK) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetWindowLongPtrW, GWL_STYLE, WINDOW_EX_STYLE,
        WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
    };

    #[test]
    fn borderless_window_gets_a_caption_for_the_system_to_move_it_while_it_hangs() {
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!(""),
                WS_SYSMENU | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX,
                0,
                0,
                320,
                240,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        super::smooth_move(super::number(hwnd));
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
        assert_eq!(style & crate::CAPTION, crate::CAPTION);
        unsafe { DestroyWindow(hwnd) }.unwrap();
    }
}
