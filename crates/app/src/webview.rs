use std::cell::RefCell;
use std::rc::{Rc, Weak};
#[cfg(any(windows, target_os = "macos"))]
use std::sync::Arc;

#[cfg(any(windows, target_os = "macos"))]
use gpui_kit::RenderImage;
use gpui_kit::{Bounds, Corners, Pixels, Window};
use malakt_link::cookies::Cookie;
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};
use wry::cookie::{time::OffsetDateTime, Cookie as Raw, SameSite};
use wry::{dpi, NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

use crate::browser::{Engine, Event, PdfDone, Route, Setup, Shot, WindowHint, Zoom};
use crate::downloads::Note;
use crate::page_tone::Tone;

thread_local! {
    static CONTEXT: RefCell<Option<WebContext>> = const { RefCell::new(None) };
}

#[cfg(windows)]
const WINDOWS_CACHE_BYTES: u64 = 64 * 1024 * 1024;

const FOCUS_SCRIPT: &str = r#"(() => {
  const post = (m) => { try { window.ipc.postMessage(m); } catch (_) {} };
  const tell = () => post("focus");
  window.addEventListener("mousedown", tell, true);
  const user = (e) => { if (e.isTrusted) post("user"); };
  window.addEventListener("mousedown", user, true);
  window.addEventListener("keydown", user, true);
  window.addEventListener("focusin", tell, true);
  window.addEventListener("mouseover", (e) => { if (!e.relatedTarget) post("enter"); }, true);
  window.addEventListener("mouseout", (e) => { if (!e.relatedTarget) post("leave"); }, true);
})();"#;

const MOVE_SCRIPT: &str = r#"(() => {
  const tell = () => { try { window.ipc.postMessage("moved"); } catch (_) {} };
  for (const name of ["pushState", "replaceState"]) {
    const original = history[name];
    if (typeof original !== "function") continue;
    history[name] = function (...args) {
      const result = original.apply(this, args);
      tell();
      return result;
    };
  }
  window.addEventListener("popstate", tell);
  window.addEventListener("hashchange", tell);
})();"#;

const ZOOM_SCRIPT: &str = r#"(() => {
  const top = window.top === window;
  const mac = /Mac/.test(navigator.platform || "");
  const send = (step) => {
    try {
      if (top) window.ipc.postMessage("zoom:" + step);
      else window.top.postMessage({ malaktZoom: step }, "*");
    } catch (_) {}
  };
  const lock = () => {
    try {
      if (top) window.ipc.postMessage("lock");
      else window.top.postMessage({ malaktLock: true }, "*");
    } catch (_) {}
  };
  if (top) {
    window.addEventListener("message", (e) => {
      if (e.data && e.data.malaktLock === true) { lock(); return; }
      const step = e.data && e.data.malaktZoom;
      if (step === "in" || step === "out" || step === "reset") send(step);
    });
  }
  let sum = 0, last = 0;
  window.addEventListener("wheel", (e) => {
    if (!e.ctrlKey || e.defaultPrevented) return;
    e.preventDefault();
    const now = Date.now();
    if (now - last > 400) sum = 0;
    last = now;
    sum += e.deltaMode === 0 ? e.deltaY : e.deltaY * 40;
    if (Math.abs(sum) < 40) return;
    send(sum < 0 ? "in" : "out");
    sum = 0;
  }, { passive: false });
  window.addEventListener("keydown", (e) => {
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    if (e.shiftKey && e.code === "KeyL" && (mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey)) {
      e.preventDefault();
      lock();
      return;
    }
    let step = null;
    if (e.key === "+" || e.key === "=" || e.key === ";" || e.code === "NumpadAdd") step = "in";
    else if (e.key === "-" || e.code === "NumpadSubtract") step = "out";
    else if (e.key === "0" || e.code === "Numpad0") step = "reset";
    if (!step) return;
    e.preventDefault();
    send(step);
  }, true);
})();"#;

const POPUP_SCRIPT: &str = r#"(() => {
  const top = window.top === window;
  const kinds = /^(popup|window|menu):/;
  const send = (body) => {
    try {
      if (top) window.ipc.postMessage(body);
      else window.top.postMessage({ malaktPopup: body }, "*");
    } catch (_) {}
  };
  if (top) {
    window.addEventListener("message", (e) => {
      const body = e.data && e.data.malaktPopup;
      if (typeof body === "string" && kinds.test(body)) send(body);
    });
  }
  const link = (e) => {
    const path = e.composedPath ? e.composedPath() : [e.target];
    for (const el of path) {
      if (!el || !el.matches || !el.matches("a[href], area[href]")) continue;
      return typeof el.href === "string" && /^https?:/i.test(el.href) ? el.href : null;
    }
    return null;
  };
  let last = 0;
  const pressed = (e) => {
    const url = link(e);
    if (!url) return;
    if (e.button === 0 && e.shiftKey && !e.ctrlKey && !e.metaKey) {
      send("window:");
      return;
    }
    if (e.button !== 1) return;
    const stop = Event.prototype.preventDefault;
    let cancelled = false;
    try {
      Object.defineProperty(e, "preventDefault", {
        configurable: true,
        value: () => { cancelled = true; stop.call(e); },
      });
    } catch (_) {}
    stop.call(e);
    const now = Date.now();
    if (now - last < 400) return;
    last = now;
    setTimeout(() => {
      if (!cancelled) send("popup:" + url);
      else last = 0;
    }, 0);
  };
  window.addEventListener("auxclick", pressed, true);
  window.addEventListener("click", pressed, true);
  if (__MENU__) {
    let armed = false;
    window.addEventListener("contextmenu", (e) => {
      const url = link(e);
      if (url) {
        armed = true;
        send("menu:" + url);
      }
    }, true);
    const done = () => {
      if (!armed) return;
      armed = false;
      send("menu:");
    };
    window.addEventListener("mousedown", done, true);
    window.addEventListener("keydown", done, true);
  }
})();"#;

fn popup_script() -> String {
    POPUP_SCRIPT.replace("__MENU__", if cfg!(windows) { "false" } else { "true" })
}

fn popup_url(body: &str) -> Option<&str> {
    body.strip_prefix("popup:")
        .filter(|url| crate::browser::is_web(url))
}

fn window_hint(body: &str) -> Option<WindowHint> {
    if body == "user" {
        return Some(WindowHint::User);
    }
    if body == "window:" {
        return Some(WindowHint::Pressed);
    }
    let url = body.strip_prefix("menu:")?;
    if url.is_empty() {
        return Some(WindowHint::Menu(None));
    }
    crate::browser::is_web(url).then(|| WindowHint::Menu(Some(url.to_owned())))
}

const KEY_SCRIPT: &str = r#"(() => {
  const take = new Set(__TAKE__);
  const soft = new Set(__SOFT__);
  const top = window.top === window;
  const send = (key) => {
    try {
      if (top) window.ipc.postMessage("key:" + key);
      else window.top.postMessage({ malaktKey: key }, "*");
    } catch (_) {}
  };
  try {
    const print = window.print.bind(window);
    Object.defineProperty(window, "__malaktPrint", { value: print });
    window.print = () => send(__PRINT__);
  } catch (_) {}
  if (top) {
    window.addEventListener("message", (e) => {
      const key = e.data && e.data.malaktKey;
      if (typeof key === "string" && (take.has(key) || soft.has(key))) send(key);
    });
  }
  const named = {
    ArrowLeft: "left", ArrowRight: "right", Tab: "tab", PageUp: "pageup", PageDown: "pagedown",
    BracketLeft: "[", BracketRight: "]", Comma: ",", Slash: "/",
  };
  const name = (e) => {
    const code = e.code || "";
    if (/^Key[A-Z]$/.test(code)) return code.slice(3).toLowerCase();
    if (/^Digit[0-9]$/.test(code)) return code.slice(5);
    if (/^F([1-9]|1[0-2])$/.test(e.key)) return e.key.toLowerCase();
    return named[code] || named[e.key] || null;
  };
  window.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    const key = name(e);
    if (!key) return;
    const combo = (e.ctrlKey ? "ctrl-" : "") + (e.altKey ? "alt-" : "") +
      (e.shiftKey ? "shift-" : "") + (e.metaKey ? "cmd-" : "") + key;
    if (take.has(combo)) {
      e.preventDefault();
      e.stopImmediatePropagation();
      send(combo);
    } else if (soft.has(combo)) {
      setTimeout(() => { if (!e.defaultPrevented) send(combo); }, 0);
    }
  }, true);
})();"#;

fn key_script() -> String {
    let keys = crate::shell_keys::page_keys();
    let list = |keys: &[String]| serde_json::Value::from(keys.to_vec()).to_string();
    KEY_SCRIPT
        .replace("__TAKE__", &list(&keys.take))
        .replace("__SOFT__", &list(&keys.soft))
        .replace(
            "__PRINT__",
            &serde_json::Value::from(crate::shell_keys::PRINT_KEY).to_string(),
        )
}

fn find_script(text: &str, backwards: bool, again: bool) -> String {
    let text = serde_json::Value::from(text).to_string();
    let restart = if again {
        ""
    } else {
        "const s = window.getSelection(); if (s) s.removeAllRanges();"
    };
    format!("(() => {{ {restart} return window.find({text}, false, {backwards}, true, false, false, false); }})()")
}

const READ_SCRIPT: &str = r#"(() => JSON.stringify({
  url: location.href,
  title: document.title,
  selection: String(window.getSelection ? window.getSelection() : ""),
  text: document.body ? document.body.innerText : "",
  tools: window.__malaktWebMcp ? window.__malaktWebMcp.list() : []
}))()"#;

const PRINT_TITLE_SCRIPT: &str = r#"(() => {
  const tell = (name) => { try { window.dispatchEvent(new Event(name)); } catch (_) {} };
  tell("beforeprint");
  const title = document.title;
  tell("afterprint");
  return title;
})()"#;

#[derive(Clone, Copy)]
struct Parent(RawWindowHandle);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

fn parent(window: &Window) -> Result<Parent, String> {
    let raw = HasWindowHandle::window_handle(window)
        .map_err(|e| malakt_words::say!("ウィンドウの番号を読めませんでした: {e}", e))?
        .as_raw();
    #[cfg(target_os = "linux")]
    let raw = match raw {
        RawWindowHandle::Xcb(handle) => RawWindowHandle::Xlib(
            raw_window_handle::XlibWindowHandle::new(u32::from(handle.window).into()),
        ),
        RawWindowHandle::Xlib(_) => raw,
        _ => {
            return Err(malakt_words::say!("Wayland のウィンドウには、ブラウザを置けません").into())
        }
    };
    Ok(Parent(raw))
}

fn rect(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        position: dpi::LogicalPosition::new(
            f64::from(f32::from(bounds.origin.x)),
            f64::from(f32::from(bounds.origin.y)),
        )
        .into(),
        size: dpi::LogicalSize::new(
            f64::from(f32::from(bounds.size.width).max(1.)),
            f64::from(f32::from(bounds.size.height).max(1.)),
        )
        .into(),
    }
}

fn stays_inside(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    [
        "http:",
        "https:",
        "about:",
        "data:",
        "blob:",
        "file:",
        "artifact:",
        "attachment:",
        "chrome-extension:",
    ]
    .iter()
    .any(|scheme| lower.starts_with(scheme))
}

fn leaves_artifact(from: Option<&str>, url: &str) -> bool {
    let Some(from) = from else {
        return false;
    };
    let lower = url.to_ascii_lowercase();
    if ["about:", "data:", "blob:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return false;
    }
    let page = crate::artifact::id_in(&format!("artifact://{from}/"));
    crate::artifact::host(url).as_deref() != Some(from)
        && (page.is_none() || crate::artifact::id_in(url) != page)
}

fn artifact_response(
    request: &wry::http::Request<Vec<u8>>,
) -> wry::http::Response<std::borrow::Cow<'static, [u8]>> {
    use wry::http::{header, Method, Response};
    let uri = request.uri();
    let reply = if request.method() == Method::GET {
        static PATH: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
        let path = PATH.get_or_init(crate::database_path);
        crate::artifact::reply(
            uri.host().unwrap_or_default(),
            uri.path(),
            |id, shown| crate::artifact::shown_from(path, id, shown),
            |id, shown, file| crate::artifact::file_from(path, id, shown, file),
        )
    } else {
        crate::artifact::Reply {
            status: 405,
            content_type: "text/plain; charset=utf-8",
            body: Vec::new(),
            inert: false,
        }
    };
    let built = Response::builder()
        .status(reply.status)
        .header(header::CONTENT_TYPE, reply.content_type)
        .header(
            header::CONTENT_SECURITY_POLICY,
            crate::artifact_direct::policy(reply.inert).as_ref(),
        )
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(std::borrow::Cow::Owned(reply.body));
    built.unwrap_or_else(|_| Response::new(std::borrow::Cow::Borrowed(&[][..])))
}

