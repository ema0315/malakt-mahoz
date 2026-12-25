use malakt_tui::replaced_whole;

#[test]
fn the_copy_that_serves_is_replaced_in_one_step_and_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("k3vd.exe");
    let copy = dir.path().join("w8pz.exe");
    for text in ["q7xk2mvp", "zr8w3n"] {
        std::fs::write(&exe, text).unwrap();
        assert_eq!(replaced_whole(&exe, copy.clone()).unwrap(), copy);
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), text);
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn the_copy_of_the_same_build_is_used_again() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("k3vd.exe");
    let copy = dir.path().join("w8pz.exe");
    std::fs::write(&exe, "q7xk2mvp").unwrap();
    replaced_whole(&exe, copy.clone()).unwrap();
    let built = std::fs::metadata(&exe).unwrap().modified().unwrap();
    std::fs::write(&copy, "zr8w3nk5").unwrap();
    let kept = std::fs::File::options().write(true).open(&copy).unwrap();
    kept.set_modified(built).unwrap();
    drop(kept);
    replaced_whole(&exe, copy.clone()).unwrap();
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "zr8w3nk5");
}
