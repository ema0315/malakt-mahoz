use std::path::{Path, PathBuf};

use gpui_kit::*;
use raw_window_handle::HasWindowHandle;

pub use crate::drag_ghost::Native;

pub const START: f32 = 4.;

#[derive(Clone, Copy)]
pub struct FileDragOs {
    pub native: fn(&Window) -> Option<Native>,
    pub drag: fn(Native, &Path) -> Result<(), String>,
    pub later: bool,
}

impl Global for FileDragOs {}

impl Default for FileDragOs {
    fn default() -> Self {
        Self {
            native: os::native,
            drag: os::drag,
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
            _ => Err(format!(
                "この OS では {} をドラッグで渡せません",
                path.display()
            )),
        }
    }

    #[cfg(target_os = "windows")]
    mod win32 {
        use super::*;
        use windows::core::HSTRING;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Com::{IBindCtx, IDataObject};
        use windows::Win32::System::Ole::{IDropSource, DROPEFFECT_COPY, DROPEFFECT_LINK};
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        use windows::Win32::UI::Shell::{
            BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop,
        };

        pub fn drag(hwnd: isize, path: &Path) -> Result<(), String> {
            if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0 {
                return Ok(());
            }
            let failed = |error: windows::core::Error| {
                format!(
                    "{} をドラッグで渡せませんでした: {}",
                    path.display(),
                    error.message()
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
            NSDraggingSource, NSView, NSWorkspace,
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

        pub fn drag(view: usize, path: &Path) -> Result<(), String> {
            let failed =
                |why: &str| format!("{} をドラッグで渡せませんでした: {why}", path.display());
            let mtm = MainThreadMarker::new().ok_or_else(|| failed("画面の処理の外です"))?;
            let event = NSApplication::sharedApplication(mtm)
                .currentEvent()
                .ok_or_else(|| failed("マウスの操作が見つかりません"))?;
            let text = path
                .to_str()
                .ok_or_else(|| failed("パスを文字にできません"))?;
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