fn attachment_response(
    request: &wry::http::Request<Vec<u8>>,
) -> wry::http::Response<std::borrow::Cow<'static, [u8]>> {
    use wry::http::{header, Method, Response};
    if request.method() != Method::GET {
        let refused = Response::builder()
            .status(405)
            .body(std::borrow::Cow::Borrowed(&[][..]));
        return refused.unwrap_or_else(|_| Response::new(std::borrow::Cow::Borrowed(&[][..])));
    }
    static PATH: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    let path = PATH.get_or_init(crate::database_path);
    let reply = crate::attachment_page::reply(request.uri().host().unwrap_or_default(), |id| {
        malakt_core::attachment::read_from(path, id)
    });
    let mut built = Response::builder()
        .status(reply.status)
        .header(header::CONTENT_TYPE, reply.content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some(csp) = crate::attachment_page::csp(&reply) {
        built = built.header(header::CONTENT_SECURITY_POLICY, csp);
    }
    built
        .body(std::borrow::Cow::Owned(reply.body))
        .unwrap_or_else(|_| Response::new(std::borrow::Cow::Borrowed(&[][..])))
}

struct Wry {
    view: WebView,
    parent: Rc<std::cell::Cell<Parent>>,
    bounds: std::cell::Cell<Bounds<Pixels>>,
    corners: std::cell::Cell<Corners<Pixels>>,
    at: RefCell<String>,
    tone: std::cell::Cell<Option<Tone>>,
    artifact_host: Rc<RefCell<Option<String>>>,
}

thread_local! {
    static VIEWS: RefCell<Vec<Weak<Wry>>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn wear_chosen() {
    let views: Vec<Rc<Wry>> = VIEWS.with_borrow_mut(|views| {
        views.retain(|view| view.strong_count() > 0);
        views.iter().filter_map(Weak::upgrade).collect()
    });
    for view in views {
        view.wear_or_report();
    }
}

pub(crate) fn wear_device() {
    #[cfg(target_os = "linux")]
    linux::follow_device();
}

#[cfg(windows)]
fn put_tone(view: &WebView, tone: Option<Tone>) -> Result<(), String> {
    use windows::core::{w, HSTRING};
    use wry::WebViewExtWindows;

    let features = HSTRING::from(crate::page_tone::emulated(tone));
    unsafe {
        view.webview()
            .CallDevToolsProtocolMethod(w!("Emulation.setEmulatedMedia"), &features, None)
    }
    .map_err(|e| e.message())
}

#[cfg(target_os = "macos")]
fn put_tone(view: &WebView, tone: Option<Tone>) -> Result<(), String> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    use wry::WebViewExtMacOS;

    let web = view.webview();
    let look: *mut AnyObject = match tone {
        None => std::ptr::null_mut(),
        Some(tone) => {
            let name = NSString::from_str(match tone {
                Tone::Light => "NSAppearanceNameAqua",
                Tone::Dark => "NSAppearanceNameDarkAqua",
            });
            unsafe { msg_send![class!(NSAppearance), appearanceNamed: &*name] }
        }
    };
    let _: () = unsafe { msg_send![&*web, setAppearance: look] };
    Ok(())
}

