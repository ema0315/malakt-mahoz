use std::path::{Path, PathBuf};

use gpui_kit::*;
use raw_window_handle::HasWindowHandle;

pub use crate::drag_ghost::Native;

pub const START: f32 = 4.;

#[derive(Clone, Copy)]
pub struct FileDragOs {
    pub native: fn(&Window) -> Option<Native>,
    pub drag: fn(Native, &Path) -> Result<(), String>,
    pub text: fn(Native, &str) -> Result<(), String>,
    pub later: bool,
}

impl Global for FileDragOs {}

impl Default for FileDragOs {
    fn default() -> Self {
        Self {
            native: os::native,
            drag: os::drag,
            text: os::text,
            later: cfg!(target_os = "windows"),
        }
    }
}

pub fn moved_enough(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    let (x, y) = (f32::from(to.x - from.x), f32::from(to.y - from.y));
    x * x + y * y >= START * START
}

pub fn drag_file(
    path: PathBuf,
    window: &Window,
    cx: &mut App,
    failed: impl FnOnce(String, &mut App) + 'static,
) -> bool {
    let os = *cx.default_global::<FileDragOs>();
    let Some(native) = (os.native)(window) else {
        return false;
    };
    if os.later {
        cx.spawn(async move |cx| {
            if let Err(error) = (os.drag)(native, &path) {
                cx.update(|cx| failed(error, cx));
            }
        })
        .detach();
    } else if let Err(error) = (os.drag)(native, &path) {
        failed(error, cx);
    }
    true
}

pub fn drag_text(
    text: String,
    window: &Window,
    cx: &mut App,
    failed: impl FnOnce(String, &mut App) + 'static,
) -> bool {
    let os = *cx.default_global::<FileDragOs>();
    let Some(native) = (os.native)(window) else {
        return false;
    };
    if os.later {
        cx.spawn(async move |cx| {
            if let Err(error) = (os.text)(native, &text) {
                cx.update(|cx| failed(error, cx));
            }
        })
        .detach();
    } else if let Err(error) = (os.text)(native, &text) {
        failed(error, cx);
    }
    true
}

mod os {
    use super::*;

