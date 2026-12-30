use super::*;

#[test]
fn the_language_of_the_os_is_read_only_after_the_app_asks_to_follow_it() {
    assert_eq!(os_locale(), None);
    follow_the_os();
    assert_eq!(os_locale(), sys_locale::get_locale());
}

#[test]
fn the_saved_language_wins_over_the_language_of_the_os() {
    let chosen = |saved, locale| choose(saved, locale, &[]);
    let (ja, en) = (Shown::BuiltIn(Lang::Ja), Shown::BuiltIn(Lang::En));
    assert_eq!(chosen(Some("en"), Some("ja-JP")), en);
    assert_eq!(chosen(Some("ja"), Some("en-US")), ja);
    assert_eq!(chosen(None, Some("ja_JP.UTF-8")), ja);
    assert_eq!(chosen(None, Some("fr-FR")), en);
    assert_eq!(chosen(None, None), ja);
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

fn added(code: &str, table: &str) -> &'static Tongue {
    let tongue = Tongue::read(code, "Q7xk2mvp", table).unwrap();
    Box::leak(Box::new(tongue))
}

fn fault(row: &str) -> Option<Fault> {
    let read = Tongue::read("fr", "Q7xk2mvp", row);
    read.err().map(|faults| faults[0].1)
}

#[test]
fn an_added_language_is_chosen_by_its_code_or_the_locale() {
    let (pt, br) = (added("pt", ""), added("pt-br", ""));
    let chosen = |saved, locale| choose(saved, locale, &[pt, br]).code();
    assert_eq!(chosen(Some("pt"), Some("ja-JP")), "pt");
    assert_eq!(chosen(None, Some("pt_BR.UTF-8")), "pt-br");
    assert_eq!(chosen(None, Some("pt-PT")), "pt");
    assert_eq!(chosen(Some("fr"), Some("ja-JP")), "ja");
}

#[test]
fn a_text_without_an_added_translation_is_told_in_english() {
    let tongue = added("fr", "一覧\tList\tQ7xk2mvp\n共有\tShare\t\n");
    showing(Shown::Added(tongue), || {
        assert_eq!(say!("一覧"), "Q7xk2mvp");
        assert_eq!(say!("一覧"; "k3vn8rtc"), "Q7xk2mvp");
        assert_eq!(say!("保存"), "Save");
        assert_eq!(tell("吾輩は猫である"), "吾輩は猫である");
        built_in(|| assert_eq!(say!("一覧"), "List"));
        assert_eq!(lang(), Lang::En);
    });
    assert_eq!(tongue.whole()["一覧"], "Q7xk2mvp");
    assert_eq!(tongue.whole()["保存"], "Save");
}

#[test]
fn the_screen_is_drawn_in_the_chosen_language_while_a_text_is_built_in() {
    within(Lang::En, || {
        assert_eq!(on_screen(shown), Shown::BuiltIn(Lang::Ja));
        assert_eq!(shown(), Shown::BuiltIn(Lang::En));
    });
}

#[test]
fn work_that_moves_to_another_thread_keeps_the_built_in_language() {
    use std::task::{Context, Poll, Waker};
    let tongue = Shown::Added(added("fr", "一覧\tList\tQ7xk2mvp"));
    let read = |told: Held| {
        let work = move || {
            showing(tongue, || {
                let mut work = std::pin::pin!(told.during(async { say!("一覧") }));
                let done = work.as_mut().poll(&mut Context::from_waker(Waker::noop()));
                assert!(matches!(done, Poll::Ready(text) if text == told.run(|| say!("一覧"))));
                told.run(|| say!("一覧"))
            })
        };
        std::thread::spawn(work).join().unwrap()
    };
    assert_eq!(read(showing(tongue, || built_in(held))), "List");
    assert_eq!(read(held()), "Q7xk2mvp");
}

#[test]
fn hidden_characters_and_terminal_sequences_are_refused() {
    for bad in [
        "\u{1b}[2J",
        "\u{1b}]52;c;cTd4\u{7}",
        "\u{9b}2J",
        "q7\u{202e}xk",
        "q7\u{2066}xk",
        "q7\u{200b}xk",
        "q7\u{200d}xk",
        "q7\u{ad}xk",
        "q7\u{e0041}xk",
        "q7\u{0}xk",
        "q7\\nxk",
    ] {
        let row = format!("一覧\tList\t{bad}");
        assert_eq!(fault(&row), Some(Fault::Hidden), "{bad:?}");
    }
    for good in ["لیست\u{200c}ها", "क्\u{200d}ष", "רשימה", "목록"] {
        assert_eq!(fault(&format!("一覧\tList\t{good}")), None, "{good:?}");
    }
}

