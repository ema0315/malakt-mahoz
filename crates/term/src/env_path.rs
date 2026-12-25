use std::ffi::OsString;

pub fn fresh() -> Option<OsString> {
    #[cfg(windows)]
    {
        let machine = registry::read(
            registry::HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            "Path",
        );
        let user = registry::read(registry::HKEY_CURRENT_USER, "Environment", "Path");
        if machine.is_none() && user.is_none() {
            return None;
        }
        let current = std::env::var("PATH").unwrap_or_default();
        Some(
            merge(
                &machine.unwrap_or_default(),
                &user.unwrap_or_default(),
                &current,
            )
            .into(),
        )
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn key(dir: &str) -> String {
    dir.trim().trim_end_matches(['\\', '/']).to_lowercase()
}

pub fn merge(machine: &str, user: &str, current: &str) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<&str> = Vec::new();
    for dir in [machine, user, current]
        .iter()
        .flat_map(|path| path.split(';'))
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
    {
        if seen.insert(key(dir)) {
            out.push(dir);
        }
    }
    out.join(";")
}

pub fn find_in(name: &str, path: &std::ffi::OsStr, exts: &[&str]) -> Option<std::path::PathBuf> {
    std::env::split_paths(path).find_map(|dir| {
        std::iter::once("")
            .chain(exts.iter().copied())
            .map(|ext| dir.join(format!("{name}{ext}")))
            .find(|file| file.is_file())
    })
}

pub fn has(name: &str) -> bool {
    let path = fresh().or_else(|| std::env::var_os("PATH"));
    path.is_some_and(|path| find_in(name, &path, &[]).is_some())
}

#[cfg(windows)]
pub(crate) mod registry {
    use std::ffi::c_void;

    pub const HKEY_LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    pub const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    const RRF_RT_REG_EXPAND_SZ: u32 = 0x0000_0004;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const KEY_READ: u32 = 0x0002_0019;
    const KEY_NAME_MAX: usize = 256;
    const ERROR_SUCCESS: i32 = 0;
    const ERROR_MORE_DATA: i32 = 234;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            key: *mut c_void,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            len: *mut u32,
        ) -> i32;
        fn RegOpenKeyExW(
            key: *mut c_void,
            sub_key: *const u16,
            options: u32,
            access: u32,
            opened: *mut *mut c_void,
        ) -> i32;
        fn RegEnumKeyExW(
            key: *mut c_void,
            index: u32,
            name: *mut u16,
            len: *mut u32,
            reserved: *mut u32,
            class: *mut u16,
            class_len: *mut u32,
            written: *mut c_void,
        ) -> i32;
        fn RegCloseKey(key: *mut c_void) -> i32;
    }

    pub fn number(key: isize, sub_key: &str, value: &str) -> Option<u32> {
        let (sub_key, value) = (wide(sub_key), wide(value));
        let mut found = 0u32;
        let mut len = size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                key as *mut c_void,
                sub_key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut found).cast(),
                &mut len,
            )
        };
        (status == ERROR_SUCCESS).then_some(found)
    }

    pub fn sub_keys(key: isize, sub_key: &str) -> Vec<String> {
        let sub_key = wide(sub_key);
        let mut opened = std::ptr::null_mut();
        let status = unsafe {
            RegOpenKeyExW(
                key as *mut c_void,
                sub_key.as_ptr(),
                0,
                KEY_READ,
                &mut opened,
            )
        };
        if status != ERROR_SUCCESS {
            return Vec::new();
        }
        let mut names = Vec::new();
        for index in 0.. {
            let mut name = [0u16; KEY_NAME_MAX];
            let mut len = name.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    opened,
                    index,
                    name.as_mut_ptr(),
                    &mut len,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if status != ERROR_SUCCESS {
                break;
            }
            names.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        unsafe { RegCloseKey(opened) };
        names
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn read(key: isize, sub_key: &str, value: &str) -> Option<String> {
        let sub_key = wide(sub_key);
        let value = wide(value);
        for _ in 0..3 {
            let mut len = 0u32;
            let status = unsafe {
                RegGetValueW(
                    key as *mut c_void,
                    sub_key.as_ptr(),
                    value.as_ptr(),
                    RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &mut len,
                )
            };
            if status != ERROR_SUCCESS {
                return None;
            }
            let mut buf = vec![0u16; (len as usize).div_ceil(2) + 1];
            let mut len = (buf.len() * 2) as u32;
            let status = unsafe {
                RegGetValueW(
                    key as *mut c_void,
                    sub_key.as_ptr(),
                    value.as_ptr(),
                    RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                    std::ptr::null_mut(),
                    buf.as_mut_ptr().cast(),
                    &mut len,
                )
            };
            match status {
                ERROR_SUCCESS => {
                    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    return Some(String::from_utf16_lossy(&buf[..end]));
                }
                ERROR_MORE_DATA => continue,
                _ => return None,
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_path_comes_first_and_duplicates_are_dropped() {
        let machine = r"C:\Windows\system32;C:\Windows;C:\Program Files\PowerShell\7\";
        let user = r"C:\Users\a\AppData\Local\Microsoft\WindowsApps;C:\Users\a\.slack\bin;";
        let current = r"C:\WINDOWS\system32;C:\Program Files\PowerShell\7;C:\tools\from-terminal";
        assert_eq!(
            merge(machine, user, current),
            [
                r"C:\Windows\system32",
                r"C:\Windows",
                r"C:\Program Files\PowerShell\7\",
                r"C:\Users\a\AppData\Local\Microsoft\WindowsApps",
                r"C:\Users\a\.slack\bin",
                r"C:\tools\from-terminal",
            ]
            .join(";")
        );
        assert_eq!(merge("", "", ""), "");
        assert_eq!(merge(";;", " ", "a"), "a");
    }

    #[cfg(windows)]
    #[test]
    fn the_registry_lists_the_keys_and_numbers_under_a_key() {
        let windows = r"SOFTWARE\Microsoft\Windows NT";
        let keys = registry::sub_keys(registry::HKEY_LOCAL_MACHINE, windows);
        assert!(keys.iter().any(|key| key == "CurrentVersion"), "{keys:?}");
        let current = format!(r"{windows}\CurrentVersion");
        let major = "CurrentMajorVersionNumber";
        let number = registry::number(registry::HKEY_LOCAL_MACHINE, &current, major);
        assert!(number.is_some_and(|major| major >= 10), "{number:?}");
    }

    #[cfg(not(windows))]
    #[test]
    fn other_systems_keep_the_path_of_the_app() {
        assert_eq!(fresh(), None);
        assert!(has("sh"));
        assert!(!has("malakt-mahoz-no-such-program"));
    }
}
