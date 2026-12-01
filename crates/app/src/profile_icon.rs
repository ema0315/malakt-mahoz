//! OS に見せるアプリのアイコンに、プロファイルの印（[`profiles::icon_image`]）を付ける。
//!
//! - Windows: ウィンドウのアイコン（タスクバーと Alt+Tab）。プロファイルごとに AppUserModelID が違うので、
//!   タスクバーのボタンもプロファイルごとに分かれる
//! - macOS: Dock のアイコン（プロセスごと）
//! - Linux（X11）: ウィンドウを開くときに渡し（`WindowOptions::icon`）、変えたら `_NET_WM_ICON` を書き直す

use gpui_kit::*;

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
use crate::profiles;
use crate::profiles::Profile;

/// 今のプロファイルの印を、開いているすべてのウィンドウ（と Dock）に付ける。印がなければ、元のアイコンに戻す。
pub fn apply_all(profile: &Profile, cx: &mut App) {
    #[cfg(target_os = "macos")]
    mac::set_dock(profiles::icon_image(profile, 256).as_ref());
    #[cfg(windows)]
    {
        let icon = win::remember(profile);
        for window in cx.windows() {
            // もう閉じたウィンドウには付けない
            let _ = window.update(cx, |_, window, _| win::set(window, icon));
        }
    }
    #[cfg(target_os = "linux")]
    {
        let image = profiles::icon_image(profile, 64).or_else(|| {
            image::load_from_memory_with_format(
                include_bytes!("../assets/icon/icon.png"),
                image::ImageFormat::Png,
            )
            .ok()
            .map(|icon| {
                icon.resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
                    .into_rgba8()
            })
        });
        if let Some(image) = image {
            let ids: Vec<u32> = cx
                .windows()
                .into_iter()
                .filter_map(|window| {
                    window
                        .update(cx, |_, window, _| x11::id(window))
                        .ok()
                        .flatten()
                })
                .collect();
            if let Err(error) = x11::set(&ids, &image) {
                // ウィンドウのアイコンが変わらないだけ。次に開いたウィンドウには付く
                eprintln!("{error}");
            }
        }
    }
    let _ = (profile, &cx);
}

/// 開いたばかりのウィンドウに、今のプロファイルの印を付ける（Windows）。
pub fn opened(window: AnyWindowHandle, cx: &mut App) {
    #[cfg(windows)]
    {
        let profile = profiles::global(cx).profile.clone();
        if !profile.badged() {
            return;
        }
        let icon = win::remember(&profile);
        // もう閉じたウィンドウには付けない
        let _ = window.update(cx, |_, window, _| win::set(window, icon));
    }
    let _ = (window, cx);
}

#[cfg(target_os = "linux")]
mod x11 {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    /// X11 のウィンドウの番号。Wayland なら `None`。
    pub fn id(window: &gpui_kit::Window) -> Option<u32> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Xcb(handle) => Some(u32::from(handle.window)),
            RawWindowHandle::Xlib(handle) => Some(handle.window as u32),
            _ => None,
        }
    }

    /// ウィンドウのアイコン（`_NET_WM_ICON`）を書き直す。
    pub fn set(windows: &[u32], image: &image::RgbaImage) -> Result<(), String> {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
        use x11rb::wrapper::ConnectionExt as _;
        if windows.is_empty() {
            return Ok(());
        }
        let failed =
            |e: &dyn std::fmt::Display| format!("ウィンドウのアイコンを変えられませんでした: {e}");
        let (conn, _) = x11rb::connect(None).map_err(|e| failed(&e))?;
        let atom = conn
            .intern_atom(false, b"_NET_WM_ICON")
            .map_err(|e| failed(&e))?
            .reply()
            .map_err(|e| failed(&e))?
            .atom;
        let (width, height) = image.dimensions();
        let mut data = vec![width, height];
        data.extend(image.pixels().map(|p| {
            let [r, g, b, a] = p.0;
            (u32::from(a) << 24) | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
        }));
        for window in windows {
            conn.change_property32(PropMode::REPLACE, *window, atom, AtomEnum::CARDINAL, &data)
                .map_err(|e| failed(&e))?
                .check()
                .map_err(|e| failed(&e))?;
        }
        conn.flush().map_err(|e| failed(&e))?;
        Ok(())
    }
}