#[cfg(target_os = "linux")]
fn put_tone(view: &WebView, tone: Option<Tone>) -> Result<(), String> {
    use webkit2gtk::{
        UserContentInjectedFrames, UserContentManagerExt, UserScript, UserScriptInjectionTime,
        WebViewExt,
    };
    use wry::WebViewExtUnix;

    let change = crate::page_tone::change(tone);
    let Some(manager) = view.webview().user_content_manager() else {
        return Err(malakt_words::say!("ページのスクリプトを置けません").to_owned());
    };
    manager.add_script(&UserScript::new(
        &change,
        UserContentInjectedFrames::AllFrames,
        UserScriptInjectionTime::Start,
        &[],
        &[],
    ));
    view.evaluate_script(&change).map_err(text)
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn put_tone(_view: &WebView, _tone: Option<Tone>) -> Result<(), String> {
    Ok(())
}

fn tone_at(url: &str) -> Option<Tone> {
    if cfg!(target_os = "linux") {
        crate::page_tone::chosen()
    } else {
        crate::page_tone::of_page(url)
    }
}

impl Wry {
    fn wear(&self) -> Result<(), String> {
        let tone = tone_at(&self.at.borrow());
        if self.tone.get() == tone {
            return Ok(());
        }
        put_tone(&self.view, tone)?;
        self.tone.set(tone);
        Ok(())
    }

    fn wear_or_report(&self) {
        if let Err(error) = self.wear() {
            eprintln!("ページの明暗を切り替えられませんでした: {error}");
        }
    }

    fn shape(&self) -> Result<(), String> {
        let bounds = self.bounds.get();
        let size = (
            f32::from(bounds.size.width).max(1.),
            f32::from(bounds.size.height).max(1.),
        );
        let corners = self.corners.get();
        let radii = [
            corners.top_left,
            corners.top_right,
            corners.bottom_right,
            corners.bottom_left,
        ]
        .map(f32::from);
        cut_corners(&self.view, size, radii)
    }
}

#[cfg(any(windows, target_os = "linux", test))]
pub(crate) fn rounded_rows(width: i32, height: i32, radii: [f32; 4]) -> Vec<[i32; 4]> {
    let [top_left, top_right, bottom_right, bottom_left] = radii.map(|r| r.max(0.));
    let inset = |radius: f32, from_edge: i32| -> i32 {
        if radius <= 0. || from_edge as f32 >= radius {
            return 0;
        }
        let rise = radius - (from_edge as f32 + 0.5);
        (radius - (radius * radius - rise * rise).max(0.).sqrt()).round() as i32
    };
    let mut rows: Vec<[i32; 4]> = Vec::new();
    for y in 0..height.max(0) {
        let from_bottom = height - 1 - y;
        let left = inset(top_left, y).max(inset(bottom_left, from_bottom));
        let right = width - inset(top_right, y).max(inset(bottom_right, from_bottom));
        if right <= left {
            continue;
        }
        match rows.last_mut() {
            Some(last)
                if last[0] == left && last[0] + last[2] == right && last[1] + last[3] == y =>
            {
                last[3] += 1
            }
            _ => rows.push([left, y, right - left, 1]),
        }
    }
    rows
}

#[cfg(windows)]
fn cut_corners(view: &WebView, size: (f32, f32), radii: [f32; 4]) -> Result<(), String> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_OR,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    use wry::WebViewExtWindows;

    let failed = |e: windows::core::Error| e.message();
    let mut hwnd = HWND::default();
    unsafe { view.controller().ParentWindow(&mut hwnd) }.map_err(failed)?;
    if radii.iter().all(|r| *r <= 0.) {
        unsafe { SetWindowRgn(hwnd, None, true) };
        return Ok(());
    }
    let mut client = RECT::default();
    unsafe { GetClientRect(hwnd, &mut client) }.map_err(failed)?;
    let (width, height) = (client.right - client.left, client.bottom - client.top);
    let scale = width as f32 / size.0;
    let region = unsafe { CreateRectRgn(0, 0, 0, 0) };
    for [x, y, w, h] in rounded_rows(width, height, radii.map(|r| r * scale)) {
        let row = unsafe { CreateRectRgn(x, y, x + w, y + h) };
        unsafe {
            CombineRgn(Some(region), Some(region), Some(row), RGN_OR);
            let _ = DeleteObject(row.into());
        }
    }
    if unsafe { SetWindowRgn(hwnd, Some(region), true) } == 0 {
        unsafe {
            let _ = DeleteObject(region.into());
        }
        return Err(windows::core::Error::from_thread().message());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn cut_corners(view: &WebView, _size: (f32, f32), radii: [f32; 4]) -> Result<(), String> {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use wry::WebViewExtMacOS;

    let web = view.webview();
    let radius = radii.iter().copied().fold(0f32, f32::max);
    web.setWantsLayer(true);
    let layer: *mut AnyObject = unsafe { msg_send![&*web, layer] };
    let Some(layer) = (unsafe { layer.as_ref() }) else {
        return Err(malakt_words::say!("ページの層がありません").to_owned());
    };
    let flipped: bool = unsafe { msg_send![layer, contentsAreFlipped] };
    let [top_left, top_right, bottom_right, bottom_left] = if flipped {
        [1usize, 2, 8, 4]
    } else {
        [4usize, 8, 2, 1]
    };
    let mask = [top_left, top_right, bottom_right, bottom_left]
        .into_iter()
        .zip(radii)
        .filter(|(_, r)| *r > 0.)
        .fold(0usize, |mask, (bit, _)| mask | bit);
    unsafe {
        let _: () = msg_send![layer, setCornerRadius: f64::from(radius)];
        let _: () = msg_send![layer, setMaskedCorners: mask];
        let _: () = msg_send![layer, setMasksToBounds: radius > 0.];
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn cut_corners(view: &WebView, size: (f32, f32), radii: [f32; 4]) -> Result<(), String> {
    use gtk::glib::translate::ToGlibPtr;
    use gtk::prelude::*;
    use wry::WebViewExtUnix;
    use x11rb::connection::Connection;
    use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
    use x11rb::protocol::xproto::{ClipOrdering, Rectangle};

    unsafe extern "C" {
        fn gdk_x11_window_get_xid(window: *mut gtk::gdk::ffi::GdkWindow) -> std::ffi::c_ulong;
    }
    let Some(window) = view.webview().toplevel().and_then(|top| top.window()) else {
        return Err(malakt_words::say!("ページのウィンドウがありません").to_owned());
    };
    let xid = unsafe { gdk_x11_window_get_xid(window.to_glib_none().0) } as u32;
    let failed = |e: &dyn std::fmt::Display| e.to_string();
    let (conn, _) = x11rb::connect(None).map_err(|e| failed(&e))?;
    if radii.iter().all(|r| *r <= 0.) {
        conn.shape_mask(SO::SET, SK::BOUNDING, xid, 0, 0, x11rb::NONE)
            .map_err(|e| failed(&e))?
            .check()
            .map_err(|e| failed(&e))?;
    } else {
        let scale = window.scale_factor() as f32;
        let rows = rounded_rows(
            (size.0 * scale).round() as i32,
            (size.1 * scale).round() as i32,
            radii.map(|r| r * scale),
        );
        let rectangles: Vec<Rectangle> = rows
            .into_iter()
            .map(|[x, y, w, h]| Rectangle {
                x: x as i16,
                y: y as i16,
                width: w as u16,
                height: h as u16,
            })
            .collect();
        conn.shape_rectangles(
            SO::SET,
            SK::BOUNDING,
            ClipOrdering::UNSORTED,
            xid,
            0,
            0,
            &rectangles,
        )
        .map_err(|e| failed(&e))?
        .check()
        .map_err(|e| failed(&e))?;
    }
    conn.flush().map_err(|e| failed(&e))
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn cut_corners(_view: &WebView, _size: (f32, f32), _radii: [f32; 4]) -> Result<(), String> {
    Err(malakt_words::say!("この OS では、ページの角を丸められません").into())
}

fn text(e: wry::Error) -> String {
    e.to_string()
}

fn raw(cookie: &Cookie) -> Result<Raw<'static>, String> {
    let domain = match cookie.domain.starts_with('.') {
        true => format!(".{}", cookie.domain),
        false => cookie.domain.clone(),
    };
    let mut made = Raw::build((cookie.name.clone(), cookie.value.clone()))
        .domain(domain)
        .path(cookie.path.clone())
        .secure(cookie.secure)
        .http_only(cookie.http);
    if let Some(at) = cookie.expires {
        made = made.expires(OffsetDateTime::from_unix_timestamp(at).map_err(|e| e.to_string())?);
    }
    made = match cookie.same.as_str() {
        "strict" => made.same_site(SameSite::Strict),
        "lax" => made.same_site(SameSite::Lax),
        "none" => made.same_site(SameSite::None),
        _ => made,
    };
    Ok(made.build())
}

fn domain_of(raw: &Raw<'_>) -> String {
    let domain = raw.domain().unwrap_or_default();
    let dotted = format!("{raw:?}").contains("domain: Some(Concrete(\".");
    match dotted && !domain.starts_with('.') {
        true => format!(".{domain}"),
        false => domain.to_owned(),
    }
}

fn cooked(raw: &Raw<'_>) -> Cookie {
    Cookie {
        name: raw.name().to_owned(),
        value: raw.value().to_owned(),
        domain: domain_of(raw),
        path: raw.path().unwrap_or("/").to_owned(),
        expires: raw.expires_datetime().map(|at| at.unix_timestamp()),
        secure: raw.secure().unwrap_or_default(),
        http: raw.http_only().unwrap_or_default(),
        same: raw
            .same_site()
            .map(|same| same.to_string().to_lowercase())
            .unwrap_or_default(),
    }
}

impl Engine for Wry {
    fn cookies(&self) -> Result<Vec<Cookie>, String> {
        Ok(self
            .view
            .cookies()
            .map_err(text)?
            .iter()
            .map(cooked)
            .collect())
    }

    fn set_cookie(&self, cookie: &Cookie) -> Result<(), String> {
        self.view.set_cookie(&raw(cookie)?).map_err(text)
    }

    fn delete_cookie(&self, cookie: &Cookie) -> Result<(), String> {
        self.view.delete_cookie(&raw(cookie)?).map_err(text)
    }

    fn load(&self, url: &str) -> Result<(), String> {
        self.view
            .load_url(&crate::artifact::for_engine(url))
            .map_err(text)
    }

    fn turn_to(&self, url: &str) -> Result<(), String> {
        self.artifact_host.borrow_mut().take();
        self.load(url)
    }

    fn back(&self) -> Result<(), String> {
        self.view.go_back().map_err(text)
    }

    fn forward(&self) -> Result<(), String> {
        self.view.go_forward().map_err(text)
    }

    fn reload(&self) -> Result<(), String> {
        self.view.reload().map_err(text)
    }

    fn stop(&self) -> Result<(), String> {
        self.view.evaluate_script("window.stop()").map_err(text)
    }

    fn place(&self, bounds: Bounds<Pixels>) -> Result<(), String> {
        self.view.set_bounds(rect(bounds)).map_err(text)?;
        self.bounds.set(bounds);
        if self.corners.get() == Corners::default() {
            return Ok(());
        }
        self.shape()
    }

    fn round(&self, corners: Corners<Pixels>) -> Result<(), String> {
        self.corners.set(corners);
        self.shape()
    }

    fn show(&self, visible: bool) -> Result<(), String> {
        self.view.set_visible(visible).map_err(text)
    }

    #[cfg(windows)]
    fn park(&self) -> Result<(), String> {
        let mut away = self.bounds.get();
        away.origin = gpui_kit::point(gpui_kit::px(-32000.), gpui_kit::px(-32000.));
        self.view.set_bounds(rect(away)).map_err(text)?;
        self.view.set_visible(true).map_err(text)
    }

    fn focus(&self) -> Result<(), String> {
        self.view.focus().map_err(text)
    }

    fn focus_parent(&self) -> Result<(), String> {
        focus_window(&self.view, self.parent.get())
    }

    fn move_into(&self, window: &mut Window) -> Result<(), String> {
        let to = parent(window)?;
        if to.0 == self.parent.get().0 {
            return Ok(());
        }
        reparent(&self.view, to)?;
        self.parent.set(to);
        Ok(())
    }

    fn url(&self) -> Option<String> {
        let url = self.view.url().ok()?;
        Some(crate::artifact::canonical(&url).into_owned())
    }

    fn history(&self) -> (bool, bool) {
        (
            self.view.can_go_back().unwrap_or(false),
            self.view.can_go_forward().unwrap_or(false),
        )
    }

    fn read(&self, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String> {
        self.view
            .evaluate_script_with_callback(READ_SCRIPT, done)
            .map_err(text)
    }

    fn eval(&self, script: &str, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String> {
        self.view
            .evaluate_script_with_callback(script, done)
            .map_err(text)
    }

    fn print_title(&self, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String> {
        self.view
            .evaluate_script_with_callback(PRINT_TITLE_SCRIPT, done)
            .map_err(text)
    }

    fn clear_data(&self) -> Result<(), String> {
        self.view.clear_all_browsing_data().map_err(text)
    }

    fn zoom(&self, factor: f64) -> Result<(), String> {
        self.view.zoom(factor).map_err(text)
    }

    fn snapshot(&self, done: Shot) -> Result<(), String> {
        snapshot(&self.view, done)
    }

    fn print(&self) -> Result<(), String> {
        #[cfg(windows)]
        return self
            .view
            .evaluate_script("(window.__malaktPrint || window.print)()")
            .map_err(text);
        #[cfg(not(windows))]
        self.view.print().map_err(text)
    }

    fn save_pdf(
        &self,
        path: &std::path::Path,
        setup: &crate::print_setup::PrintSetup,
        pages: Option<&[u32]>,
        done: PdfDone,
    ) -> Result<(), String> {
        save_pdf(&self.view, path, setup, pages, done)
    }

    fn find(
        &self,
        query: &str,
        backwards: bool,
        again: bool,
        done: Box<dyn Fn(bool) + Send + 'static>,
    ) -> Result<(), String> {
        self.view
            .evaluate_script_with_callback(&find_script(query, backwards, again), move |result| {
                done(result.trim() == "true")
            })
            .map_err(text)
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn bgra(mut rgba: image::RgbaImage) -> Arc<RenderImage> {
    for pixel in rgba.pixels_mut() {
        let [r, g, b, _] = pixel.0;
        pixel.0 = [b, g, r, 255];
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]))
}

#[cfg(any(windows, target_os = "macos"))]
fn decode(bytes: Vec<u8>, format: image::ImageFormat, done: Shot) {
    use std::sync::Mutex;

    let slot = Arc::new(Mutex::new(Some((bytes, done))));
    let job = slot.clone();
    let spawned = std::thread::Builder::new()
        .name("browser-snapshot".into())
        .spawn(move || {
            let Some((bytes, done)) = job.lock().ok().and_then(|mut job| job.take()) else {
                return;
            };
            let image = image::load_from_memory_with_format(&bytes, format)
                .map(|image| bgra(image.to_rgba8()))
                .map_err(|e| malakt_words::say!("ページの画像を読めませんでした: {e}", e));
            done(image);
        });
    if let Err(e) = spawned {
        if let Some((_, done)) = slot.lock().ok().and_then(|mut job| job.take()) {
            done(Err(malakt_words::say!(
                "ページの画像を読むスレッドを作れませんでした: {e}",
                e
            )));
        }
    }
}

#[cfg(windows)]
fn snapshot(view: &WebView, done: Shot) -> Result<(), String> {
    use webview2_com::CapturePreviewCompletedHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
    use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
    use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
    use wry::WebViewExtWindows;

    fn read_all(stream: &IStream) -> windows::core::Result<Vec<u8>> {
        let mut stat = STATSTG::default();
        unsafe { stream.Stat(&mut stat, STATFLAG_NONAME)? };
        unsafe { stream.Seek(0, STREAM_SEEK_SET, None)? };
        let mut bytes = vec![0u8; stat.cbSize as usize];
        let mut read = 0u32;
        unsafe {
            stream
                .Read(
                    bytes.as_mut_ptr().cast(),
                    bytes.len() as u32,
                    Some(&mut read),
                )
                .ok()?
        };
        bytes.truncate(read as usize);
        Ok(bytes)
    }

    let stream: IStream =
        unsafe { CreateStreamOnHGlobal(Default::default(), true) }.map_err(|e| {
            malakt_words::say!(
                "ページの画像の置き場所を作れませんでした: {e}",
                e = e.message()
            )
        })?;
    let written = stream.clone();
    let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
        match result.and_then(|()| read_all(&written)) {
            Ok(png) => decode(png, image::ImageFormat::Png, done),
            Err(e) => done(Err(malakt_words::say!(
                "ページの画像を撮れませんでした: {e}",
                e = e.message()
            ))),
        }
        Ok(())
    }));
    unsafe {
        view.webview().CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
            &stream,
            &handler,
        )
    }
    .map_err(|e| malakt_words::say!("ページの画像を撮れませんでした: {e}", e = e.message()))
}

#[cfg(target_os = "macos")]
fn snapshot(view: &WebView, done: Shot) -> Result<(), String> {
    use std::cell::Cell;

    use block2::RcBlock;
    use objc2_app_kit::NSImage;
    use objc2_foundation::NSError;
    use wry::WebViewExtMacOS;

    let done = Cell::new(Some(done));
    let block = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
        let Some(done) = done.take() else {
            return;
        };
        let image = unsafe { image.as_ref() };
        let error = unsafe { error.as_ref() };
        let tiff = match (image, error) {
            (Some(image), _) => image
                .TIFFRepresentation()
                .map(|data| data.to_vec())
                .ok_or_else(|| {
                    malakt_words::say!("ページの画像を TIFF にできませんでした").to_owned()
                }),
            (None, Some(error)) => Err(malakt_words::say!(
                "ページの画像を撮れませんでした: {e}",
                e = error.localizedDescription()
            )),
            (None, None) => Err(malakt_words::say!("ページの画像を撮れませんでした").to_owned()),
        };
        match tiff {
            Ok(tiff) => decode(tiff, image::ImageFormat::Tiff, done),
            Err(e) => done(Err(e)),
        }
    });
    unsafe {
        view.webview()
            .takeSnapshotWithConfiguration_completionHandler(None, &block)
    };
    Ok(())
}

#[cfg(target_os = "linux")]
fn snapshot(view: &WebView, done: Shot) -> Result<(), String> {
    use webkit2gtk::{SnapshotOptions, SnapshotRegion, WebViewExt};
    use wry::WebViewExtUnix;

    view.webview().snapshot(
        SnapshotRegion::Visible,
        SnapshotOptions::NONE,
        None::<&gtk::gio::Cancellable>,
        move |result| {
            let image = result
                .map_err(|e| malakt_words::say!("ページの画像を撮れませんでした: {e}", e))
                .and_then(linux::image);
            done(image);
        },
    );
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn snapshot(_view: &WebView, _done: Shot) -> Result<(), String> {
    Err(malakt_words::say!("この OS では、ページの画像を撮れません").into())
}

#[cfg(any(windows, target_os = "linux"))]
const PROGRESS_EVERY: std::time::Duration = std::time::Duration::from_millis(150);

#[cfg(windows)]
fn watch_downloads(view: &WebView, send: impl Fn(Event) + Clone + 'static) -> Result<(), String> {
    use std::time::Instant;

    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_4;
    use webview2_com::{
        take_pwstr, BytesReceivedChangedEventHandler, DownloadStartingEventHandler,
    };
    use windows::core::{Interface, PWSTR};
    use wry::WebViewExtWindows;

    let webview: ICoreWebView2_4 = view.webview().cast().map_err(|e| {
        malakt_words::say!("ダウンロードの進み具合を読めません: {e}", e = e.message())
    })?;
    let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let operation = unsafe { args.DownloadOperation()? };
        let mut uri = PWSTR::null();
        unsafe { operation.Uri(&mut uri)? };
        let url = take_pwstr(uri);
        let send = send.clone();
        let mut last: Option<Instant> = None;
        let progress = BytesReceivedChangedEventHandler::create(Box::new(move |operation, _| {
            let Some(operation) = operation else {
                return Ok(());
            };
            if last.is_some_and(|at| at.elapsed() < PROGRESS_EVERY) {
                return Ok(());
            }
            last = Some(Instant::now());
            let (mut received, mut total) = (0i64, 0i64);
            unsafe {
                operation.BytesReceived(&mut received)?;
                operation.TotalBytesToReceive(&mut total)?;
            }
            send(Event::Download(Note::Progress {
                url: url.clone(),
                received: received.max(0) as u64,
                total: (total > 0).then_some(total as u64),
            }));
            Ok(())
        }));
        let mut token = 0i64;
        unsafe { operation.add_BytesReceivedChanged(&progress, &mut token)? };
        Ok(())
    }));
    let mut token = 0i64;
    unsafe { webview.add_DownloadStarting(&handler, &mut token) }
        .map_err(|e| malakt_words::say!("ダウンロードの進み具合を読めません: {e}", e = e.message()))
}

