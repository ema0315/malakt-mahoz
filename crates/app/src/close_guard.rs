//! ウィンドウの × の場所を、見張り（`malakt-guard`）に知らせる。
//!
//! ファイルを選ぶ画面が開かないまま止まると、Windows はウィンドウを押せない状態のまま残し、× も届かない。
//! 見張りは別のスレッドでマウスを見て、× を押したら必ず閉じる。
//!
//! × のあるウィンドウは、動かしている間の描き直しも止める（`malakt_guard::smooth_move`）。

use gpui_kit::{canvas, IntoElement, Pixels, Styled, Window};

/// × のボタンに重ねる。描くたびに、その場所を見張りに知らせる。
pub fn mark() -> impl IntoElement {
    canvas(|bounds, window, _| note(bounds, window), |_, _, _, _| ())
        .absolute()
        .inset_0()
}

fn note(bounds: gpui_kit::Bounds<Pixels>, window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    // テストのウィンドウは、OS のウィンドウを持たない
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    // 動かしている間は描き直さない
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
