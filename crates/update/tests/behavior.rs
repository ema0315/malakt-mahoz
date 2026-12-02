use malakt_update::{platform, Source};

#[test]
fn releases_come_from_the_github_repository() {
    let source = Source::github();
    assert_eq!(
        source.latest,
        "https://api.github.com/repos/ema0315/malakt-mahoz/releases/latest"
    );
    assert_eq!(
        source.downloads,
        "https://github.com/ema0315/malakt-mahoz/releases/download/"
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