#[cfg(windows)]
fn customize_menu(view: &WebView, send: impl Fn(Event) + Clone + 'static) -> Result<(), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2ContextMenuItem, ICoreWebView2Environment9, ICoreWebView2_11, ICoreWebView2_2,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
    };
    use webview2_com::{
        take_pwstr, ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler,
    };
    use windows::core::{Interface, BOOL, HSTRING, PWSTR};
    use wry::WebViewExtWindows;

    let failed = |e: windows::core::Error| {
        malakt_words::say!("右クリックのメニューを変えられません: {e}", e = e.message())
    };
    let webview = view.webview();
    let environment: ICoreWebView2Environment9 = webview
        .cast::<ICoreWebView2_2>()
        .and_then(|w| unsafe { w.Environment() })
        .and_then(|e| e.cast())
        .map_err(failed)?;
    let handler = ContextMenuRequestedEventHandler::create(Box::new(move |sender, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let shown = match &sender {
            Some(sender) => {
                let mut source = PWSTR::null();
                unsafe { sender.Source(&mut source)? };
                crate::artifact::canonical(&take_pwstr(source)).into_owned()
            }
            None => String::new(),
        };
        let custom = |label: &HSTRING,
                      event: Event|
         -> windows::core::Result<ICoreWebView2ContextMenuItem> {
            let item = unsafe {
                environment.CreateContextMenuItem(
                    label,
                    None,
                    COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
                )?
            };
            let send = send.clone();
            let selected = CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                send(event.clone());
                Ok(())
            }));
            let mut token = 0i64;
            unsafe { item.add_CustomItemSelected(&selected, &mut token)? };
            Ok(item)
        };
        let link = {
            let target = unsafe { args.ContextMenuTarget()? };
            let mut has = BOOL::default();
            unsafe { target.HasLinkUri(&mut has)? };
            if has.as_bool() {
                let mut uri = PWSTR::null();
                unsafe { target.LinkUri(&mut uri)? };
                Some(crate::artifact::canonical(&take_pwstr(uri)).into_owned())
                    .filter(|url| crate::browser::is_web(url))
            } else {
                None
            }
        };
        let link_items =
            |url: &String| -> windows::core::Result<Vec<ICoreWebView2ContextMenuItem>> {
                [
                    (
                        malakt_words::tell(OPEN_LABEL),
                        Event::FollowLink(url.clone()),
                    ),
                    (
                        malakt_words::tell(NEW_TAB_LABEL),
                        Event::LinkTab(Some(url.clone())),
                    ),
                    (
                        malakt_words::tell(NEW_WINDOW_LABEL),
                        Event::Popup(url.clone()),
                    ),
                ]
                .into_iter()
                .map(|(label, event)| custom(&HSTRING::from(label), event))
                .collect()
            };
        let mut opened = false;
        let items = unsafe { args.MenuItems()? };
        let mut count = 0u32;
        unsafe { items.Count(&mut count)? };
        let mut index = 0u32;
        while index < count {
            let item = unsafe { items.GetValueAtIndex(index)? };
            let mut name = PWSTR::null();
            unsafe { item.Name(&mut name)? };
            let name = take_pwstr(name);
            let mut label = PWSTR::null();
            unsafe { item.Label(&mut label)? };
            let label = HSTRING::from(take_pwstr(label));
            match (name.as_str(), &link) {
                ("print", _) => {
                    let print =
                        custom(&label, Event::Key(crate::shell_keys::PRINT_KEY.to_owned()))?;
                    unsafe {
                        items.RemoveValueAtIndex(index)?;
                        items.InsertValueAtIndex(index, &print)?;
                    }
                    if let Some(title) = crate::browser::translate::page_menu_label(&shown) {
                        let translate = custom(&HSTRING::from(title), Event::Translate)?;
                        unsafe { items.InsertValueAtIndex(index + 1, &translate)? };
                        index += 1;
                        count += 1;
                    }
                }
                ("openLinkInNewWindow", Some(url)) => {
                    unsafe { items.RemoveValueAtIndex(index)? };
                    let opens = link_items(url)?;
                    for (at, item) in opens.iter().enumerate() {
                        unsafe { items.InsertValueAtIndex(index + at as u32, item)? };
                    }
                    let added = opens.len() as u32;
                    index += added - 1;
                    count += added - 1;
                    opened = true;
                }
                _ => {}
            }
            index += 1;
        }
        if link.is_none() && crate::artifact::page_menu_edit(&shown) {
            let separator = unsafe {
                environment.CreateContextMenuItem(
                    &HSTRING::new(),
                    None,
                    COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
                )?
            };
            let edit = custom(
                &HSTRING::from(malakt_words::tell(crate::artifact::EDIT_LABEL)),
                Event::EditPage,
            )?;
            unsafe {
                items.InsertValueAtIndex(0, &separator)?;
                items.InsertValueAtIndex(0, &edit)?;
            }
        }
        if let (Some(url), false) = (&link, opened) {
            let separator = unsafe {
                environment.CreateContextMenuItem(
                    &HSTRING::new(),
                    None,
                    COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
                )?
            };
            let opens = link_items(url)?;
            unsafe { items.InsertValueAtIndex(0, &separator)? };
            for item in opens.iter().rev() {
                unsafe { items.InsertValueAtIndex(0, item)? };
            }
        }
        Ok(())
    }));
    let mut token = 0i64;
    unsafe {
        webview
            .cast::<ICoreWebView2_11>()
            .and_then(|w| w.add_ContextMenuRequested(&handler, &mut token))
    }
    .map_err(failed)
}

#[cfg(windows)]
const OPEN_LABEL: &str = malakt_words::mark!("リンクを開く");

const NEW_TAB_LABEL: &str = malakt_words::mark!("リンクを新しいタブで開く");

#[cfg(windows)]
const NEW_WINDOW_LABEL: &str = malakt_words::mark!("リンクを新しいウィンドウで開く");

#[cfg(target_os = "macos")]
fn customize_menu(view: &WebView, send: impl Fn(Event) + Clone + 'static) -> Result<(), String> {
    use wry::WebViewExtMacOS;

    mac_menu::watch(&view.webview(), Rc::new(send))
}

#[cfg(target_os = "macos")]
impl Drop for Wry {
    fn drop(&mut self) {
        use wry::WebViewExtMacOS;

        mac_menu::forget(&self.view.webview());
    }
}

#[cfg(target_os = "macos")]
mod mac_menu {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;

    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{class, msg_send, sel, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSEvent, NSMenu, NSMenuItem};
    use objc2_foundation::NSString;
    use objc2_web_kit::WKWebView;

    use crate::browser::Event;

    type Sender = Rc<dyn Fn(Event)>;

    thread_local! {
        static SENDERS: RefCell<HashMap<usize, Sender>> = RefCell::new(HashMap::new());
        static ADDED: Cell<bool> = const { Cell::new(false) };
        static CLOSE_ADDED: Cell<bool> = const { Cell::new(false) };
    }

    fn key(view: &AnyObject) -> usize {
        view as *const AnyObject as usize
    }

    pub(super) fn watch(view: &WKWebView, send: Sender) -> Result<(), String> {
        let object: &AnyObject = view.as_ref();
        SENDERS.with_borrow_mut(|senders| senders.insert(key(object), send));
        if ADDED.get() {
            return Ok(());
        }
        let class = object.class() as *const AnyClass as *mut AnyClass;
        let opening: unsafe extern "C-unwind" fn(&AnyObject, Sel, &NSMenu, &NSEvent) =
            will_open_menu;
        let chosen: unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) = translate_chosen;
        let new_tab: unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) = new_tab_chosen;
        let edit: unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) = edit_chosen;
        let added = unsafe {
            objc2::ffi::class_addMethod(
                class,
                sel!(willOpenMenu:withEvent:),
                std::mem::transmute::<
                    unsafe extern "C-unwind" fn(&AnyObject, Sel, &NSMenu, &NSEvent),
                    Imp,
                >(opening),
                c"v@:@@".as_ptr(),
            )
            .as_bool()
                && objc2::ffi::class_addMethod(
                    class,
                    sel!(malaktTranslate:),
                    std::mem::transmute::<
                        unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject),
                        Imp,
                    >(chosen),
                    c"v@:@".as_ptr(),
                )
                .as_bool()
                && objc2::ffi::class_addMethod(
                    class,
                    sel!(malaktNewTab:),
                    std::mem::transmute::<
                        unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject),
                        Imp,
                    >(new_tab),
                    c"v@:@".as_ptr(),
                )
                .as_bool()
                && objc2::ffi::class_addMethod(
                    class,
                    sel!(malaktEdit:),
                    std::mem::transmute::<
                        unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject),
                        Imp,
                    >(edit),
                    c"v@:@".as_ptr(),
                )
                .as_bool()
        };
        if !added {
            return Err(malakt_words::say!("右クリックのメニューを変えられません").to_owned());
        }
        ADDED.set(true);
        Ok(())
    }

    pub(super) fn watch_close(view: &WKWebView) -> Result<(), String> {
        if CLOSE_ADDED.get() {
            return Ok(());
        }
        let delegate: Option<objc2::rc::Retained<AnyObject>> =
            unsafe { msg_send![view, UIDelegate] };
        let Some(delegate) = delegate else {
            return Err(malakt_words::say!("ページが閉じるのを受け取れません").to_owned());
        };
        let class = delegate.class() as *const AnyClass as *mut AnyClass;
        let closed: unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) = did_close;
        let added = unsafe {
            objc2::ffi::class_addMethod(
                class,
                sel!(webViewDidClose:),
                std::mem::transmute::<unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject), Imp>(
                    closed,
                ),
                c"v@:@".as_ptr(),
            )
            .as_bool()
        };
        if !added {
            return Err(malakt_words::say!("ページが閉じるのを受け取れません").to_owned());
        }
        CLOSE_ADDED.set(true);
        Ok(())
    }

    unsafe extern "C-unwind" fn did_close(_: &AnyObject, _: Sel, view: &AnyObject) {
        let send = SENDERS.with_borrow(|senders| senders.get(&key(view)).cloned());
        if let Some(send) = send {
            send(Event::Closed);
        }
    }

    pub(super) fn forget(view: &WKWebView) {
        let object: &AnyObject = view.as_ref();
        SENDERS.with_borrow_mut(|senders| senders.remove(&key(object)));
    }

    unsafe extern "C-unwind" fn will_open_menu(
        this: &AnyObject,
        _: Sel,
        menu: &NSMenu,
        event: &NSEvent,
    ) {
        let _: () = unsafe {
            msg_send![super(this, class!(WKWebView)), willOpenMenu: menu, withEvent: event]
        };
        if !SENDERS.with_borrow(|senders| senders.contains_key(&key(this))) {
            return;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let opens_link = (0..menu.numberOfItems())
            .filter_map(|at| menu.itemAtIndex(at).map(|item| (at, item)))
            .find(|(_, item)| {
                let id: Option<objc2::rc::Retained<NSString>> =
                    unsafe { msg_send![&**item, identifier] };
                id.is_some_and(|id| id.to_string() == OPEN_IN_NEW_WINDOW)
            });
        if let Some((at, _)) = &opens_link {
            let tab = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(malakt_words::tell(super::NEW_TAB_LABEL)),
                    Some(sel!(malaktNewTab:)),
                    &NSString::from_str(""),
                )
            };
            unsafe { tab.setTarget(Some(this)) };
            menu.insertItem_atIndex(&tab, *at + 1);
        }
        let view = unsafe { &*(this as *const AnyObject as *const WKWebView) };
        let shown = unsafe { view.URL() }
            .and_then(|url| url.absoluteString())
            .map(|url| url.to_string())
            .unwrap_or_default();
        let shown = crate::artifact::canonical(&shown).into_owned();
        if opens_link.is_none() && crate::artifact::page_menu_edit(&shown) {
            let edit = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(malakt_words::tell(crate::artifact::EDIT_LABEL)),
                    Some(sel!(malaktEdit:)),
                    &NSString::from_str(""),
                )
            };
            unsafe { edit.setTarget(Some(this)) };
            menu.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), 0);
            menu.insertItem_atIndex(&edit, 0);
        }
        let Some(title) = crate::browser::translate::page_menu_label(&shown) else {
            return;
        };
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(sel!(malaktTranslate:)),
                &NSString::from_str(""),
            )
        };
        unsafe { item.setTarget(Some(this)) };
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&item);
    }

    const OPEN_IN_NEW_WINDOW: &str = "WKMenuItemIdentifierOpenLinkInNewWindow";

    unsafe extern "C-unwind" fn new_tab_chosen(this: &AnyObject, _: Sel, _: &AnyObject) {
        let send = SENDERS.with_borrow(|senders| senders.get(&key(this)).cloned());
        if let Some(send) = send {
            send(Event::LinkTab(None));
        }
    }

    unsafe extern "C-unwind" fn edit_chosen(this: &AnyObject, _: Sel, _: &AnyObject) {
        let send = SENDERS.with_borrow(|senders| senders.get(&key(this)).cloned());
        if let Some(send) = send {
            send(Event::EditPage);
        }
    }

    unsafe extern "C-unwind" fn translate_chosen(this: &AnyObject, _: Sel, _: &AnyObject) {
        let send = SENDERS.with_borrow(|senders| senders.get(&key(this)).cloned());
        if let Some(send) = send {
            send(Event::Translate);
        }
    }
}

