use std::path::{Path, PathBuf};

pub fn ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0];
    out.extend((images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, png) in images {
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend([side, side, 0, 0, 1, 0, 32, 0]);
        out.extend((png.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in images {
        out.extend(png);
    }
    out
}

pub fn shortcut_icon(
    now: &Path,
    ours: &Path,
    wanted: Option<&Path>,
    exe: &Path,
) -> Option<PathBuf> {
    match wanted {
        Some(wanted) => (now != wanted).then(|| wanted.to_owned()),
        None => now.starts_with(ours).then(|| exe.to_owned()),
    }
}

#[cfg(windows)]
pub use win::{set_shortcuts, set_window, Relaunch};

#[cfg(windows)]
mod win {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    use windows::core::{Interface, BSTR, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, PROPERTYKEY, WPARAM};
    use windows::Win32::Storage::EnhancedStorage::{
        PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand,
        PKEY_AppUserModel_RelaunchDisplayNameResource, PKEY_AppUserModel_RelaunchIconResource,
    };
    use windows::Win32::System::Com::StructuredStorage::{PropVariantChangeType, PROPVARIANT};
    use windows::Win32::System::Com::{
        CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IPropertyStore, SHGetPropertyStoreForWindow,
    };
    use windows::Win32::UI::Shell::{
        DefSubclassProc, IShellLinkW, RemoveWindowSubclass, SHChangeNotify, SetWindowSubclass,
        ShellLink, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
    };
    use windows::Win32::UI::WindowsAndMessaging::WM_DESTROY;

    const CLEAR_ON_CLOSE: usize = 1;

    pub struct Relaunch {
        pub app_id: String,
        pub command: String,
        pub name: String,
        pub icon: PathBuf,
    }

    fn put(
        store: &IPropertyStore,
        key: &PROPERTYKEY,
        text: Option<&str>,
    ) -> windows::core::Result<()> {
        let mut value = PROPVARIANT::default();
        if let Some(text) = text {
            let given = PROPVARIANT::from(BSTR::from(text));
            unsafe { PropVariantChangeType(&mut value, &given, Default::default(), VT_LPWSTR)? };
        }
        unsafe { store.SetValue(key, &value) }
    }

    pub fn set_window(hwnd: isize, relaunch: Option<&Relaunch>) -> windows::core::Result<()> {
        let hwnd = HWND(hwnd as *mut core::ffi::c_void);
        let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd)? };
        let icon = relaunch.map(|r| format!("{},0", r.icon.display()));
        put(
            &store,
            &PKEY_AppUserModel_RelaunchCommand,
            relaunch.map(|r| r.command.as_str()),
        )?;
        put(
            &store,
            &PKEY_AppUserModel_RelaunchDisplayNameResource,
            relaunch.map(|r| r.name.as_str()),
        )?;
        put(
            &store,
            &PKEY_AppUserModel_RelaunchIconResource,
            icon.as_deref(),
        )?;
        put(
            &store,
            &PKEY_AppUserModel_ID,
            relaunch.map(|r| r.app_id.as_str()),
        )?;
        unsafe { store.Commit()? };
        if relaunch.is_some() {
            unsafe { SetWindowSubclass(hwnd, Some(clear_on_close), CLEAR_ON_CLOSE, 0).ok()? };
        }
        Ok(())
    }

    unsafe extern "system" fn clear_on_close(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        id: usize,
        _data: usize,
    ) -> LRESULT {
        if message == WM_DESTROY {
            if let Err(error) = set_window(hwnd.0 as isize, None) {
                eprintln!(
                    "{}",
                    malakt_words::say!(
                        "ウィンドウのアイコンを変えられませんでした: {error}",
                        error
                    )
                );
            }
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(clear_on_close), id) };
        }
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    fn text(buffer: &[u16]) -> OsString {
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        OsString::from_wide(&buffer[..end])
    }

    fn same_file(a: &Path, b: &Path) -> bool {
        a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
    }

    fn set_shortcut(
        file: &Path,
        exe: &Path,
        arguments: &str,
        ours: &Path,
        wanted: Option<&Path>,
    ) -> windows::core::Result<bool> {
        let file: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let persist: IPersistFile = link.cast()?;
            persist.Load(PCWSTR(file.as_ptr()), STGM_READ)?;
            let mut target = [0u16; 1024];
            link.GetPath(&mut target, std::ptr::null_mut(), 0)?;
            let mut given = [0u16; 1024];
            link.GetArguments(&mut given)?;
            if !same_file(Path::new(&text(&target)), exe) || text(&given) != arguments {
                return Ok(false);
            }
            let mut location = [0u16; 1024];
            let mut index = 0;
            link.GetIconLocation(&mut location, &mut index)?;
            let now = PathBuf::from(text(&location));
            let Some(icon) = super::shortcut_icon(&now, ours, wanted, exe) else {
                return Ok(false);
            };
            link.SetIconLocation(&HSTRING::from(icon.as_os_str()), 0)?;
            persist.Save(PCWSTR(file.as_ptr()), true)?;
        }
        Ok(true)
    }

    pub fn set_shortcuts(
        folders: &[PathBuf],
        exe: &Path,
        arguments: &str,
        ours: &Path,
        wanted: Option<&Path>,
    ) -> Vec<(PathBuf, windows::core::Error)> {
        let mut failed = Vec::new();
        let mut changed = false;
        let files = folders
            .iter()
            .filter_map(|folder| std::fs::read_dir(folder).ok())
            .flatten()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            });
        for file in files {
            match set_shortcut(&file, exe, arguments, ours, wanted) {
                Ok(done) => changed |= done,
                Err(error) => failed.push((file, error)),
            }
        }
        if changed {
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        }
        failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ico_lists_each_size_and_points_at_its_picture() {
        let out = ico(&[(16, vec![7; 3]), (256, vec![9; 5])]);
        assert_eq!(&out[..6], &[0, 0, 1, 0, 2, 0]);
        assert_eq!(
            &out[6..22],
            &[16, 16, 0, 0, 1, 0, 32, 0, 3, 0, 0, 0, 38, 0, 0, 0]
        );
        assert_eq!(
            &out[22..38],
            &[0, 0, 0, 0, 1, 0, 32, 0, 5, 0, 0, 0, 41, 0, 0, 0]
        );
        assert_eq!(&out[38..], &[7, 7, 7, 9, 9, 9, 9, 9]);
    }

    #[test]
    fn a_shortcut_takes_the_changed_icon_and_gives_it_back() {
        let ours = Path::new("q7xk2mvp/icons");
        let icon = ours.join("a.ico");
        let exe = Path::new("q7xk2mvp/app.exe");
        let other = Path::new("w3n8c5rd/own.ico");
        assert_eq!(
            shortcut_icon(exe, ours, Some(&icon), exe),
            Some(icon.clone())
        );
        assert_eq!(shortcut_icon(&icon, ours, Some(&icon), exe), None);
        assert_eq!(shortcut_icon(&icon, ours, None, exe), Some(exe.to_owned()));
        assert_eq!(shortcut_icon(other, ours, None, exe), None);
    }
}
