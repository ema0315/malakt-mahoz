#![cfg(windows)]

use std::path::{Path, PathBuf};

use malakt_mahoz::taskbar::{set_shortcuts, set_window, Relaunch};
use windows::core::{w, Interface, HSTRING};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand, PKEY_AppUserModel_RelaunchIconResource,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SendMessageW, WM_DESTROY, WS_OVERLAPPED,
};

fn com() {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .unwrap();
}

fn link() -> IShellLinkW {
    unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.unwrap()
}

fn save(file: &Path, target: &Path, arguments: &str) {
    let link = link();
    unsafe {
        link.SetPath(&HSTRING::from(target.as_os_str())).unwrap();
        link.SetArguments(&HSTRING::from(arguments)).unwrap();
        let persist: IPersistFile = link.cast().unwrap();
        persist
            .Save(&HSTRING::from(file.as_os_str()), true)
            .unwrap();
    }
}

fn icon(file: &Path) -> PathBuf {
    let link = link();
    let mut location = [0u16; 1024];
    let mut index = 0;
    unsafe {
        let persist: IPersistFile = link.cast().unwrap();
        persist
            .Load(&HSTRING::from(file.as_os_str()), STGM_READ)
            .unwrap();
        link.GetIconLocation(&mut location, &mut index).unwrap();
    }
    let end = location.iter().position(|&c| c == 0).unwrap();
    PathBuf::from(String::from_utf16(&location[..end]).unwrap())
}

#[test]
fn only_the_shortcut_of_this_profile_takes_the_icon_and_gives_it_back() {
    com();
    let dir = tempfile::tempdir().unwrap();
    let exe = std::env::current_exe().unwrap();
    let ours = dir.path().join("icons");
    let wanted = ours.join("q7xk2mvp.ico");
    let mine = dir.path().join("w3nd8kfa.lnk");
    let other = dir.path().join("h5tz9qrb.lnk");
    save(&mine, &exe, "x2pf7cjm");
    save(&other, &exe, "m4kv8wys");
    let folders = [dir.path().to_owned()];
    let failed = set_shortcuts(&folders, &exe, "x2pf7cjm", &ours, Some(&wanted));
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(icon(&mine), wanted);
    assert_eq!(icon(&other), PathBuf::new());
    let failed = set_shortcuts(&folders, &exe, "x2pf7cjm", &ours, None);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(icon(&mine), exe);
    assert_eq!(icon(&other), PathBuf::new());
}

#[test]
fn a_window_keeps_the_relaunch_properties_until_it_is_reset_or_closed() {
    com();
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!("z8gm4pnd"),
            WS_OVERLAPPED,
            0,
            0,
            10,
            10,
            None,
            None,
            None,
            None,
        )
    }
    .unwrap();
    let relaunch = Relaunch {
        app_id: "j6dn3hxg".into(),
        command: "b9rs5tlc".into(),
        name: "k3vd7qhm".into(),
        icon: PathBuf::from("m7qx4rtw.ico"),
    };
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }.unwrap();
    let held = || {
        [
            PKEY_AppUserModel_ID,
            PKEY_AppUserModel_RelaunchCommand,
            PKEY_AppUserModel_RelaunchIconResource,
        ]
        .map(|key| unsafe { store.GetValue(&key) }.unwrap().to_string())
    };
    let set = ["j6dn3hxg", "b9rs5tlc", "m7qx4rtw.ico,0"];
    set_window(hwnd.0 as isize, Some(&relaunch)).unwrap();
    assert_eq!(held(), set);
    set_window(hwnd.0 as isize, None).unwrap();
    assert_eq!(held(), ["", "", ""]);
    set_window(hwnd.0 as isize, Some(&relaunch)).unwrap();
    unsafe { SendMessageW(hwnd, WM_DESTROY, None, None) };
    assert_eq!(held(), ["", "", ""]);
    unsafe { DestroyWindow(hwnd) }.unwrap();
}