#[cfg(target_os = "linux")]
fn customize_menu(view: &WebView, send: impl Fn(Event) + Clone + 'static) -> Result<(), String> {
    use webkit2gtk::{
        ContextMenuAction, ContextMenuExt, ContextMenuItem, ContextMenuItemExt, WebViewExt,
    };
    use wry::WebViewExtUnix;

    view.webview()
        .connect_context_menu(move |webview, menu, _, hit| {
            use webkit2gtk::HitTestResultExt;
            let shown = webview.uri().map(|u| u.to_string()).unwrap_or_default();
            let shown = crate::artifact::canonical(&shown).into_owned();
            if !hit.context_is_link() && crate::artifact::page_menu_edit(&shown) {
                let action = webkit2gtk::gio::SimpleAction::new("malakt-edit", None);
                let send = send.clone();
                action.connect_activate(move |_, _| send(Event::EditPage));
                menu.insert(&ContextMenuItem::new_separator(), 0);
                menu.insert(
                    &ContextMenuItem::from_gaction(
                        &action,
                        malakt_words::tell(crate::artifact::EDIT_LABEL),
                        None,
                    ),
                    0,
                );
            }
            if hit.context_is_link() {
                let url = hit
                    .link_uri()
                    .map(|url| crate::artifact::canonical(&url).into_owned())
                    .filter(|url| crate::browser::is_web(url));
                if let Some(url) = url {
                    let action = webkit2gtk::gio::SimpleAction::new("malakt-new-tab", None);
                    let send = send.clone();
                    action.connect_activate(move |_, _| send(Event::LinkTab(Some(url.clone()))));
                    let at = menu
                        .items()
                        .iter()
                        .position(|item| {
                            item.stock_action() == ContextMenuAction::OpenLinkInNewWindow
                        })
                        .map_or(0, |at| at as i32 + 1);
                    menu.insert(
                        &ContextMenuItem::from_gaction(
                            &action,
                            malakt_words::tell(NEW_TAB_LABEL),
                            None,
                        ),
                        at,
                    );
                }
                return false;
            }
            if hit.context_is_selection() {
                return false;
            }
            let Some(title) = crate::browser::translate::page_menu_label(&shown) else {
                return false;
            };
            let action = webkit2gtk::gio::SimpleAction::new("malakt-translate", None);
            let send = send.clone();
            action.connect_activate(move |_, _| send(Event::Translate));
            menu.append(&ContextMenuItem::new_separator());
            menu.append(&ContextMenuItem::from_gaction(&action, title, None));
            false
        });
    Ok(())
}

#[cfg(target_os = "macos")]
fn watch_downloads(_: &WebView, _: impl Fn(Event) + Clone + 'static) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "linux")]
fn watch_downloads(view: &WebView, send: impl Fn(Event) + Clone + 'static) -> Result<(), String> {
    use std::cell::Cell;
    use std::time::Instant;

    use webkit2gtk::{DownloadExt, URIRequestExt, URIResponseExt, WebContextExt, WebViewExt};
    use wry::WebViewExtUnix;

    thread_local! {
        static WATCHING: Cell<bool> = const { Cell::new(false) };
    }
    if WATCHING.get() {
        return Ok(());
    }
    let context = view
        .webview()
        .context()
        .ok_or_else(|| malakt_words::say!("ダウンロードの進み具合を読めません").to_owned())?;
    WATCHING.set(true);
    context.connect_download_started(move |_, download| {
        let send = send.clone();
        let last: Cell<Option<Instant>> = Cell::new(None);
        download.connect_received_data(move |download, _| {
            if last.get().is_some_and(|at| at.elapsed() < PROGRESS_EVERY) {
                return;
            }
            last.set(Some(Instant::now()));
            let Some(url) = download.request().and_then(|r| r.uri()) else {
                return;
            };
            let total = download
                .response()
                .map(|r| r.content_length())
                .filter(|n| *n > 0);
            send(Event::Download(Note::Progress {
                url: url.to_string(),
                received: download.received_data_length(),
                total,
            }));
        });
    });
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn watch_downloads(_: &WebView, _: impl Fn(Event) + Clone + 'static) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn save_pdf(
    view: &WebView,
    path: &std::path::Path,
    setup: &crate::print_setup::PrintSetup,
    pages: Option<&[u32]>,
    done: PdfDone,
) -> Result<(), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Environment6, ICoreWebView2PrintSettings2, ICoreWebView2_7,
        COREWEBVIEW2_PRINT_ORIENTATION_LANDSCAPE, COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT,
    };
    use webview2_com::PrintToPdfCompletedHandler;
    use windows::core::{Interface, HSTRING};
    use wry::WebViewExtWindows;

    let wrong = |e: windows::core::Error| {
        malakt_words::say!("印刷の設定を渡せませんでした: {e}", e = e.message())
    };
    let webview: ICoreWebView2_7 = view.webview().cast().map_err(|e| {
        malakt_words::say!("この WebView2 は PDF を作れません: {e}", e = e.message())
    })?;
    let environment: ICoreWebView2Environment6 = view.environment().cast().map_err(|e| {
        malakt_words::say!(
            "この WebView2 は印刷の設定を受け取れません: {e}",
            e = e.message()
        )
    })?;
    let inch = |mm: f32| f64::from(mm) / 25.4;
    let settings = unsafe { environment.CreatePrintSettings() }.map_err(wrong)?;
    let (width, height) = setup.paper.mm();
    let margins = setup.margins_mm();
    unsafe {
        settings
            .SetOrientation(if setup.landscape {
                COREWEBVIEW2_PRINT_ORIENTATION_LANDSCAPE
            } else {
                COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT
            })
            .map_err(wrong)?;
        settings.SetPageWidth(inch(width)).map_err(wrong)?;
        settings.SetPageHeight(inch(height)).map_err(wrong)?;
        settings.SetMarginTop(inch(margins.top)).map_err(wrong)?;
        settings
            .SetMarginRight(inch(margins.right))
            .map_err(wrong)?;
        settings
            .SetMarginBottom(inch(margins.bottom))
            .map_err(wrong)?;
        settings.SetMarginLeft(inch(margins.left)).map_err(wrong)?;
        settings
            .SetScaleFactor(setup.scale_factor())
            .map_err(wrong)?;
        settings
            .SetShouldPrintBackgrounds(setup.backgrounds)
            .map_err(wrong)?;
        settings
            .SetShouldPrintHeaderAndFooter(setup.header_footer)
            .map_err(wrong)?;
    }
    let per_sheet = setup.per_sheet();
    if pages.is_some() || per_sheet > 1 {
        let more: ICoreWebView2PrintSettings2 = settings.cast().map_err(|e| {
            malakt_words::say!(
                "この WebView2 はページを選んだり並べたりできません: {e}",
                e = e.message()
            )
        })?;
        unsafe {
            if let Some(pages) = pages {
                more.SetPageRanges(&HSTRING::from(crate::print_setup::ranges_text(pages)))
                    .map_err(wrong)?;
            }
            more.SetPagesPerSide(i32::from(per_sheet)).map_err(wrong)?;
        }
    }
    let handler = PrintToPdfCompletedHandler::create(Box::new(move |result, saved| {
        done(match result {
            Ok(()) if saved => Ok(()),
            Ok(()) => Err(malakt_words::say!("WebView2 が PDF を書き込めませんでした").to_owned()),
            Err(e) => Err(e.message().to_string()),
        });
        Ok(())
    }));
    let path = HSTRING::from(path.as_os_str());
    unsafe { webview.PrintToPdf(&path, &settings, &handler) }.map_err(|e| e.message().to_string())
}

#[cfg(target_os = "macos")]
fn save_pdf(
    view: &WebView,
    path: &std::path::Path,
    setup: &crate::print_setup::PrintSetup,
    pages: Option<&[u32]>,
    done: PdfDone,
) -> Result<(), String> {
    use std::cell::Cell;
    use std::ffi::c_void;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol};
    use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
    use objc2_app_kit::{
        NSPaperOrientation, NSPrintHeaderAndFooter, NSPrintInfo, NSPrintJobSavingURL,
        NSPrintOperation, NSPrintSaveJob, NSPrintScalingFactor, NSPrintingPaginationMode,
    };
    use objc2_foundation::{MainThreadMarker, NSNumber, NSSize, NSString, NSURL};
    use wry::WebViewExtMacOS;

    struct Waiting {
        done: Cell<Option<PdfDone>>,
    }
    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "MalaktPrintFinished"]
        #[ivars = Waiting]
        struct PrintFinished;

        impl PrintFinished {
            #[unsafe(method(printOperationDidRun:success:contextInfo:))]
            fn did_run(&self, _operation: &NSPrintOperation, success: Bool, _context: *mut c_void) {
                if let Some(done) = self.ivars().done.take() {
                    done(if success.as_bool() {
                        Ok(())
                    } else {
                        Err(malakt_words::say!("macOS が PDF を書き込めませんでした").to_owned())
                    });
                }
                WAITING.with(|waiting| {
                    waiting
                        .borrow_mut()
                        .retain(|d| !std::ptr::eq::<PrintFinished>(&**d, self))
                });
            }
        }
    );
    thread_local! {
        static WAITING: RefCell<Vec<Retained<PrintFinished>>> = const { RefCell::new(Vec::new()) };
    }

    if pages.is_some() {
        return Err(
            malakt_words::say!("macOS の部品は、ページを選んで PDF にできません").to_owned(),
        );
    }
    let mtm = MainThreadMarker::new()
        .ok_or(malakt_words::say!("PDF は画面の処理の中でしか作れません"))?;
    let webview = view.webview();
    let window = webview.window().ok_or(malakt_words::say!(
        "ページがウィンドウに入っていないので、PDF にできません"
    ))?;
    let preferences = unsafe { webview.configuration().preferences() };
    if preferences.respondsToSelector(sel!(setShouldPrintBackgrounds:)) {
        unsafe { preferences.setShouldPrintBackgrounds(setup.backgrounds) };
    } else if setup.backgrounds {
        return Err(malakt_words::say!(
            "この macOS では背景のグラフィックを印刷できません（macOS 13.3 以降で使えます）"
        )
        .to_owned());
    }
    let points = |mm: f32| f64::from(mm) * 72. / 25.4;
    let (width, height) = setup.paper_mm();
    let margins = setup.margins_mm();
    let info = NSPrintInfo::new();
    info.setOrientation(if setup.landscape {
        NSPaperOrientation::Landscape
    } else {
        NSPaperOrientation::Portrait
    });
    info.setPaperSize(NSSize::new(points(width), points(height)));
    info.setTopMargin(points(margins.top));
    info.setRightMargin(points(margins.right));
    info.setBottomMargin(points(margins.bottom));
    info.setLeftMargin(points(margins.left));
    info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
    info.setVerticalPagination(NSPrintingPaginationMode::Automatic);
    unsafe {
        info.setJobDisposition(NSPrintSaveJob);
        let target = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let settings = info.dictionary();
        settings.insert(NSPrintJobSavingURL, AsRef::<AnyObject>::as_ref(&*target));
        settings.insert(
            NSPrintScalingFactor,
            AsRef::<AnyObject>::as_ref(&*NSNumber::new_f64(setup.scale_factor())),
        );
        settings.insert(
            NSPrintHeaderAndFooter,
            AsRef::<AnyObject>::as_ref(&*NSNumber::new_bool(setup.header_footer)),
        );
    }
    let operation = unsafe { webview.printOperationWithPrintInfo(&info) };
    operation.setShowsPrintPanel(false);
    operation.setShowsProgressPanel(false);
    if let Some(printing) = operation.view() {
        printing.setFrame(webview.frame());
    }
    let finished = PrintFinished::alloc(mtm).set_ivars(Waiting {
        done: Cell::new(Some(done)),
    });
    let finished: Retained<PrintFinished> = unsafe { msg_send![super(finished), init] };
    WAITING.with(|waiting| waiting.borrow_mut().push(finished.clone()));
    unsafe {
        operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
            &window,
            Some(AsRef::<AnyObject>::as_ref(&*finished)),
            Some(sel!(printOperationDidRun:success:contextInfo:)),
            std::ptr::null_mut(),
        )
    };
    Ok(())
}

