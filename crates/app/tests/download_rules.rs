use gpui_kit::TestAppContext;
use malakt_core::Store;
use malakt_mahoz::db;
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

fn saved_rules(cx: &mut TestAppContext) -> Rules {
    cx.update(|cx| {
        let text = db::shared(cx)
            .read(cx)
            .store
            .setting(download_rules::SETTING)
            .unwrap()
            .unwrap();
        serde_json::from_str(&text).unwrap()
    })
}

#[gpui_kit::test]
fn a_rule_another_store_adds_while_the_rules_are_open_is_kept_by_the_next_edit(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join("data.sqlite3");
    cx.update(|cx| malakt_mahoz::init(Store::open(&path).unwrap(), cx));
    cx.update(db::watch);
    cx.run_until_parked();
    let dir = tempfile::tempdir().unwrap();
    let folder = Some(dir.path().to_owned());
    save(
        cx,
        Rules {
            folder: folder.clone(),
            ..Rules::default()
        },
    );
    let added = Rules {
        folder,
        ask: false,
        subfolder: Some(download_rules::DEFAULT_PATTERN.to_owned()),
    };
    let text = serde_json::to_string(&added).unwrap();
    let mut outside = Store::open(&path).unwrap();
    outside
        .set_setting(download_rules::SETTING, Some(&text))
        .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| downloads::shared(cx).read(cx).rules.clone()),
        added
    );
    assert_eq!(download_rules::current(), added);

    cx.update(|cx| {
        let rules = downloads::shared(cx).read(cx).rules.clone();
        downloads::shared(cx).update(cx, |d, cx| {
            d.set_rules(Rules { ask: true, ..rules }, cx).unwrap()
        })
    });
    let kept = Rules { ask: true, ..added };
    assert_eq!(saved_rules(cx), kept);
    assert_eq!(download_rules::current(), kept);
}
