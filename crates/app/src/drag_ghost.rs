use gpui_kit::*;
use malakt_words::say;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::far_drag::Carried;

pub const PAD: f32 = 24.;
const SIZE: Size<Pixels> = size(px(372.), px(96.));

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Native {
    Win32(isize),
    AppKit(usize),
    X11(u32),
    Fake(u64),
}

#[derive(Clone, Copy)]
pub struct GhostOs {
    pub native: fn(&Window) -> Option<Native>,
    pub prepare: fn(Native),
    pub place: fn(Native, Native, Point<Pixels>, f32),
}

impl Global for GhostOs {}

impl Default for GhostOs {
    fn default() -> Self {
        Self {
            native: os::native,
            prepare: os::prepare,
            place: os::place,
        }
    }
}

pub struct GhostView {
    carried: Carried,
}

impl GhostView {
    pub fn carried(&self) -> &Carried {
        &self.carried
    }
}

impl Render for GhostView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let at = point(px(PAD - 10.), px(PAD - 10.));
        div()
            .relative()
            .size_full()
            .child(crate::render::carried_chip(&self.carried, at, cx))
    }
}

pub struct Ghost {
    window: AnyWindowHandle,
    view: Entity<GhostView>,
    native: Native,
}

impl Ghost {
    pub fn window(&self) -> AnyWindowHandle {
        self.window
    }

    pub fn open(
        carried: &Carried,
        screen: Point<Pixels>,
        source: &Window,
        cx: &mut App,
    ) -> Option<Self> {
        let os = *cx.default_global::<GhostOs>();
        (os.native)(source)?;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(corner(screen), SIZE))),
            titlebar: None,
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let mut built = None;
        let opened = cx.open_window(options, |window, cx| {
            let view = cx.new(|_| GhostView {
                carried: carried.clone(),
            });
            built = Some(view.clone());
            cx.new(|cx| base::Root::new(view, window, cx).bg(transparent_black()))
        });
        let window: AnyWindowHandle = match opened {
            Ok(window) => window.into(),
            Err(error) => {
                eprintln!(
                    "{}",
                    say!(
                        "ドラッグ中の項目のウィンドウを開けませんでした: {error}",
                        error
                    )
                );
                return None;
            }
        };
        let native = window
            .update(cx, |_, window, _| (os.native)(window))
            .ok()
            .flatten();
        let (Some(native), Some(view)) = (native, built) else {
            close(window, cx);
            return None;
        };
        (os.prepare)(native);
        Some(Self {
            window,
            view,
            native,
        })
    }

    pub fn follow(&self, carried: &Carried, at: Point<Pixels>, source: &Window, cx: &mut App) {
        let os = *cx.default_global::<GhostOs>();
        let Some(from) = (os.native)(source) else {
            return;
        };
        self.view.update(cx, |view, cx| {
            if view.carried != *carried {
                view.carried = carried.clone();
                cx.notify();
            }
        });
        (os.place)(self.native, from, corner(at), source.scale_factor());
    }

    pub fn close(self, cx: &mut App) {
        close(self.window, cx);
    }
}

fn corner(pointer: Point<Pixels>) -> Point<Pixels> {
    pointer + point(px(10. - PAD), px(10. - PAD))
}

fn close(window: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    });
}

mod os {
    use super::*;

