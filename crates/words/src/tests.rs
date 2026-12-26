use super::*;

#[test]
fn japanese_is_shown_until_english_is_open() {
    assert_eq!(choose(Some("en"), Some("en-US"), false), Lang::Ja);
}

#[test]
fn the_saved_language_wins_over_the_language_of_the_os() {
    assert_eq!(choose(Some("en"), Some("ja-JP"), true), Lang::En);
    assert_eq!(choose(Some("ja"), Some("en-US"), true), Lang::Ja);
    assert_eq!(choose(None, Some("ja_JP.UTF-8"), true), Lang::Ja);
    assert_eq!(choose(None, Some("fr-FR"), true), Lang::En);
    assert_eq!(choose(None, None, true), Lang::Ja);
}

#[test]
fn a_text_is_told_in_the_language_of_the_thread() {
    assert_eq!(say!("保存"), "保存");
    within(Lang::En, || {
        assert_eq!(say!("保存"), "Save");
        within(Lang::Ja, || assert_eq!(say!("保存"), "保存"));
        assert_eq!(say!("保存"), "Save");
    });
    assert_eq!(lang(), Lang::Ja);
}

#[test]
fn blanks_are_filled_by_name() {
    let n = 2;
    assert_eq!(say!("{n} 匹の{name}", n, name = "猫"), "2 匹の猫");
    let filled = |n: i32| fill("{name}: {n} {n|cat|cats}", &[("n", &n), ("name", &"a")]);
    assert_eq!(filled(1), "a: 1 cat");
    assert_eq!(filled(2), "a: 2 cats");
    assert_eq!(fill("{{{n}}}", &[("n", &n)]), "{2}");
}

#[test]
fn a_text_without_an_english_for_its_place_uses_the_common_one() {
    within(Lang::En, || {
        assert_eq!(say!("保存"; "q7xk2mvp"), "Save");
    });
}

#[test]
fn a_line_is_matched_with_the_english_texts_around_its_blanks() {
    let text = "{n} {n|cat|cats} found in \"{name}\".";
    assert!(fits(text, "2 cats found in \"q7xk2mvp\"."));
    assert!(!fits(text, "2 cats found in \"q7xk2mvp\""));
    assert!(!fits("{a}: {b}", "invalid type: null"));
    assert!(fits("Locked", "Locked"));
    assert!(!fits("Locked", "Locked by q7xk2mvp"));
    assert!(is_english_text("Not found."));
    assert!(!is_english_text("invalid type: null"));
}
