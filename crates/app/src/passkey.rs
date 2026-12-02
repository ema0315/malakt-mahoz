use std::sync::Arc;

use gpui_kit::*;
pub use malakt_passkey::{Failure, Request};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub type Verify = Arc<dyn Fn(Request) -> Result<(), Failure> + Send + Sync>;

pub struct Passkey(pub Verify);

impl Global for Passkey {}

pub fn init(cx: &mut App) {
    cx.set_global(Passkey(Arc::new(|request| {
        malakt_passkey::verify(&request)
    })));
}

pub fn native_window(window: &Window) -> Option<isize> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}
