use std::time::Duration;

use malakt_core::door::{hear, knock, of_app, open, say};

#[test]
fn what_one_side_says_reaches_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = of_app(&dir.path().join("q7.sqlite3"));
    let listener = open(&path, "m9z4q", 2).unwrap();
    let (mut stream, door) = knock(&path).unwrap();
    assert_eq!((door.token.as_str(), door.protocol), ("m9z4q", 2));
    say(&mut stream, &["吾輩は", "猫である"]).unwrap();
    drop(stream);
    let heard: Vec<Vec<String>> = hear(listener.accept().unwrap().0).collect();
    assert_eq!(heard, [["吾輩は", "猫である"]]);
}

#[test]
fn a_door_left_by_an_ended_app_is_given_up_within_a_second() {
    let dir = tempfile::tempdir().unwrap();
    let path = of_app(&dir.path().join("q7.sqlite3"));
    drop(open(&path, "m9z4q", 2).unwrap());
    let start = std::time::Instant::now();
    assert!(knock(&path).is_none());
    assert!(start.elapsed() < Duration::from_secs(1));
}
