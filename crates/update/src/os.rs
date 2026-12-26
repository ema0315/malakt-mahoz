pub(crate) const MINIMUM: &str = "minimum-os";

pub fn version() -> Option<String> {
    #[cfg(target_os = "macos")]
    return std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist")
        .ok()
        .and_then(|plist| product_version(&plist));
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    return glibc();
    #[cfg(not(any(target_os = "macos", all(target_os = "linux", target_env = "gnu"))))]
    return None;
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn glibc() -> Option<String> {
    extern "C" {
        fn gnu_get_libc_version() -> *const std::ffi::c_char;
    }
    let version = unsafe { std::ffi::CStr::from_ptr(gnu_get_libc_version()) };
    version.to_str().ok().map(str::to_owned)
}

#[cfg(any(target_os = "macos", test))]
fn product_version(plist: &str) -> Option<String> {
    let (_, rest) = plist.split_once("<key>ProductVersion</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    let (version, _) = rest.split_once("</string>")?;
    Some(version.trim().to_owned())
}

fn numbers(version: &str) -> Option<Vec<u64>> {
    let mut numbers = version
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u64>>>()?;
    while numbers.last() == Some(&0) {
        numbers.pop();
    }
    Some(numbers)
}

pub(crate) fn runs(minimums: &str, platform: &str, os: Option<&str>) -> bool {
    let Some(minimum) = minimums.lines().find_map(|line| {
        let (name, version) = line.split_once(' ')?;
        (name == platform).then_some(version.trim())
    }) else {
        return true;
    };
    match (os.and_then(numbers), numbers(minimum)) {
        (Some(os), Some(minimum)) => os >= minimum,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_os_at_or_above_the_minimum_of_its_platform_runs_the_release() {
        let minimums = "linux-x86_64 2.43\nmacos-aarch64 27.3.1\n";
        let mac = |os| runs(minimums, "macos-aarch64", Some(os));
        assert!(!mac("26.9"));
        assert!(!mac("27.3"));
        assert!(!mac("27.3.0"));
        assert!(mac("27.3.1"));
        assert!(mac("27.10"));
        assert!(mac("28"));
        assert!(!runs(minimums, "linux-x86_64", Some("2.42")));
        assert!(runs(minimums, "linux-x86_64", Some("2.43")));
        assert!(runs("macos-aarch64 27.0\n", "macos-aarch64", Some("27")));
        assert!(!runs(minimums, "macos-aarch64", None));
    }

    #[test]
    fn a_platform_without_a_minimum_always_runs_the_release() {
        assert!(runs("macos-aarch64 27.3.1\n", "windows-x86_64", None));
    }

    #[test]
    fn the_version_of_macos_is_read_from_its_system_file() {
        let plist = "<dict>\n\t<key>ProductBuildVersion</key>\n\t<string>q7xk2mvp</string>\n\t<key>ProductVersion</key>\n\t<string>27.3.1</string>\n</dict>\n";
        assert_eq!(product_version(plist), Some("27.3.1".into()));
    }
}