#[cfg(windows)]
mod win {
    use std::sync::Mutex;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HGDIOBJ};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, SendMessageW, HICON, ICONINFO, ICON_BIG, ICON_SMALL, WM_SETICON,
    };

    use crate::profiles::{self, Profile};

    /// 作ったアイコン（の値）と、その元のアイコンと色。印を変えるまで使い続ける。
    static ICON: Mutex<Option<(String, isize)>> = Mutex::new(None);

    /// プロファイルの印のアイコンを作って覚える。印がなければ元のアイコン（0）。
    pub fn remember(profile: &Profile) -> isize {
        let Some(image) = profiles::icon_image(profile, 256) else {
            return 0;
        };
        let key = format!("{:?}|{:?}", profile.icon, profile.color);
        let mut held = ICON.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((made, icon)) = held.as_ref() {
            if *made == key {
                return *icon;
            }
        }
        let icon = create(&image).map_or(0, |icon| icon.0 as isize);
        if icon != 0 {
            *held = Some((key, icon));
        }
        icon
    }

    fn create(image: &image::RgbaImage) -> Option<HICON> {
        let (width, height) = image.dimensions();
        let bgra: Vec<u8> = image
            .pixels()
            .flat_map(|p| [p.0[2], p.0[1], p.0[0], p.0[3]])
            .collect();
        // 1 行は 16 ビットの倍数にそろえる
        let mask = vec![0u8; (width.div_ceil(16) * 2 * height) as usize];
        // SAFETY: 渡すバッファは、呼んでいる間だけ生きていればよい（OS が写す）
        unsafe {
            let color = CreateBitmap(
                width as i32,
                height as i32,
                1,
                32,
                Some(bgra.as_ptr().cast()),
            );
            let mask = CreateBitmap(
                width as i32,
                height as i32,
                1,
                1,
                Some(mask.as_ptr().cast()),
            );
            let info = ICONINFO {
                fIcon: true.into(),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask,
                hbmColor: color,
            };
            let icon = CreateIconIndirect(&info).ok();
            // アイコンは写しを持つので、元の画像は要らない（消せなくても少し残るだけ）
            let _ = DeleteObject(HGDIOBJ(color.0));
            let _ = DeleteObject(HGDIOBJ(mask.0));
            icon
        }
    }

    pub fn set(window: &gpui_kit::Window, icon: isize) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(handle.hwnd.get() as *mut core::ffi::c_void);
        // SAFETY: `hwnd` は、このウィンドウが開いている間ずっと生きている。メインスレッドで呼ぶ
        unsafe {
            for size in [ICON_BIG, ICON_SMALL] {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(size as usize)),
                    Some(LPARAM(icon)),
                );
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    /// Dock のアイコンを変える。`None` なら、バンドルのアイコンに戻す。
    pub fn set_dock(image: Option<&image::RgbaImage>) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        let Some(image) = image else {
            // SAFETY: メインスレッドで呼ぶ
            unsafe { app.setApplicationIconImage(None) };
            return;
        };
        let mut png = std::io::Cursor::new(Vec::new());
        if image.write_to(&mut png, image::ImageFormat::Png).is_err() {
            return;
        }
        let data = NSData::with_bytes(png.get_ref());
        let Some(icon) = NSImage::initWithData(NSImage::alloc(), &data) else {
            return;
        };
        // SAFETY: メインスレッドで呼ぶ
        unsafe { app.setApplicationIconImage(Some(&icon)) };
    }
}
