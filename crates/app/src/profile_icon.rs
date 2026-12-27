use gpui_kit::*;

use std::sync::{Arc, Mutex};

use crate::profiles;

pub fn image(cx: &App, size: u32) -> Option<image::RgbaImage> {
    let profile = &profiles::global(cx).profile;
    let look = crate::app_look::current(cx);
    if !look.changed_icon() && !profile.badged() {
        return None;
    }
    let base = crate::app_look::base_image(look, &crate::db::shared(cx).read(cx).store, size)
        .or_else(|| profiles::standard_icon(size))?;
    Some(if profile.badged() {
        profiles::badge(base, profile)
    } else {
        base
    })
}

fn key(cx: &App) -> String {
    let profile = &profiles::global(cx).profile;
    let look = crate::app_look::current(cx);
    format!(
        "{:?}|{:?}|{:?}|{:?}",
        profile.icon, profile.color, look.icon, look.color
    )
}

static WINDOW: Mutex<Option<(String, Option<Arc<image::RgbaImage>>)>> = Mutex::new(None);

pub fn window_icon(cx: &App) -> Option<Arc<image::RgbaImage>> {
    let key = key(cx);
    let mut held = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((made, icon)) = held.as_ref() {
        if *made == key {
            return icon.clone();
        }
    }
    let icon = image(cx, 256)
        .or_else(|| profiles::standard_icon(256))
        .map(Arc::new);
    *held = Some((key, icon.clone()));
    icon
}

pub fn changed(cx: &App) -> bool {
    crate::app_look::current(cx).changed_icon() || profiles::global(cx).profile.badged()
}

pub fn apply_all(cx: &mut App) {
    #[cfg(target_os = "macos")]
    mac::set_dock(image(cx, 256).as_ref());
    #[cfg(windows)]
    {
        let icon = win::remember(key(cx), image(cx, 256));
        let pin = pin(cx);
        for window in cx.windows() {
            show(window, icon, pin.as_ref(), cx);
        }
        win::shortcuts(pin.as_ref());
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(image) = window_icon(cx) {
            let small = image::imageops::resize(
                image.as_ref(),
                64,
                64,
                image::imageops::FilterType::Lanczos3,
            );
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
            if let Err(error) = x11::set(&ids, &small) {
                eprintln!("{error}");
            }
        }
    }
    let _ = &cx;
}

pub fn opened(window: AnyWindowHandle, cx: &mut App) {
    #[cfg(windows)]
    {
        if !changed(cx) {
            return;
        }
        let icon = win::remember(key(cx), image(cx, 256));
        let pin = pin(cx);
        show(window, icon, pin.as_ref(), cx);
    }
    let _ = (window, cx);
}

#[cfg(windows)]
fn show(
    window: AnyWindowHandle,
    icon: isize,
    pin: Option<&crate::taskbar::Relaunch>,
    cx: &mut App,
) {
    let shown = window
        .update(cx, |_, window, _| win::set(window, icon, pin))
        .map_err(|e| e.to_string())
        .and_then(|set| set);
    if let Err(error) = shown {
        eprintln!(
            "{}",
            malakt_words::say!("ウィンドウのアイコンを変えられませんでした: {error}", error)
        );
    }
}

#[cfg(windows)]
fn pin(cx: &App) -> Option<crate::taskbar::Relaunch> {
    if !changed(cx) {
        return None;
    }
    let made = win::file(key(cx), |size| image(cx, size));
    let exe = std::env::current_exe().map_err(|e| e.to_string());
    let (icon, exe) = match made.and_then(|icon| Ok((icon, exe?))) {
        Ok(found) => found,
        Err(error) => {
            eprintln!(
                "{}",
                malakt_words::say!("ウィンドウのアイコンを変えられませんでした: {error}", error)
            );
            return None;
        }
    };
    let look = crate::app_look::current(cx);
    let name = match crate::profile_label() {
        Some(label) => format!("{} - {label}", look.name()),
        None => look.name().to_owned(),
    };
    let mut command = format!("\"{}\"", exe.display());
    for arg in profiles::launch_args(&profiles::current_id()) {
        command.push(' ');
        command.push_str(&arg);
    }
    Some(crate::taskbar::Relaunch {
        app_id: crate::app_id().to_owned(),
        command,
        name,
        icon,
    })
}