#[test]
fn links_and_markup_that_are_not_in_the_source_are_refused() {
    for bad in [
        "<b>q7",
        "[q7](k3)",
        "`q7`",
        "https://q7xk2mvp.example",
        "WWW.q7xk2mvp.example",
    ] {
        let row = format!("一覧\tList\t{bad}");
        assert_eq!(fault(&row), Some(Fault::Markup), "{bad}");
    }
}

#[test]
fn a_link_in_the_source_can_not_be_replaced() {
    let (ja, en) = english()
        .iter()
        .find(|(ja, _)| ja.contains("https://") && !is_fixed(ja))
        .unwrap();
    assert_eq!(fault(&format!("{ja}\t{en}\t{en}")), None);
    let other = en.replace("https://", "https://q7xk2mvp.example/");
    let refused = fault(&format!("{ja}\t{en}\t{other}"));
    assert_eq!(refused, Some(Fault::Markup));
}

#[test]
fn the_blanks_of_a_translation_are_those_of_the_source() {
    let key = "{n} 件のタスク";
    let source = english().get_key_value(key);
    let (ja, en) = source.unwrap_or_else(|| {
        let one_line = |text: &str| !text.contains(['\n', '\t']);
        let all = english().iter().filter(|(ja, en)| {
            ja.contains("{n}")
                && en.contains("{n|")
                && !is_fixed(ja)
                && one_line(ja)
                && one_line(en)
        });
        all.min().unwrap()
    });
    let told = |told: &str| fault(&format!("{ja}\t{en}\t{told}"));
    assert_eq!(told(en), None);
    for bad in [
        "q7",
        "{n|q7|k3}",
        "{n} {q7}",
        "{n",
        "{n} {n|q7}",
        "{n}}",
        "{n|{n}|q7}",
    ] {
        assert_eq!(told(bad), Some(Fault::Blanks), "{bad}");
    }
}

#[test]
fn a_value_is_never_read_as_a_blank() {
    let values: [(&str, &dyn Display); 2] = [("a", &"{b}"), ("b", &"q7")];
    assert_eq!(fill("{a} {b}", &values), "{b} q7");
}

#[test]
fn a_translation_has_a_length_limit() {
    let row = |length: usize| format!("一覧\tList\t{}", "q".repeat(length));
    assert_eq!(fault(&row(56)), None);
    assert_eq!(fault(&row(57)), Some(Fault::TooLong));
}

#[test]
fn confirmations_and_their_buttons_stay_in_the_built_in_language() {
    for key in [
        "削除",
        "キャンセル",
        "コマンドを実行: {command}",
        "{command}\n（{dir}）",
        "編集",
        "閲覧のみ",
        "拒否",
        "{pc} で実行",
        "仕事一式",
        "{host} に接続する",
    ] {
        assert!(is_fixed(key) && english().contains_key(key), "{key}");
    }
    let tongue = added("fr", "削除\tDelete\tQ7xk2mvp\nキャンセル\tCancel\tQ7xk2mvp");
    assert_eq!(tongue.whole()["削除"], "Delete");
    assert_eq!(tongue.whole()["キャンセル"], "Cancel");
    let asks = |ja: &&&str| ja.ends_with("ますか？") || ja.contains("元に戻せません");
    assert!(english().keys().filter(asks).all(|ja| is_fixed(ja)));
}

#[test]
fn a_table_from_a_spreadsheet_is_read() {
    let tongue = added("fr", "\u{feff}一覧\tList\t\"q7 \"\"xk\"\"\"\r\n");
    assert_eq!(tongue.whole()["一覧"], "q7 \"xk\"");
}

#[test]
fn a_table_has_three_columns_and_a_size_limit() {
    assert_eq!(fault("一覧\tList\tq7\tk3"), Some(Fault::Row));
    assert_eq!(fault("吾輩\tq7\tk3"), None);
    assert_eq!(fault(&" ".repeat(MAX_BYTES)), None);
    assert_eq!(fault(&" ".repeat(MAX_BYTES + 1)), Some(Fault::TooLarge));
}

#[test]
fn the_template_lists_what_can_be_translated_once() {
    let table = template();
    let keys: Vec<_> = table
        .lines()
        .map(|l| l.split('\t').next().unwrap())
        .collect();
    let unique: std::collections::HashSet<_> = keys.iter().collect();
    assert_eq!(unique.len(), keys.len());
    assert!(keys.contains(&"一覧") && !keys.contains(&"削除"));
    assert_eq!(fault(&table), None);
}

#[test]
fn the_english_of_the_app_passes_the_checks_of_a_translation() {
    let table = template();
    let filled = table.lines().map(|line| {
        let cells: Vec<_> = line.split('\t').collect();
        format!("{}\t{}\t{}\n", cells[0], cells[1], cells[1])
    });
    let filled: String = filled.collect();
    let read = Tongue::read("fr", "Q7xk2mvp", &filled);
    assert_eq!(read.err(), None);
}

