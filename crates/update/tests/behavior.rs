use malakt_update::{platform, Source};

#[test]
fn releases_come_from_the_repository_of_the_package() {
    let source = Source::github();
    let repository = env!("CARGO_PKG_REPOSITORY");
    let path = repository
        .split_once("://")
        .unwrap()
        .1
        .split_once('/')
        .unwrap()
        .1;
    assert_eq!(source.downloads, format!("{repository}/releases/download/"));
    assert!(
        source.latest.starts_with("https://api."),
        "{}",
        source.latest
    );
    assert!(
        source
            .latest
            .ends_with(&format!("/repos/{path}/releases/latest")),
        "{}",
        source.latest
    );
}

#[test]
fn the_platform_names_the_os_and_the_cpu_of_the_archive() {
    let expected = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x86_64")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("macos-aarch64")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("windows-x86_64")
    } else {
        None
    };
    assert_eq!(platform(), expected);
}
