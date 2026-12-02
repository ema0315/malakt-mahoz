use gpui_kit::{canvas, IntoElement, Pixels, Styled, Window};

pub fn mark() -> impl IntoElement {
    canvas(|bounds, window, _| note(bounds, window), |_, _, _, _| ())
        .absolute()
        .inset_0()
}

fn note(bounds: gpui_kit::Bounds<Pixels>, window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    malakt_guard::smooth_move(handle.hwnd.get());
    let scale = window.scale_factor();
    let px = |v: Pixels| (f32::from(v) * scale).round() as i32;
    malakt_guard::close_button(
        handle.hwnd.get(),
        malakt_guard::Rect {
            left: px(bounds.left()),
            top: px(bounds.top()),
            right: px(bounds.right()),
            bottom: px(bounds.bottom()),
        },
    );
}