#[cfg(target_os = "linux")]
mod x11 {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    pub fn id(window: &gpui_kit::Window) -> Option<u32> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Xcb(handle) => Some(u32::from(handle.window)),
            RawWindowHandle::Xlib(handle) => Some(handle.window as u32),
            _ => None,
        }
    }

    pub fn set(windows: &[u32], image: &image::RgbaImage) -> Result<(), String> {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
        use x11rb::wrapper::ConnectionExt as _;
        if windows.is_empty() {
            return Ok(());
        }
        let failed = |e: &dyn std::fmt::Display| {
            malakt_words::say!("ウィンドウのアイコンを変えられませんでした: {e}", e)
        };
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
    use std::hash::{Hash, Hasher};
    use std::path::PathBuf;
    use std::sync::Mutex;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HGDIOBJ};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, SendMessageW, HICON, ICONINFO, ICON_BIG, ICON_SMALL, WM_SETICON,
    };

    static ICON: Mutex<Option<(String, isize)>> = Mutex::new(None);

    pub fn remember(key: String, image: Option<image::RgbaImage>) -> isize {
        let Some(image) = image else {
            return 0;
        };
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
        let mask = vec![0u8; (width.div_ceil(16) * 2 * height) as usize];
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
            let _ = DeleteObject(HGDIOBJ(color.0));
            let _ = DeleteObject(HGDIOBJ(mask.0));
            icon
        }
    }

    fn icons() -> PathBuf {
        malakt_core::home::base_dir().join("icons")
    }

    static FILE: Mutex<Option<(String, PathBuf)>> = Mutex::new(None);

    pub fn file(
        key: String,
        image: impl Fn(u32) -> Option<image::RgbaImage>,
    ) -> Result<PathBuf, String> {
        let mut held = FILE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((made, path)) = held.as_ref() {
            if *made == key {
                return Ok(path.clone());
            }
        }
        let mut pictures = Vec::new();
        for size in [16, 24, 32, 48, 256] {
            let Some(picture) = image(size) else {
                continue;
            };
            let mut png = std::io::Cursor::new(Vec::new());
            picture
                .write_to(&mut png, image::ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            pictures.push((size, png.into_inner()));
        }
        let bytes = crate::taskbar::ico(&pictures);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let path = icons().join(format!("{:016x}.ico", hasher.finish()));
        std::fs::create_dir_all(icons())
            .and_then(|_| std::fs::write(&path, bytes))
            .map_err(|e| e.to_string())?;
        *held = Some((key, path.clone()));
        Ok(path)
    }

    pub fn shortcuts(pin: Option<&crate::taskbar::Relaunch>) {
        let (Some(roaming), Ok(exe)) = (std::env::var_os("APPDATA"), std::env::current_exe())
        else {
            return;
        };
        let roaming = PathBuf::from(roaming);
        let folders = [
            roaming.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"),
            roaming.join(r"Microsoft\Windows\Start Menu\Programs"),
        ];
        let arguments = crate::profiles::launch_args(&crate::profiles::current_id()).join(" ");
        let wanted = pin.map(|pin| pin.icon.as_path());
        for (file, error) in
            crate::taskbar::set_shortcuts(&folders, &exe, &arguments, &icons(), wanted)
        {
            eprintln!(
                "{}",
                malakt_words::say!(
                    "ショートカットのアイコンを変えられませんでした: {file}: {error}",
                    file = file.display(),
                    error
                )
            );
        }
    }

    pub fn set(
        window: &gpui_kit::Window,
        icon: isize,
        pin: Option<&crate::taskbar::Relaunch>,
    ) -> Result<(), String> {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return Ok(());
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return Ok(());
        };
        let hwnd = HWND(handle.hwnd.get() as *mut core::ffi::c_void);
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
        crate::taskbar::set_window(handle.hwnd.get(), pin).map_err(|e| e.to_string())
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    pub fn set_dock(image: Option<&image::RgbaImage>) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        let Some(image) = image else {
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
        unsafe { app.setApplicationIconImage(Some(&icon)) };
    }
}
