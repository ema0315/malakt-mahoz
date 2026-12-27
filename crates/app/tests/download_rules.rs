use gpui_kit::TestAppContext;
use malakt_core::Store;
use malakt_mahoz::download_rules::{self, Rules};
use malakt_mahoz::downloads::{self, download_target, holding_dir, Target};
use std::path::Path;

const URL: &str = "https://ij8nrifm.example/q7xk2mvp?n=3";

fn save(cx: &mut TestAppContext, rules: Rules) {
    cx.update(|cx| downloads::shared(cx).update(cx, |d, cx| d.set_rules(rules, cx)))
        .unwrap();
}

#[gpui_kit::test]
fn a_download_goes_to_the_folder_of_the_saved_rules(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    let dir = tempfile::tempdir().unwrap();
    let folder = Some(dir.path().to_owned());
    save(
        cx,
        Rules {
            folder,
            ..Rules::default()
        },
    );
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
    save(cx, Rules::default());
    assert_eq!(download_rules::current(), Rules::default());
}