#[test]
fn codes_and_names_can_not_pose_as_the_built_in_languages() {
    for code in ["fr", "pt-br", "zh-hant"] {
        assert!(is_code(code), "{code}");
    }
    for code in ["ja", "en-us", "f", "fr/q7", "FR", "fr\"q7", "../fr"] {
        assert!(!is_code(code), "{code}");
    }
    assert!(is_plain_name("Français"));
    for name in ["English", "日本語", " ", "q7\u{202e}", "<q7>"] {
        assert!(!is_plain_name(name), "{name}");
    }
}

#[test]
fn a_language_asked_by_a_phone_falls_back_to_a_built_in_one() {
    assert_eq!(asked(Some("en")), Shown::BuiltIn(Lang::En));
    assert_eq!(asked(Some("sv")), Shown::BuiltIn(Lang::En));
    assert_eq!(asked(None), Shown::BuiltIn(Lang::Ja));
}

#[test]
fn the_same_language_is_kept_once_and_listed_after_the_built_in_ones() {
    let read = || vec![Tongue::read("fr", "Q7xk2mvp", "").unwrap()];
    let (first, again) = (offer(read()), offer(read()));
    assert!(std::ptr::eq(first[0], again[0]));
    let codes: Vec<_> = languages().into_iter().map(|one| one.code).collect();
    assert_eq!(codes, ["ja", "en", "ko", "zh-hans", "zh-hant", "fr"]);
}

#[test]
fn hidden_characters_are_found_and_shown_as_marks() {
    use super::{is_plain_text, without_hidden};
    assert!(is_plain_text("吾輩は猫である\n\tQ7 ⚙\u{fe0f}"));
    for hidden in ["\u{1b}[2J", "\r", "\u{202e}", "\u{200b}"] {
        assert!(!is_plain_text(&format!("q7{hidden}")), "{hidden:?}");
    }
    assert_eq!(
        without_hidden("q7\u{1b}[2J\nk3\u{202e}"),
        "q7\u{fffd}[2J\nk3\u{fffd}"
    );
}

#[test]
fn a_chinese_locale_chooses_the_script_of_its_region() {
    let (hans, hant) = (added("zh-hans", ""), added("zh-hant", ""));
    let chosen = |locale| choose(None, Some(locale), &[hans, hant]).code();
    for locale in ["zh_CN.UTF-8", "zh-SG", "zh", "zh-Hans-TW"] {
        assert_eq!(chosen(locale), "zh-hans", "{locale}");
    }
    for locale in ["zh_TW.UTF-8", "zh-HK", "zh-MO", "zh-Hant-CN"] {
        assert_eq!(chosen(locale), "zh-hant", "{locale}");
    }
    assert_eq!(choose(None, Some("zh-CN"), &[]).code(), "en");
}

#[test]
fn a_built_in_translation_wins_over_a_plugin_with_the_same_code() {
    let (own, same, other) = (
        added("ko", ""),
        added("ko", "一覧\tList\tq7xk2mvp"),
        added("fr", ""),
    );
    let all = shipped::beside([own].into_iter(), &[same, other]);
    assert_eq!(all.len(), 2);
    assert!(std::ptr::eq(all[0], own) && std::ptr::eq(all[1], other));
}

#[test]
fn a_saved_text_can_be_looked_for_in_every_language() {
    let codes: Vec<_> = every().map(Shown::code).collect();
    assert_eq!(codes, ["ja", "en", "ko", "zh-hans", "zh-hant"]);
}

#[test]
fn a_line_in_an_added_language_is_known_as_a_shown_text() {
    let tongue = added("ko", "一覧\tList\t목록 보기");
    showing(Shown::Added(tongue), || {
        assert!(is_english_text("목록 보기"))
    });
    assert!(!is_english_text("목록 보기"));
}

#[test]
fn months_are_numbers_in_the_languages_that_count_them() {
    for code in ["ja", "ko", "zh-hans", "zh-hant"] {
        assert!(counts_months(asked(Some(code))), "{code}");
    }
    assert!(!counts_months(Shown::BuiltIn(Lang::En)));
}

#[test]
fn a_language_with_its_own_letter_shapes_names_its_fonts() {
    assert_eq!(script_fonts(asked(Some("zh-hans")))[0], "PingFang SC");
    assert_eq!(script_fonts(asked(Some("zh-hant")))[0], "PingFang TC");
    assert_eq!(script_fonts(asked(Some("ko")))[0], "Apple SD Gothic Neo");
    assert!(script_fonts(Shown::BuiltIn(Lang::Ja)).is_empty());
}
