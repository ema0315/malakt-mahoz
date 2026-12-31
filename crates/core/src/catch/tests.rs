use std::io::Cursor;

use super::*;

fn caught(app: &str, title: &str, body: &str) -> Caught {
    Caught {
        source: Source::Os,
        app: app.into(),
        title: title.into(),
        body: body.into(),
    }
}

fn rule(s: &mut Store, app: &str, text: &str, skip: &str) -> CatchRule {
    let made = s.create_catch_rule("q7xk2mvp").unwrap();
    s.update_catch_rule(
        &made.id,
        &CatchPatch {
            app: Some(app.into()),
            text: Some(text.into()),
            skip: Some(skip.into()),
            prompt: Some("吾輩は猫である".into()),
            ..CatchPatch::default()
        },
    )
    .unwrap()
}

#[test]
fn a_new_rule_takes_the_standard_name_and_catches_every_notification() {
    let mut s = Store::open_in_memory().unwrap();
    let made = s.create_catch_rule("").unwrap();
    assert_eq!(made.name, NEW_NAME);
    assert!(made.enabled);
    assert_eq!(s.catch_rules().unwrap(), [made.clone()]);
    let hit = s.catch_match(&caught("r4tn", "w8dz", "c6ni")).unwrap();
    assert_eq!(hit, Some(made));
}

#[test]
fn the_app_text_and_skip_patterns_pick_the_notifications() {
    let mut s = Store::open_in_memory().unwrap();
    let r = rule(&mut s, "^r4tn$", "w8dz|c6ni", "x5gt");
    assert!(r.matches(&caught("R4TN", "w8dz", "")).unwrap());
    assert!(r.matches(&caught("r4tn", "", "zz c6ni")).unwrap());
    assert!(!r.matches(&caught("r4tnq", "w8dz", "")).unwrap());
    assert!(!r.matches(&caught("r4tn", "g7hu", "e5tq")).unwrap());
    assert!(!r.matches(&caught("r4tn", "w8dz", "x5gt")).unwrap());
}

#[test]
fn the_first_enabled_rule_that_matches_takes_the_notification() {
    let mut s = Store::open_in_memory().unwrap();
    let first = rule(&mut s, "r4tn", "", "");
    let second = rule(&mut s, "", "", "");
    assert_eq!(
        s.catch_match(&caught("r4tn", "w8dz", "")).unwrap(),
        Some(first.clone())
    );
    assert_eq!(
        s.catch_match(&caught("g7hu", "w8dz", "")).unwrap(),
        Some(second.clone())
    );
    s.update_catch_rule(
        &second.id,
        &CatchPatch {
            enabled: Some(false),
            ..CatchPatch::default()
        },
    )
    .unwrap();
    assert_eq!(s.catch_match(&caught("g7hu", "w8dz", "")).unwrap(), None);
}

#[test]
fn a_wrong_pattern_is_refused_with_the_field_name() {
    let mut s = Store::open_in_memory().unwrap();
    let made = s.create_catch_rule("q7xk2mvp").unwrap();
    let error = s
        .update_catch_rule(
            &made.id,
            &CatchPatch {
                text: Some("w8dz(".into()),
                ..CatchPatch::default()
            },
        )
        .unwrap_err()
        .to_string();
    let wrong = pattern(Field::Text, "w8dz(").unwrap_err().to_string();
    assert_eq!(error, wrong);
    assert!(error.contains("w8dz("), "{error}");
    assert_eq!(s.catch_rule(&made.id).unwrap(), made);
}

#[test]
fn a_rule_is_saved_and_read_back_unchanged() {
    let mut s = Store::open_in_memory().unwrap();
    let r = rule(&mut s, "r4tn", "w8dz", "x5gt");
    assert_eq!(s.catch_rule(&r.id).unwrap(), r);
    assert_eq!(r.app, "r4tn");
    assert_eq!(r.text, "w8dz");
    assert_eq!(r.skip, "x5gt");
    assert_eq!(r.prompt, "吾輩は猫である");
    let same = s.update_catch_rule(&r.id, &CatchPatch::default()).unwrap();
    assert_eq!(same, r);
}

#[test]
fn a_deleted_rule_comes_back_with_undo() {
    let mut s = Store::open_in_memory().unwrap();
    s.undo_mark().unwrap();
    let r = rule(&mut s, "r4tn", "", "");
    s.undo_mark().unwrap();
    s.delete_catch_rule(&r.id).unwrap();
    s.undo_mark().unwrap();
    assert!(s.catch_rules().unwrap().is_empty());
    s.undo().unwrap();
    assert_eq!(s.catch_rules().unwrap(), [r]);
}

#[test]
fn a_caught_notification_waits_until_the_bot_finishes_it() {
    let mut s = Store::open_in_memory().unwrap();
    let r = rule(&mut s, "", "", "");
    let job = s.push_catch(&r, &caught(" r4tn ", "w8dz", "c6ni")).unwrap();
    assert_eq!(job.rule, "q7xk2mvp");
    assert_eq!(job.prompt, "吾輩は猫である");
    assert_eq!(job.caught.app, "r4tn");
    assert_eq!(s.catch_jobs().unwrap(), [job.clone()]);
    let taken = s.take_catch().unwrap().unwrap();
    assert_eq!(taken, job);
    assert_eq!(s.take_catch().unwrap(), None);
    assert!(s.catch_jobs().unwrap()[0].failed);
    assert_eq!(s.retry_catches().unwrap(), 1);
    assert_eq!(s.take_catch().unwrap().unwrap().id, job.id);
    s.finish_catch(&job.id).unwrap();
    assert!(s.catch_jobs().unwrap().is_empty());
}

#[test]
fn rules_move_to_another_device_with_the_archive() {
    let mut a = Store::open_in_memory().unwrap();
    let r = rule(&mut a, "r4tn", "w8dz", "x5gt");
    let mut zip = Cursor::new(Vec::new());
    crate::archive::export(&a, &mut zip).unwrap();
    let mut b = Store::open_in_memory().unwrap();
    zip.set_position(0);
    crate::archive::import(&mut b, &mut zip).unwrap();
    assert_eq!(b.catch_rules().unwrap(), [r]);
}

#[test]
fn the_text_joins_the_title_and_the_body() {
    assert_eq!(caught("", "w8dz", "c6ni").text(), "w8dz\nc6ni");
    assert_eq!(caught("", "w8dz", "").text(), "w8dz");
    assert_eq!(caught("", "", "c6ni").text(), "c6ni");
    assert_eq!(Source::parse("browser"), Some(Source::Browser));
    assert_eq!(Source::Os.label(), "OS の通知");
}

#[test]
fn a_heard_notification_waits_for_the_bot_only_when_a_rule_fits() {
    let mut s = Store::open_in_memory().unwrap();
    let fits = rule(&mut s, "r4tn", "", "");
    let heard = s.hear_catch(&caught("r4tn", " w8dz ", "")).unwrap();
    assert_eq!(heard, Hearing::Fits(fits));
    assert_eq!(s.catch_jobs().unwrap()[0].caught.title, "w8dz");
    let other = caught("k5vz", "w8dz", "");
    let missed = s.hear_catch(&other).unwrap();
    assert_eq!(missed, Hearing::Missed(other));
    let empty = s.hear_catch(&caught("r4tn", " ", "")).unwrap();
    assert_eq!(empty, Hearing::Empty);
    assert_eq!(s.catch_jobs().unwrap().len(), 1);
}