#[cfg(target_os = "linux")]
fn save_pdf(
    view: &WebView,
    path: &std::path::Path,
    setup: &crate::print_setup::PrintSetup,
    pages: Option<&[u32]>,
    done: PdfDone,
) -> Result<(), String> {
    use webkit2gtk::{PrintOperation, PrintOperationExt, SettingsExt, WebViewExt};
    use wry::WebViewExtUnix;

    thread_local! {
        static PRINTING: RefCell<Vec<PrintOperation>> = const { RefCell::new(Vec::new()) };
    }
    let uri = gtk::glib::filename_to_uri(path, None).map_err(|e| {
        malakt_words::say!("{path} を URL にできません: {e}", path = path.display(), e)
    })?;
    let settings = gtk::PrintSettings::new();
    settings.set_printer("Print to File");
    settings.set(gtk::PRINT_SETTINGS_OUTPUT_FILE_FORMAT, Some("pdf"));
    settings.set(gtk::PRINT_SETTINGS_OUTPUT_URI, Some(&uri));
    let orientation = if setup.landscape {
        gtk::PageOrientation::Landscape
    } else {
        gtk::PageOrientation::Portrait
    };
    let paper = gtk::PaperSize::new(Some(setup.paper.pwg()));
    settings.set_orientation(orientation);
    settings.set_paper_size(&paper);
    settings.set_scale(setup.scale_factor() * 100.);
    settings.set_number_up(i32::from(setup.per_sheet()));
    if let Some(pages) = pages {
        let ranges: Vec<gtk::PageRange> = pages
            .iter()
            .map(|p| {
                let p = *p as i32 - 1;
                gtk::PageRange::new(p, p)
            })
            .collect();
        settings.set_print_pages(gtk::PrintPages::Ranges);
        settings.set_page_ranges(&ranges);
    }
    let page_setup = gtk::PageSetup::new();
    page_setup.set_paper_size(&paper);
    page_setup.set_orientation(orientation);
    let margins = setup.margins_mm();
    page_setup.set_top_margin(f64::from(margins.top), gtk::Unit::Mm);
    page_setup.set_right_margin(f64::from(margins.right), gtk::Unit::Mm);
    page_setup.set_bottom_margin(f64::from(margins.bottom), gtk::Unit::Mm);
    page_setup.set_left_margin(f64::from(margins.left), gtk::Unit::Mm);
    let webview = view.webview();
    if let Some(preferences) = WebViewExt::settings(&webview) {
        preferences.set_print_backgrounds(setup.backgrounds);
    } else if setup.backgrounds {
        return Err(malakt_words::say!(
            "WebKitGTK の設定を読めないので、背景のグラフィックを印刷できません"
        )
        .to_owned());
    }
    let operation = PrintOperation::new(&webview);
    operation.set_print_settings(&settings);
    operation.set_page_setup(&page_setup);
    let done = Rc::new(RefCell::new(Some(done)));
    let failed = done.clone();
    operation.connect_failed(move |_, error| {
        if let Some(done) = failed.borrow_mut().take() {
            done(Err(error.to_string()));
        }
    });
    operation.connect_finished(move |operation| {
        if let Some(done) = done.borrow_mut().take() {
            done(Ok(()));
        }
        PRINTING.with(|printing| printing.borrow_mut().retain(|p| p != operation));
    });
    PRINTING.with(|printing| printing.borrow_mut().push(operation.clone()));
    operation.print();
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn save_pdf(
    _: &WebView,
    _: &std::path::Path,
    _: &crate::print_setup::PrintSetup,
    _: Option<&[u32]>,
    _: PdfDone,
) -> Result<(), String> {
    Err(malakt_words::say!("この OS では、ページを PDF にできません").into())
}

#[cfg(windows)]
fn with_opener(builder: WebViewBuilder<'_>, opener: wry::NewWindowOpener) -> WebViewBuilder<'_> {
    use wry::WebViewBuilderExtWindows;
    builder.with_environment(opener.environment)
}

#[cfg(target_os = "macos")]
fn with_opener(builder: WebViewBuilder<'_>, opener: wry::NewWindowOpener) -> WebViewBuilder<'_> {
    use wry::WebViewBuilderExtMacos;
    builder.with_webview_configuration(opener.target_configuration)
}

#[cfg(target_os = "linux")]
fn with_opener(builder: WebViewBuilder<'_>, opener: wry::NewWindowOpener) -> WebViewBuilder<'_> {
    use wry::WebViewBuilderExtUnix;
    builder.with_related_view(opener.webview)
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn with_opener(builder: WebViewBuilder<'_>, _: wry::NewWindowOpener) -> WebViewBuilder<'_> {
    builder
}

#[cfg(windows)]
fn created(view: &WebView) -> Result<NewWindowResponse, String> {
    use wry::WebViewExtWindows;
    Ok(NewWindowResponse::Create {
        webview: view.webview(),
    })
}

#[cfg(target_os = "macos")]
fn created(view: &WebView) -> Result<NewWindowResponse, String> {
    use wry::WebViewExtMacOS;
    Ok(NewWindowResponse::Create {
        webview: objc2::rc::Retained::into_super(view.webview()),
    })
}

#[cfg(target_os = "linux")]
fn created(view: &WebView) -> Result<NewWindowResponse, String> {
    use wry::WebViewExtUnix;
    Ok(NewWindowResponse::Create {
        webview: view.webview(),
    })
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn created(_: &WebView) -> Result<NewWindowResponse, String> {
    Err(malakt_words::say!("この OS では、ページが開くウィンドウを作れません").to_owned())
}

#[cfg(not(windows))]
fn focus_window(view: &WebView, _: Parent) -> Result<(), String> {
    view.focus_parent().map_err(text)
}

#[cfg(windows)]
fn focus_window(_: &WebView, to: Parent) -> Result<(), String> {
    use windows::Win32::Foundation::{SetLastError, HWND, WIN32_ERROR};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
    let RawWindowHandle::Win32(handle) = to.0 else {
        return Err(malakt_words::say!("ウィンドウの番号を読めませんでした").to_owned());
    };
    let target = HWND(handle.hwnd.get() as _);
    unsafe { SetLastError(WIN32_ERROR(0)) };
    let previous = unsafe { SetFocus(Some(target)) };
    focus_moved(previous, unsafe { GetFocus() }, target)
}

#[cfg(windows)]
fn focus_moved(
    previous: windows::core::Result<windows::Win32::Foundation::HWND>,
    now: windows::Win32::Foundation::HWND,
    target: windows::Win32::Foundation::HWND,
) -> Result<(), String> {
    match previous {
        _ if now == target => Ok(()),
        Err(e) if e.code().is_err() => Err(e.message()),
        _ => Ok(()),
    }
}

#[cfg(windows)]
fn reparent(view: &WebView, to: Parent) -> Result<(), String> {
    use wry::WebViewExtWindows;
    let RawWindowHandle::Win32(handle) = to.0 else {
        return Err(malakt_words::say!("ウィンドウの番号を読めませんでした").to_owned());
    };
    view.reparent(handle.hwnd.get()).map_err(text)
}

#[cfg(target_os = "macos")]
fn reparent(view: &WebView, to: Parent) -> Result<(), String> {
    use wry::WebViewExtMacOS;
    let RawWindowHandle::AppKit(handle) = to.0 else {
        return Err(malakt_words::say!("ウィンドウの番号を読めませんでした").to_owned());
    };
    let parent: &objc2_app_kit::NSView = unsafe { handle.ns_view.cast().as_ref() };
    parent.addSubview(&view.webview());
    Ok(())
}

#[cfg(target_os = "linux")]
fn reparent(view: &WebView, to: Parent) -> Result<(), String> {
    use gtk::glib::translate::ToGlibPtr;
    use gtk::prelude::*;
    use wry::WebViewExtUnix;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ConnectionExt as _;

    unsafe extern "C" {
        fn gdk_x11_window_get_xid(window: *mut gtk::gdk::ffi::GdkWindow) -> std::ffi::c_ulong;
    }
    let RawWindowHandle::Xlib(handle) = to.0 else {
        return Err(malakt_words::say!("ウィンドウの番号を読めませんでした").to_owned());
    };
    let Some(window) = view.webview().toplevel().and_then(|top| top.window()) else {
        return Err(malakt_words::say!("ページのウィンドウがありません").to_owned());
    };
    let xid = unsafe { gdk_x11_window_get_xid(window.to_glib_none().0) } as u32;
    let failed = |e: &dyn std::fmt::Display| {
        malakt_words::say!("ページを別のウィンドウへ移せませんでした: {e}", e)
    };
    let (conn, _) = x11rb::connect(None).map_err(|e| failed(&e))?;
    conn.reparent_window(xid, handle.window as u32, 0, 0)
        .map_err(|e| failed(&e))?
        .check()
        .map_err(|e| failed(&e))?;
    conn.flush().map_err(|e| failed(&e))
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn reparent(_: &WebView, _: Parent) -> Result<(), String> {
    Err(malakt_words::say!("この OS では、ページを別のウィンドウへ移せません").to_owned())
}

#[cfg(windows)]
fn watch_close(view: &WebView, send: impl Fn(Event) + 'static) -> Result<(), String> {
    use webview2_com::WindowCloseRequestedEventHandler;
    use wry::WebViewExtWindows;

    let handler = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
        send(Event::Closed);
        Ok(())
    }));
    let mut token = 0i64;
    unsafe {
        view.webview()
            .add_WindowCloseRequested(&handler, &mut token)
    }
    .map_err(|e| malakt_words::say!("ページが閉じるのを受け取れません: {e}", e = e.message()))
}

#[cfg(target_os = "macos")]
fn watch_close(view: &WebView, _: impl Fn(Event) + 'static) -> Result<(), String> {
    use wry::WebViewExtMacOS;

    mac_menu::watch_close(&view.webview())
}

#[cfg(target_os = "linux")]
fn watch_close(view: &WebView, send: impl Fn(Event) + 'static) -> Result<(), String> {
    use gtk::glib::gobject_ffi;
    use gtk::glib::prelude::*;
    use gtk::glib::translate::IntoGlib;
    use webkit2gtk::WebViewExt;
    use wry::WebViewExtUnix;

    let webview = view.webview();
    let close = unsafe {
        gobject_ffi::g_signal_lookup(
            c"close".as_ptr(),
            webkit2gtk::WebView::static_type().into_glib(),
        )
    };
    if close == 0 {
        return Err(malakt_words::say!("ページが閉じるのを受け取れません").to_owned());
    }
    unsafe {
        gobject_ffi::g_signal_handlers_disconnect_matched(
            webview.as_ptr().cast(),
            gobject_ffi::G_SIGNAL_MATCH_ID,
            close,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
    webview.connect_close(move |_| send(Event::Closed));
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn watch_close(_: &WebView, _: impl Fn(Event) + 'static) -> Result<(), String> {
    Ok(())
}

pub fn create(window: &mut Window, setup: Setup) -> Result<crate::browser::Build, String> {
    let parent = parent(window)?;
    Ok(Box::new(move || build(parent, setup)))
}

fn build(parent: Parent, setup: Setup) -> Result<Rc<dyn Engine>, String> {
    #[cfg(target_os = "linux")]
    linux::init()?;
    let Setup {
        id,
        url,
        bounds,
        events,
    } = setup;
    open_view(parent, Some(&url), bounds, Route::new(id, events), None)
        .map(|view| view as Rc<dyn Engine>)
}

fn open_view(
    parent: Parent,
    url: Option<&str>,
    bounds: Bounds<Pixels>,
    route: Route,
    opener: Option<wry::NewWindowOpener>,
) -> Result<Rc<Wry>, String> {
    let send = {
        let route = route.clone();
        move |event: Event| route.send(event)
    };
    let here = Rc::new(std::cell::Cell::new(parent));
    CONTEXT.with(|context| {
        let mut context = context
            .try_borrow_mut()
            .map_err(|_| malakt_words::say!("ほかのページを開いている途中で、ブラウザを開けませんでした").to_owned())?;
        let context =
            context.get_or_insert_with(|| WebContext::new(Some(crate::browser::profile_dir())));
        let artifact_host: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let shown_host = artifact_host.clone();
        let made: Rc<RefCell<Weak<Wry>>> = Rc::default();
        let served = context.is_custom_protocol_registered(crate::artifact::SCHEME);
        let attachments_served =
            context.is_custom_protocol_registered(crate::attachment_page::SCHEME);
        let mut builder = WebViewBuilder::new_with_web_context(context);
        if let Some(url) = url {
            builder = builder.with_url(crate::artifact::for_engine(url));
        }
        #[cfg(target_os = "macos")]
        let opened = opener.is_some();
        if let Some(opener) = opener {
            builder = with_opener(builder, opener);
        }
        #[cfg(target_os = "macos")]
        {
            let profile = crate::profiles::current_id();
            if !opened && !profile.is_empty() {
                use wry::WebViewBuilderExtDarwin;
                builder = builder.with_data_store_identifier(crate::profiles::data_store_of(&profile));
            }
        }
        if !served {
            builder = builder
                .with_custom_protocol(crate::artifact::SCHEME.into(), |_, request| {
                    artifact_response(&request)
                });
        }
        if !attachments_served {
            builder = builder
                .with_custom_protocol(crate::attachment_page::SCHEME.into(), |_, request| {
                    attachment_response(&request)
                });
        }
        let builder = builder
            .with_bounds(rect(bounds))
            .with_visible(false)
            .with_focused(false)
            .with_accept_first_mouse(true)
            .with_clipboard(true)
            .with_hotkeys_zoom(false)
            .with_initialization_script(FOCUS_SCRIPT)
            .with_initialization_script_for_main_only(MOVE_SCRIPT, true)
            .with_initialization_script_for_main_only(crate::favicon::SCRIPT, true)
            .with_initialization_script_for_main_only(ZOOM_SCRIPT, false)
            .with_initialization_script_for_main_only(popup_script(), false)
            .with_initialization_script_for_main_only(key_script(), false)
            .with_initialization_script_for_main_only(crate::artifact::data_script(), true)
            .with_initialization_script_for_main_only(crate::browser::WEBMCP_SCRIPT, true)
            .with_initialization_script_for_main_only(crate::browser::BUSY_SCRIPT, false)
            .with_initialization_script_for_main_only(
                malakt_core::catch::page_script(crate::catch::browser_on()),
                true,
            )
            .with_ipc_handler({
                let send = send.clone();
                move |request| {
                    let body = request.body();
                    if let Some(asked) = body.strip_prefix(crate::artifact::DATA_PREFIX) {
                        let from = crate::artifact::canonical(&request.uri().to_string()).into_owned();
                        if crate::artifact::is_page(&from) {
                            send(Event::Data {
                                from,
                                asked: asked.to_owned(),
                            });
                        }
                        return;
                    }
                    match body.as_str() {
                        "focus" => send(Event::Focused),
                        "enter" => send(Event::Pointer(true)),
                        "leave" => send(Event::Pointer(false)),
                        "lock" => send(Event::Lock),
                        "moved" => send(Event::Moved),
                        _ => {
                            if let Some(notice) = malakt_core::catch::page_notice(body) {
                                send(Event::Notice {
                                    title: notice.title,
                                    body: notice.body,
                                });
                            } else if let Some(step) = Zoom::parse(body) {
                                send(Event::Zoom(step));
                            } else if let Some(url) = popup_url(body) {
                                send(Event::Popup(url.to_owned()));
                            } else if let Some(hint) = window_hint(body) {
                                send(Event::WindowHint(hint));
                            } else if let Some(url) = body.strip_prefix(crate::favicon::PREFIX) {
                                send(Event::Icon(url.to_owned()));
                            } else if let Some(key) = body.strip_prefix("key:") {
                                send(Event::Key(key.to_owned()));
                            }
                        }
                    }
                }
            })
            .with_navigation_handler({
                let send = send.clone();
                let artifact_host = artifact_host.clone();
                move |url| {
                    let url = crate::artifact::canonical(&url).into_owned();
                    if !stays_inside(&url) {
                        send(Event::External(url));
                        return false;
                    }
                    match leaves_artifact(artifact_host.borrow().as_deref(), &url) {
                        true => {
                            send(Event::NewTab(url));
                            false
                        }
                        false => true,
                    }
                }
            })
            .with_new_window_req_handler({
                let send = send.clone();
                let route = route.clone();
                let parent = here.clone();
                move |url, features| {
                    let url = crate::artifact::canonical(&url).into_owned();
                    let popup = features.size.is_some();
                    let child = route.waiting();
                    let made = open_view(parent.get(), None, bounds, child.clone(), Some(features.opener))
                        .and_then(|view| Ok((created(&view.view)?, view)));
                    let (response, page) = match made {
                        Ok((response, view)) => (
                            response,
                            Ok(crate::browser::hand_over(view as Rc<dyn Engine>, child)),
                        ),
                        Err(e) => (NewWindowResponse::Deny, Err(e)),
                    };
                    send(Event::Opened { url, popup, page });
                    response
                }
            })
            .with_on_page_load_handler({
                let send = send.clone();
                let made = made.clone();
                move |event, url| {
                    let url = crate::artifact::canonical(&url).into_owned();
                    let view = made.borrow().upgrade();
                    if let Some(view) = view {
                        view.at.replace(url.clone());
                        view.wear_or_report();
                    }
                    *artifact_host.borrow_mut() = crate::artifact::host(&url);
                    send(Event::Load {
                        done: matches!(event, PageLoadEvent::Finished),
                        url,
                    })
                }
            })
            .with_download_started_handler({
                let send = send.clone();
                move |url, path| {
                    let target = crate::downloads::download_target(&url, path);
                    *path = target.path;
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    send(Event::Download(Note::Started {
                        url,
                        path: path.clone(),
                        ask: target.taken || crate::download_rules::current().ask,
                    }));
                    true
                }
            })
            .with_download_completed_handler({
                let send = send.clone();
                move |url, path, ok| send(Event::Download(Note::Finished { url, path, ok }))
            })
            .with_document_title_changed_handler({
                let send = send.clone();
                move |title| send(Event::Title(title))
            });
        #[cfg(target_os = "linux")]
        let builder = builder.with_initialization_script_for_main_only(
            crate::page_tone::script(crate::page_tone::chosen()),
            false,
        );
        #[cfg(windows)]
        let builder = {
            use wry::WebViewBuilderExtWindows;
            builder
                .with_browser_accelerator_keys(false)
                .with_browser_extensions_enabled(true)
                .with_additional_browser_args(format!(
                "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disk-cache-size={WINDOWS_CACHE_BYTES}"
            ))
        };
        let view = builder
            .build_as_child(&parent)
            .map_err(|e| malakt_words::say!("ブラウザを開けませんでした: {e}", e))?;
        #[cfg(windows)]
        extension_host::keep_profile(&view);
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        customize_menu(&view, send.clone())?;
        watch_close(&view, send.clone())?;
        watch_downloads(&view, send)?;
        let view = Rc::new(Wry {
            view,
            parent: here,
            bounds: std::cell::Cell::new(bounds),
            corners: std::cell::Cell::new(Corners::default()),
            at: RefCell::new(url.unwrap_or_default().to_owned()),
            tone: std::cell::Cell::new(if cfg!(target_os = "linux") {
                crate::page_tone::chosen()
            } else {
                None
            }),
            artifact_host: shown_host,
        });
        view.wear_or_report();
        *made.borrow_mut() = Rc::downgrade(&view);
        VIEWS.with_borrow_mut(|views| views.push(Rc::downgrade(&view)));
        Ok(view)
    })
}

pub fn pump() {
    #[cfg(target_os = "linux")]
    linux::pump();
}

pub fn settle() {
    #[cfg(target_os = "linux")]
    linux::settle();
}

#[cfg(target_os = "linux")]
mod linux {
    pub fn follow_device() {
        use gtk::prelude::GtkSettingsExt;
        if !gtk::is_initialized_main_thread() {
            return;
        }
        if let (Some(settings), Some(dark)) =
            (gtk::Settings::default(), crate::page_tone::device_dark())
        {
            settings.set_gtk_application_prefer_dark_theme(dark);
        }
    }

    pub fn init() -> Result<(), String> {
        if gtk::is_initialized_main_thread() {
            return Ok(());
        }
        gtk::init().map_err(|e| malakt_words::say!("GTK を準備できませんでした: {e}", e))?;
        follow_device();
        Ok(())
    }

    pub fn pump() {
        if !gtk::is_initialized_main_thread() {
            return;
        }
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
    }

    pub fn settle() {
        if !gtk::is_initialized_main_thread() {
            return;
        }
        pump();
        if let Some(display) = gtk::gdk::Display::default() {
            display.sync();
        }
        pump();
    }

    pub fn image(
        surface: gtk::cairo::Surface,
    ) -> Result<std::sync::Arc<gpui_kit::RenderImage>, String> {
        let surface = gtk::cairo::ImageSurface::try_from(surface)
            .map_err(|_| malakt_words::say!("ページの画像の形が違います").to_owned())?;
        surface.flush();
        let (width, height) = (surface.width().max(0), surface.height().max(0));
        let stride = surface.stride().max(0) as usize;
        let row = width as usize * 4;
        let mut bgra = Vec::with_capacity(row * height as usize);
        surface
            .with_data(|data| {
                for line in data.chunks(stride).take(height as usize) {
                    for &[b, g, r, _] in line[..row.min(line.len())].as_chunks::<4>().0 {
                        bgra.extend_from_slice(&[b, g, r, 255]);
                    }
                }
            })
            .map_err(|e| malakt_words::say!("ページの画像を読めませんでした: {e}", e))?;
        let bgra = image::RgbaImage::from_raw(width as u32, height as u32, bgra)
            .ok_or_else(|| malakt_words::say!("ページの画像の大きさが合いません").to_owned())?;
        Ok(std::sync::Arc::new(gpui_kit::RenderImage::new(vec![
            image::Frame::new(bgra),
        ])))
    }
}

pub struct ExtensionHost;

#[cfg(windows)]
mod extension_host {
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;

    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Profile7, ICoreWebView2_13};
    use webview2_com::{
        take_pwstr, BrowserExtensionRemoveCompletedHandler,
        ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler,
    };
    use windows::core::{Interface, HSTRING, PWSTR};
    use wry::{WebView, WebViewExtWindows};

    use crate::extensions::{Done, Host};

    thread_local! {
        static PROFILE: RefCell<Option<ICoreWebView2Profile7>> = const { RefCell::new(None) };
    }

    const NO_PAGE: &str = malakt_words::mark!("拡張機能を読み込めるページがまだ開いていません");

    pub(super) fn keep_profile(view: &WebView) {
        let profile = unsafe {
            view.webview()
                .cast::<ICoreWebView2_13>()
                .and_then(|view| view.Profile())
                .and_then(|profile| profile.cast::<ICoreWebView2Profile7>())
        };
        if let Ok(profile) = profile {
            PROFILE.with_borrow_mut(|kept| *kept = Some(profile));
        }
    }

    fn profile() -> Result<ICoreWebView2Profile7, String> {
        PROFILE
            .with_borrow(Clone::clone)
            .ok_or_else(|| malakt_words::tell(NO_PAGE).to_owned())
    }

    type Slot<T> = Rc<RefCell<Option<Done<T>>>>;

    fn slot<T>(done: Done<T>) -> Slot<T> {
        Rc::new(RefCell::new(Some(done)))
    }

    fn finish<T>(slot: &Slot<T>, result: Result<T, String>) {
        if let Some(done) = slot.borrow_mut().take() {
            done(result);
        }
    }

    fn message(e: windows::core::Error) -> String {
        e.message().to_string()
    }

    fn id_of(
        extension: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2BrowserExtension,
    ) -> windows::core::Result<String> {
        let mut id = PWSTR::null();
        unsafe { extension.Id(&mut id)? };
        Ok(take_pwstr(id))
    }

    fn list(
        profile: &ICoreWebView2Profile7,
        done: Box<
            dyn FnOnce(
                Result<
                    Vec<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2BrowserExtension>,
                    String,
                >,
            ),
        >,
    ) {
        let slot = slot(done);
        let answer = slot.clone();
        let handler =
            ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |result, list| {
                let read = result.and_then(|()| {
                    let list = list.ok_or_else(|| {
                        windows::core::Error::from_hresult(windows::Win32::Foundation::E_POINTER)
                    })?;
                    let mut count = 0u32;
                    unsafe { list.Count(&mut count)? };
                    (0..count)
                        .map(|at| unsafe { list.GetValueAtIndex(at) })
                        .collect::<windows::core::Result<Vec<_>>>()
                });
                finish(&answer, read.map_err(message));
                Ok(())
            }));
        if let Err(e) = unsafe { profile.GetBrowserExtensions(&handler) } {
            finish(&slot, Err(message(e)));
        }
    }

    impl Host for super::ExtensionHost {
        fn installed(&self, done: Done<Vec<String>>) {
            let profile = match profile() {
                Ok(profile) => profile,
                Err(e) => return done(Err(e)),
            };
            list(
                &profile,
                Box::new(move |found| {
                    done(found.and_then(|found| {
                        found
                            .iter()
                            .map(id_of)
                            .collect::<windows::core::Result<Vec<_>>>()
                            .map_err(message)
                    }))
                }),
            );
        }

        fn add(&self, path: &Path, done: Done<String>) {
            let profile = match profile() {
                Ok(profile) => profile,
                Err(e) => return done(Err(e)),
            };
            let slot = slot(done);
            let answer = slot.clone();
            let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(
                move |result, extension| {
                    let id = result.and_then(|()| {
                        let extension = extension.ok_or_else(|| {
                            windows::core::Error::from_hresult(
                                windows::Win32::Foundation::E_POINTER,
                            )
                        })?;
                        id_of(&extension)
                    });
                    finish(&answer, id.map_err(message));
                    Ok(())
                },
            ));
            let path = HSTRING::from(path.as_os_str());
            if let Err(e) = unsafe { profile.AddBrowserExtension(&path, &handler) } {
                finish(&slot, Err(message(e)));
            }
        }

        fn remove(&self, id: &str, done: Done<()>) {
            let profile = match profile() {
                Ok(profile) => profile,
                Err(e) => return done(Err(e)),
            };
            let id = id.to_owned();
            list(
                &profile,
                Box::new(move |found| {
                    let found = match found {
                        Ok(found) => found,
                        Err(e) => return done(Err(e)),
                    };
                    let Some(extension) = found
                        .into_iter()
                        .find(|extension| id_of(extension).is_ok_and(|have| have == id))
                    else {
                        return done(Ok(()));
                    };
                    let slot = slot(done);
                    let answer = slot.clone();
                    let handler =
                        BrowserExtensionRemoveCompletedHandler::create(Box::new(move |result| {
                            finish(&answer, result.map_err(message));
                            Ok(())
                        }));
                    if let Err(e) = unsafe { extension.Remove(&handler) } {
                        finish(&slot, Err(message(e)));
                    }
                }),
            );
        }
    }
}

#[cfg(not(windows))]
impl crate::extensions::Host for ExtensionHost {
    fn installed(&self, done: crate::extensions::Done<Vec<String>>) {
        done(Err(malakt_words::tell(NO_EXTENSIONS).to_owned()))
    }

    fn add(&self, _: &std::path::Path, done: crate::extensions::Done<String>) {
        done(Err(malakt_words::tell(NO_EXTENSIONS).to_owned()))
    }

    fn remove(&self, _: &str, done: crate::extensions::Done<()>) {
        done(Err(malakt_words::tell(NO_EXTENSIONS).to_owned()))
    }
}

#[cfg(not(windows))]
const NO_EXTENSIONS: &str = malakt_words::mark!("この OS のブラウザは拡張機能を読み込めません");

#[cfg(test)]
mod tests {
    use super::{
        find_script, key_script, leaves_artifact, popup_script, popup_url, rect, rounded_rows,
        stays_inside, window_hint,
    };
    use crate::browser::WindowHint;

    #[test]
    fn a_synced_cookie_keeps_whether_it_covers_subdomains() {
        for domain in [".q7xk2mvp.example", "q7xk2mvp.example"] {
            let given = super::Cookie {
                domain: domain.into(),
                path: "/".into(),
                ..Default::default()
            };
            let made = super::raw(&given).unwrap();
            assert_eq!(super::cooked(&made).domain, domain);
            let held = super::Raw::build(("q7xk", "k3f9"))
                .domain(domain.to_owned())
                .build();
            assert_eq!(super::cooked(&held).domain, domain);
        }
    }

    #[cfg(windows)]
    #[test]
    fn keys_go_back_to_the_window_when_the_window_ends_up_with_the_focus() {
        use super::focus_moved;
        use windows::core::{Error, HRESULT};
        use windows::Win32::Foundation::{E_ACCESSDENIED, E_INVALIDARG, HWND};
        let window = HWND(1 as _);
        let elsewhere = HWND(2 as _);
        assert_eq!(focus_moved(Ok(elsewhere), window, window), Ok(()));
        assert_eq!(
            focus_moved(Err(Error::from_hresult(HRESULT(0))), window, window),
            Ok(())
        );
        assert_eq!(
            focus_moved(Err(Error::from_hresult(E_INVALIDARG)), window, window),
            Ok(())
        );
        assert_eq!(
            focus_moved(Err(Error::from_hresult(E_ACCESSDENIED)), elsewhere, window),
            Err(Error::from_hresult(E_ACCESSDENIED).message())
        );
    }

    #[test]
    fn a_page_keeps_only_the_inside_of_its_round_corners() {
        let covered = |rows: &[[i32; 4]], x: i32, y: i32| {
            rows.iter()
                .any(|[rx, ry, w, h]| x >= *rx && x < rx + w && y >= *ry && y < ry + h)
        };
        let square = rounded_rows(40, 30, [0.; 4]);
        assert_eq!(square, vec![[0, 0, 40, 30]]);

        let bottom = rounded_rows(40, 30, [0., 0., 10., 10.]);
        assert!(covered(&bottom, 0, 0));
        assert!(covered(&bottom, 39, 0));
        assert!(!covered(&bottom, 0, 29));
        assert!(!covered(&bottom, 39, 29));
        assert!(!covered(&bottom, 1, 27));
        assert!(covered(&bottom, 10, 29));
        assert!(covered(&bottom, 0, 19));
        assert!(covered(&bottom, 5, 25));
        let area: i32 = bottom.iter().map(|[_, _, w, h]| w * h).sum();
        let cut = 2. * (100. - std::f32::consts::PI * 25.);
        assert!((area as f32 - (1200. - cut)).abs() < 8., "{area}");

        let all = rounded_rows(40, 30, [10.; 4]);
        for (x, y) in [(0, 0), (39, 0), (39, 29), (0, 29)] {
            assert!(!covered(&all, x, y), "{x} {y}");
        }
        assert!(covered(&all, 20, 0));
        assert!(covered(&all, 0, 15));
    }

    #[test]
    fn the_popup_script_has_every_value_filled_in() {
        let script = popup_script();
        assert!(!script.contains("__MENU__"));
        let menu = if cfg!(windows) {
            "if (false)"
        } else {
            "if (true)"
        };
        assert!(script.contains(menu));
    }

    #[test]
    fn the_popup_script_hears_the_press_before_the_page() {
        let script = popup_script();
        assert!(script.contains(r#"window.addEventListener("auxclick", pressed, true);"#));
        assert!(script.contains(r#"window.addEventListener("click", pressed, true);"#));
    }

    #[test]
    fn window_hints_come_from_the_page() {
        assert_eq!(window_hint("window:"), Some(WindowHint::Pressed));
        assert_eq!(
            window_hint("menu:https://ij8nrifm.example/a"),
            Some(WindowHint::Menu(Some("https://ij8nrifm.example/a".into())))
        );
        assert_eq!(window_hint("menu:"), Some(WindowHint::Menu(None)));
        assert_eq!(window_hint("user"), Some(WindowHint::User));
        assert_eq!(window_hint("menu:javascript:alert(1)"), None);
        assert_eq!(window_hint("popup:https://ij8nrifm.example/a"), None);
        assert_eq!(window_hint("focus"), None);
    }

    #[test]
    fn the_key_script_has_every_value_filled_in() {
        let script = key_script();
        for mark in ["__TAKE__", "__SOFT__", "__PRINT__"] {
            assert!(!script.contains(mark), "{mark}");
        }
        let print = format!(
            "window.print = () => send(\"{}\")",
            crate::shell_keys::PRINT_KEY
        );
        assert!(script.contains(&print));
    }

    #[test]
    fn only_web_links_open_in_a_small_window() {
        assert_eq!(
            popup_url("popup:https://ij8nrifm.example/a"),
            Some("https://ij8nrifm.example/a")
        );
        assert_eq!(popup_url("popup:javascript:alert(1)"), None);
        assert_eq!(popup_url("popup:file:///etc/passwd"), None);
        assert_eq!(popup_url("zoom:in"), None);
    }

    #[test]
    fn only_web_pages_stay_inside() {
        assert!(stays_inside("https://ij8nrifm.example/"));
        assert!(stays_inside("HTTP://ij8nrifm.example"));
        assert!(stays_inside("about:blank"));
        assert!(stays_inside("file:///C:/Users/me/a.html"));
        assert!(stays_inside("attachment://aq7xk2mvp/q7xk2mvp.pdf"));
        assert!(!stays_inside("mailto:a@ij8nrifm.example"));
        assert!(!stays_inside("malakt-mahoz://task/abc"));
        assert!(!stays_inside("vscode://file/x"));
    }

    #[test]
    fn the_find_script_starts_over_unless_it_goes_on() {
        let first = find_script("ニャーニ", false, false);
        assert!(first.contains("removeAllRanges"));
        assert!(first.contains(r#"window.find("ニャーニ", false, false, true"#));
        let next = find_script("ニャーニ", true, true);
        assert!(!next.contains("removeAllRanges"));
        assert!(next.contains(r#"window.find("ニャーニ", false, true, true"#));
    }

    #[test]
    fn an_artifact_page_leaves_only_for_another_place() {
        let from = crate::artifact::host("artifact://aq7xk2mvp/");
        assert!(from.is_some());
        let from = from.as_deref();
        assert!(!leaves_artifact(from, "artifact://aq7xk2mvp/page"));
        assert!(!leaves_artifact(from, "about:blank"));
        assert!(!leaves_artifact(from, "data:text/plain,q7xk2mvp"));
        assert!(leaves_artifact(from, "artifact://az3r8wq/"));
        let old = crate::artifact::version_url("q7xk2mvp", "z3r8wq", 2);
        assert!(!leaves_artifact(from, &old));
        assert!(!leaves_artifact(
            crate::artifact::host(&old).as_deref(),
            "artifact://aq7xk2mvp/"
        ));
        assert!(leaves_artifact(from, "https://ij8nrifm.example/"));
        assert!(!leaves_artifact(None, "https://ij8nrifm.example/"));
    }

    #[test]
    fn the_page_is_placed_at_the_bounds_it_is_given() {
        use gpui_kit::{point, px, size, Bounds};
        let placed = rect(Bounds {
            origin: point(px(10.), px(20.)),
            size: size(px(300.), px(200.)),
        });
        assert_eq!(
            placed.position,
            wry::dpi::LogicalPosition::new(10.0, 20.0).into()
        );
        assert_eq!(placed.size, wry::dpi::LogicalSize::new(300.0, 200.0).into());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_page_picture_keeps_its_size_and_colors() {
        use gtk::cairo::{Context, Format, ImageSurface};
        let surface = ImageSurface::create(Format::ARgb32, 3, 2).unwrap();
        {
            let paint = Context::new(&surface).unwrap();
            paint.set_source_rgb(1.0, 0.0, 0.0);
            paint.paint().unwrap();
        }
        let image = super::linux::image((*surface).clone()).unwrap();
        assert_eq!(
            image.size(0),
            gpui_kit::size(gpui_kit::DevicePixels(3), gpui_kit::DevicePixels(2))
        );
        let bytes = image.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), 3 * 2 * 4);
        assert!(
            bytes.chunks(4).all(|px| px == [0, 0, 255, 255]),
            "{bytes:?}"
        );
    }
}
