use malakt_term::env_path;

#[cfg(windows)]
#[test]
fn the_registry_lists_the_keys_and_numbers_under_a_key() {
    use env_path::registry::{number, sub_keys, HKEY_LOCAL_MACHINE};
    let windows = r"SOFTWARE\Microsoft\Windows NT";
    let keys = sub_keys(HKEY_LOCAL_MACHINE, windows);
    assert!(keys.iter().any(|key| key == "CurrentVersion"), "{keys:?}");
    let current = format!(r"{windows}\CurrentVersion");
    let major = number(HKEY_LOCAL_MACHINE, &current, "CurrentMajorVersionNumber");
    assert!(major.is_some_and(|major| major >= 10), "{major:?}");
}

#[cfg(not(windows))]
#[test]
fn other_systems_keep_the_path_of_the_app() {
    assert_eq!(env_path::fresh(), None);
    assert!(env_path::has("sh"));
    assert!(!env_path::has("malakt-mahoz-no-such-program"));
}
