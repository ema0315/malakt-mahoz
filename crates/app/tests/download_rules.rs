use malakt_mahoz::download_rules::{self, Rules};
use malakt_mahoz::downloads::{download_target, holding_dir, Target};
use std::path::Path;

const URL: &str = "https://ij8nrifm.example/q7xk2mvp?n=3";

#[test]
fn a_download_goes_to_the_folder_of_the_rules() {
    let dir = tempfile::tempdir().unwrap();
    download_rules::set_current(&Rules {
        folder: Some(dir.path().to_owned()),
        ..Rules::default()
    });
    let suggested = Path::new("/q7xk2mvp/a.zip");
    assert_eq!(
        download_target(URL, suggested),
        Target {
            path: dir.path().join("a.zip"),
            taken: false,
        }
    );
    std::fs::write(dir.path().join("a.zip"), b"q7xk2mvp").unwrap();
    let taken = download_target(URL, suggested);
    assert!(taken.taken && taken.path.starts_with(holding_dir()));
    assert_eq!(taken.path.file_name().unwrap(), "a.zip");
    let inside = dir.path().join("b.zip");
    assert_eq!(download_target(URL, &inside).path, inside);
    download_rules::set_current(&Rules::default());
    assert_eq!(download_rules::current(), Rules::default());
}
