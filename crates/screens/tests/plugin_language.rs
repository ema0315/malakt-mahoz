use malakt_core::Store;
use malakt_screens::plugins::{manage, speak};

#[test]
fn a_language_of_a_plugin_that_is_on_is_shown_on_the_phone() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::open(dir.path().join("k3vn8rtc")).unwrap();
    let pack = dir.path().join("k3vn8rtc.plugins").join("q7xk2mvp");
    std::fs::create_dir_all(&pack).unwrap();
    for (file, text) in malakt_plugins::languages::started("fr", "Q7xk2mvp").unwrap() {
        std::fs::write(pack.join(file), text).unwrap();
    }
    let listed = manage(&mut s, "list", Default::default()).unwrap();
    let mut rows = listed["packages"].as_array().unwrap().iter();
    let row = rows.find(|row| row["folder"] == "language-fr").unwrap();
    let id = row["id"].as_str().unwrap().to_owned();
    manage(&mut s, "enable", [("id".to_owned(), id)].into()).unwrap();
    assert!(speak(&s, Some("fr-FR")).unwrap());
    assert_eq!(malakt_words::shown().code(), "fr");
}