    pub fn native(window: &Window) -> Option<Native> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            #[cfg(target_os = "windows")]
            RawWindowHandle::Win32(handle) => Some(Native::Win32(handle.hwnd.get())),
            #[cfg(target_os = "macos")]
            RawWindowHandle::AppKit(handle) => {
                Some(Native::AppKit(handle.ns_view.as_ptr() as usize))
            }
            #[cfg(target_os = "linux")]
            RawWindowHandle::Xcb(handle) => {
                x11::usable().then(|| Native::X11(u32::from(handle.window)))
            }
            #[cfg(target_os = "linux")]
            RawWindowHandle::Xlib(handle) => {
                x11::usable().then_some(Native::X11(handle.window as u32))
            }
            _ => None,
        }
    }

    pub fn prepare(ghost: Native) {
        match ghost {
            #[cfg(target_os = "windows")]
            Native::Win32(hwnd) => win32::prepare(hwnd),
            #[cfg(target_os = "macos")]
            Native::AppKit(view) => appkit::prepare(view),
            #[cfg(target_os = "linux")]
            Native::X11(window) => x11::prepare(window),
            _ => {}
        }
    }

    pub fn place(ghost: Native, source: Native, at: Point<Pixels>, scale: f32) {
        match (ghost, source) {
            #[cfg(target_os = "windows")]
            (Native::Win32(ghost), Native::Win32(source)) => win32::place(ghost, source, at, scale),
            #[cfg(target_os = "macos")]
            (Native::AppKit(ghost), Native::AppKit(source)) => appkit::place(ghost, source, at),
            #[cfg(target_os = "linux")]
            (Native::X11(ghost), Native::X11(source)) => x11::place(ghost, source, at, scale),
            _ => {
                let _ = scale;
            }
        }
    }

    #[cfg(target_os = "windows")]
    mod win32 {
        use super::*;
        use windows::Win32::Foundation::{HWND, POINT};
        use windows::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        };
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, GWL_STYLE,
            HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
            WS_EX_NOACTIVATE, WS_POPUP, WS_VISIBLE,
        };

        fn hwnd(raw: isize) -> HWND {
            HWND(raw as *mut core::ffi::c_void)
        }

        pub fn prepare(ghost: isize) {
            unsafe {
                let style = GetWindowLongPtrW(hwnd(ghost), GWL_EXSTYLE);
                SetWindowLongPtrW(
                    hwnd(ghost),
                    GWL_EXSTYLE,
                    style | WS_EX_NOACTIVATE.0 as isize,
                );
                SetWindowLongPtrW(hwnd(ghost), GWL_STYLE, (WS_POPUP.0 | WS_VISIBLE.0) as isize);
                let _ = SetWindowPos(
                    hwnd(ghost),
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                let border = DWMWA_COLOR_NONE;
                let _ = DwmSetWindowAttribute(
                    hwnd(ghost),
                    DWMWA_BORDER_COLOR,
                    (&raw const border).cast(),
                    size_of_val(&border) as u32,
                );
                let corners = DWMWCP_DONOTROUND.0;
                let _ = DwmSetWindowAttribute(
                    hwnd(ghost),
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&raw const corners).cast(),
                    size_of_val(&corners) as u32,
                );
            }
        }

        pub fn place(ghost: isize, source: isize, at: Point<Pixels>, scale: f32) {
            let mut spot = POINT {
                x: (f32::from(at.x) * scale).round() as i32,
                y: (f32::from(at.y) * scale).round() as i32,
            };
            unsafe {
                if !ClientToScreen(hwnd(source), &mut spot).as_bool() {
                    return;
                }
                if let Err(error) = SetWindowPos(
                    hwnd(ghost),
                    Some(HWND_TOPMOST),
                    spot.x,
                    spot.y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                ) {
                    eprintln!(
                        "{}",
                        malakt_words::say!(
                            "ドラッグ中の項目のウィンドウを動かせませんでした: {error}",
                            error
                        )
                    );
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    mod appkit {
        use super::*;
        use objc2::msg_send;
        use objc2::runtime::AnyObject;
        use objc2_foundation::{NSPoint, NSRect};

        unsafe fn window_of(view: usize) -> Option<*mut AnyObject> {
            let view = view as *mut AnyObject;
            let window: *mut AnyObject = unsafe { msg_send![view, window] };
            (!window.is_null()).then_some(window)
        }

        pub fn prepare(ghost: usize) {
            unsafe {
                let Some(window) = window_of(ghost) else {
                    return;
                };
                let _: () = msg_send![window, setIgnoresMouseEvents: true];
                let _: () = msg_send![window, setHasShadow: false];
            }
        }

        pub fn place(ghost: usize, source: usize, at: Point<Pixels>) {
            unsafe {
                let (Some(ghost), Some(source)) = (window_of(ghost), window_of(source)) else {
                    return;
                };
                let frame: NSRect = msg_send![source, frame];
                let content: *mut AnyObject = msg_send![source, contentView];
                if content.is_null() {
                    return;
                }
                let inner: NSRect = msg_send![content, frame];
                let corner = NSPoint::new(
                    frame.origin.x + f64::from(f32::from(at.x)),
                    frame.origin.y + inner.size.height - f64::from(f32::from(at.y)),
                );
                let _: () = msg_send![ghost, setFrameTopLeftPoint: corner];
            }
        }
    }

    #[cfg(target_os = "linux")]
    mod x11 {
        use super::*;
        use std::cell::OnceCell;
        use x11rb::connection::Connection;
        use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
        use x11rb::protocol::xproto::{
            ClipOrdering, ConfigureWindowAux, ConnectionExt as _, StackMode,
        };
        use x11rb::rust_connection::RustConnection;

        struct Server {
            conn: RustConnection,
            root: u32,
            composited: bool,
        }

        thread_local! {
            static SERVER: OnceCell<Option<Server>> = const { OnceCell::new() };
        }

        fn connect() -> Option<Server> {
            let (conn, screen) = x11rb::connect(None).ok()?;
            let root = conn.setup().roots[screen].root;
            let manager = conn
                .intern_atom(false, format!("_NET_WM_CM_S{screen}").as_bytes())
                .ok()?
                .reply()
                .ok()?
                .atom;
            let composited = conn.get_selection_owner(manager).ok()?.reply().ok()?.owner != 0;
            Some(Server {
                conn,
                root,
                composited,
            })
        }

        fn with<T>(run: impl FnOnce(&Server) -> Option<T>) -> Option<T> {
            SERVER.with(|server| server.get_or_init(connect).as_ref().and_then(run))
        }

        pub fn usable() -> bool {
            with(|server| Some(server.composited)).unwrap_or(false)
        }

        pub fn prepare(ghost: u32) {
            with(|server| {
                server
                    .conn
                    .shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, ghost, 0, 0, &[])
                    .ok()?;
                server.conn.flush().ok()
            });
        }

        pub fn place(ghost: u32, source: u32, at: Point<Pixels>, scale: f32) {
            with(|server| {
                let x = (f32::from(at.x) * scale).round() as i16;
                let y = (f32::from(at.y) * scale).round() as i16;
                let spot = server
                    .conn
                    .translate_coordinates(source, server.root, x, y)
                    .ok()?
                    .reply()
                    .ok()?;
                let aux = ConfigureWindowAux::new()
                    .x(i32::from(spot.dst_x))
                    .y(i32::from(spot.dst_y))
                    .stack_mode(StackMode::ABOVE);
                server.conn.configure_window(ghost, &aux).ok()?;
                server.conn.flush().ok()
            });
        }
    }
}
