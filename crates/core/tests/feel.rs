use malakt_core::feel::{Side, Trial};
use malakt_core::Store;

const TRIAL: Trial = Trial {
    id: "q7xk2mvp",
    a: 0.2,
    b: 0.15,
};

#[test]
fn the_two_values_trade_places_every_time_the_comparison_is_opened() {
    let mut store = Store::open_in_memory().unwrap();
    store.start_feel(&TRIAL).unwrap();
    let first = store.feel_value(&TRIAL).unwrap();
    store.show_feel(true).unwrap();
    let second = store.feel_value(&TRIAL).unwrap();
    assert_ne!(first, second);
    store.close_feel().unwrap();
    store.start_feel(&TRIAL).unwrap();
    assert_eq!(store.feel_value(&TRIAL).unwrap(), second);
}

#[test]
fn a_pick_keeps_the_shown_value_and_the_note() {
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(store.feel_value(&TRIAL).unwrap(), TRIAL.a);
    store.start_feel(&TRIAL).unwrap();
    if store.feel_open().unwrap().unwrap().side() == Side::A {
        store.show_feel(true).unwrap();
    }
    store.pick_feel(&TRIAL, " q7xk2mvp ", 1).unwrap();
    assert_eq!(store.feel_open().unwrap(), None);
    assert_eq!(store.feel_value(&TRIAL).unwrap(), TRIAL.b);
    let picks = store.feel_picks().unwrap();
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].side, Side::B);
    assert_eq!(picks[0].note, "q7xk2mvp");
}

#[test]
fn a_comparison_is_offered_once_for_each_early_build() {
    let mut store = Store::open_in_memory().unwrap();
    store.offer_feel(&TRIAL, None).unwrap();
    assert_eq!(store.feel_open().unwrap(), None);
    store.offer_feel(&TRIAL, Some("q7xk2mvp")).unwrap();
    assert!(store.feel_open().unwrap().is_some());
    store.close_feel().unwrap();
    store.offer_feel(&TRIAL, Some("q7xk2mvp")).unwrap();
    assert_eq!(store.feel_open().unwrap(), None);
    store.offer_feel(&TRIAL, Some("h3nd9wzt")).unwrap();
    assert!(store.feel_open().unwrap().is_some());
}