    pub fn native(window: &Window) -> Option<Native> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            #[cfg(target_os = "windows")]
            raw_window_handle::RawWindowHandle::Win32(handle) => {
                Some(Native::Win32(handle.hwnd.get()))
            }
            #[cfg(target_os = "macos")]
            raw_window_handle::RawWindowHandle::AppKit(handle) => {
                Some(Native::AppKit(handle.ns_view.as_ptr() as usize))
            }
            _ => None,
        }
    }

    pub fn drag(source: Native, path: &Path) -> Result<(), String> {
        match source {
            #[cfg(target_os = "windows")]
            Native::Win32(hwnd) => win32::drag(hwnd, path),
            #[cfg(target_os = "macos")]
            Native::AppKit(view) => appkit::drag(view, path),
            _ => Err(malakt_words::say!(
                "この OS では {path} をドラッグで渡せません",
                path = path.display()
            )),
        }
    }

    pub fn text(source: Native, text: &str) -> Result<(), String> {
        match source {
            #[cfg(target_os = "windows")]
            Native::Win32(hwnd) => win32::text(hwnd, text),
            #[cfg(target_os = "macos")]
            Native::AppKit(view) => appkit::text(view, text),
            _ => Err(malakt_words::say!(
                "この OS では {text} をドラッグで渡せません",
                text
            )),
        }
    }

    #[cfg(target_os = "windows")]
    mod win32 {
        use super::*;
        use windows::core::HSTRING;
        use windows::Win32::Foundation::{HGLOBAL, HWND};
        use windows::Win32::System::Com::{
            IBindCtx, IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0,
            TYMED_HGLOBAL,
        };
        use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
        use windows::Win32::System::Memory::{
            GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
        };
        use windows::Win32::System::Ole::{
            IDropSource, CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_LINK,
        };
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        use windows::Win32::UI::Shell::{
            BHID_DataObject, IShellItem, SHCreateDataObject, SHCreateItemFromParsingName,
            SHDoDragDrop,
        };

        fn global_text(text: &str) -> windows::core::Result<HGLOBAL> {
            let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
            unsafe {
                let global = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
                let to = GlobalLock(global) as *mut u16;
                if to.is_null() {
                    return Err(windows::core::Error::from_thread());
                }
                std::ptr::copy_nonoverlapping(wide.as_ptr(), to, wide.len());
                let _ = GlobalUnlock(global);
                Ok(global)
            }
        }

        fn put(data: &IDataObject, format: u16, text: &str) -> windows::core::Result<()> {
            let format = FORMATETC {
                cfFormat: format,
                ptd: std::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0 as u32,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            let medium = STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 {
                    hGlobal: global_text(text)?,
                },
                pUnkForRelease: std::mem::ManuallyDrop::new(None),
            };
            unsafe { data.SetData(&format, &medium, true) }
        }

        pub fn text(hwnd: isize, text: &str) -> Result<(), String> {
            if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0 {
                return Ok(());
            }
            let failed = |error: windows::core::Error| {
                malakt_words::say!(
                    "{text} をドラッグで渡せませんでした: {error}",
                    text,
                    error = error.message()
                )
            };
            unsafe {
                let data: IDataObject =
                    SHCreateDataObject(None, None, None::<&IDataObject>).map_err(failed)?;
                put(&data, CF_UNICODETEXT.0, text).map_err(failed)?;
                let url = RegisterClipboardFormatW(windows::core::w!("UniformResourceLocatorW"));
                if let Ok(url) = u16::try_from(url) {
                    put(&data, url, text).map_err(failed)?;
                }
                SHDoDragDrop(
                    Some(HWND(hwnd as *mut core::ffi::c_void)),
                    &data,
                    None::<&IDropSource>,
                    DROPEFFECT_COPY | DROPEFFECT_LINK,
                )
                .map_err(failed)?;
            }
            Ok(())
        }

        pub fn drag(hwnd: isize, path: &Path) -> Result<(), String> {
            if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0 {
                return Ok(());
            }
            let failed = |error: windows::core::Error| {
                malakt_words::say!(
                    "{path} をドラッグで渡せませんでした: {error}",
                    path = path.display(),
                    error = error.message()
                )
            };
            unsafe {
                let item: IShellItem =
                    SHCreateItemFromParsingName(&HSTRING::from(path), None::<&IBindCtx>)
                        .map_err(failed)?;
                let data: IDataObject = item
                    .BindToHandler(None::<&IBindCtx>, &BHID_DataObject)
                    .map_err(failed)?;
                SHDoDragDrop(
                    Some(HWND(hwnd as *mut core::ffi::c_void)),
                    &data,
                    None::<&IDropSource>,
                    DROPEFFECT_COPY | DROPEFFECT_LINK,
                )
                .map_err(failed)?;
            }
            Ok(())
        }
    }

    #[cfg(target_os = "macos")]
    mod appkit {
        use super::*;
        use std::cell::RefCell;

        use objc2::rc::Retained;
        use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
        use objc2::{define_class, msg_send, AnyThread, MainThreadOnly};
        use objc2_app_kit::{
            NSApplication, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession,
            NSDraggingSource, NSImage, NSImageNameNetwork, NSView, NSWorkspace,
        };
        use objc2_foundation::{
            MainThreadMarker, NSArray, NSPoint, NSRect, NSSize, NSString, NSURL,
        };

        define_class!(
            #[unsafe(super(NSObject))]
            #[thread_kind = MainThreadOnly]
            #[name = "MalaktFileDragSource"]
            struct Source;

            unsafe impl NSObjectProtocol for Source {}

            unsafe impl NSDraggingSource for Source {
                #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
                fn operations(
                    &self,
                    _session: &NSDraggingSession,
                    _context: NSDraggingContext,
                ) -> NSDragOperation {
                    NSDragOperation::Copy
                }
            }
        );

        thread_local! {
            static SOURCE: RefCell<Option<Retained<Source>>> = const { RefCell::new(None) };
        }

        const ICON: f64 = 32.;

        pub fn text(view: usize, text: &str) -> Result<(), String> {
            let failed = |why: &str| {
                malakt_words::say!("{text} をドラッグで渡せませんでした: {why}", text, why)
            };
            let mtm = MainThreadMarker::new()
                .ok_or_else(|| failed(malakt_words::say!("画面の処理の外です")))?;
            let event = NSApplication::sharedApplication(mtm)
                .currentEvent()
                .ok_or_else(|| failed(malakt_words::say!("マウスの操作が見つかりません")))?;
            let url = NSURL::URLWithString(&NSString::from_str(text))
                .ok_or_else(|| failed(malakt_words::say!("URL として読めません")))?;
            let view = unsafe { &*(view as *const NSView) };
            let item = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&*url),
            );
            let at = view.convertPoint_fromView(event.locationInWindow(), None);
            let frame = NSRect::new(
                NSPoint::new(at.x - ICON / 2., at.y - ICON / 2.),
                NSSize::new(ICON, ICON),
            );
            let icon = NSImage::imageNamed(unsafe { NSImageNameNetwork });
            let contents: Option<&AnyObject> = icon.as_deref().map(|icon| icon as &AnyObject);
            unsafe { item.setDraggingFrame_contents(frame, contents) };
            let source: Retained<Source> = unsafe { msg_send![Source::alloc(mtm), init] };
            let items = NSArray::from_retained_slice(&[item]);
            view.beginDraggingSessionWithItems_event_source(
                &items,
                &event,
                ProtocolObject::from_ref(&*source),
            );
            SOURCE.with(|kept| *kept.borrow_mut() = Some(source));
            Ok(())
        }

        pub fn drag(view: usize, path: &Path) -> Result<(), String> {
            let failed = |why: &str| {
                malakt_words::say!(
                    "{path} をドラッグで渡せませんでした: {why}",
                    path = path.display(),
                    why
                )
            };
            let mtm = MainThreadMarker::new()
                .ok_or_else(|| failed(malakt_words::say!("画面の処理の外です")))?;
            let event = NSApplication::sharedApplication(mtm)
                .currentEvent()
                .ok_or_else(|| failed(malakt_words::say!("マウスの操作が見つかりません")))?;
            let text = path
                .to_str()
                .ok_or_else(|| failed(malakt_words::say!("パスを文字にできません")))?;
            let text = NSString::from_str(text);
            let view = unsafe { &*(view as *const NSView) };
            let url = NSURL::fileURLWithPath(&text);
            let item = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&*url),
            );
            let icon = NSWorkspace::sharedWorkspace().iconForFile(&text);
            let at = view.convertPoint_fromView(event.locationInWindow(), None);
            let frame = NSRect::new(
                NSPoint::new(at.x - ICON / 2., at.y - ICON / 2.),
                NSSize::new(ICON, ICON),
            );
            let contents: &AnyObject = &icon;
            unsafe { item.setDraggingFrame_contents(frame, Some(contents)) };
            let source: Retained<Source> = unsafe { msg_send![Source::alloc(mtm), init] };
            let items = NSArray::from_retained_slice(&[item]);
            view.beginDraggingSessionWithItems_event_source(
                &items,
                &event,
                ProtocolObject::from_ref(&*source),
            );
            SOURCE.with(|kept| *kept.borrow_mut() = Some(source));
            Ok(())
        }
    }
}
