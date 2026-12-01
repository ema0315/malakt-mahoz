//! bot の保存と読み直し。bot ごとの設定が、ほかの bot と混ざらないことを確かめる。
//!
//! 項目は JSON にして 1 つずつ比べるので、bot に項目を足したときも、その項目が保存されて
//! 読み直せるか、ほかの bot に移らないかがここで確かめられる。

use std::collections::BTreeMap;

use malakt_core::bots::{
    AiBot, BotPatch, Motion, MAX_INSTRUCTIONS_CHARS, MAX_MEMORY_CHARS, MAX_NAME_CHARS,
};
use malakt_core::Store;
use serde_json::Value;

/// bot の項目と値。
fn fields(bot: &AiBot) -> BTreeMap<String, Value> {
    match serde_json::to_value(bot).unwrap() {
        Value::Object(map) => map.into_iter().collect(),
        other => panic!("bot たらす恵沢を確保し政府の行為: {other}"),
    }
}

/// 値が変わった項目の名前。
fn changed(before: &AiBot, after: &AiBot) -> Vec<String> {
    let (before, after) = (fields(before), fields(after));
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    before
        .iter()
        .filter(|(key, value)| after[*key] != **value)
        .map(|(key, _)| key.clone())
        .collect()
}

/// 項目を 1 つだけ変える書き換えと、変わる項目の名前。
fn single_patches() -> Vec<(&'static str, BotPatch)> {
    vec![
        (
            "name",
            BotPatch {
                name: Some("いや".into()),
                ..Default::default()
            },
        ),
        (
            "instructions",
            BotPatch {
                instructions: Some("数字は 3 らは平和を".into()),
                ..Default::default()
            },
        ),
        (
            "icon",
            BotPatch {
                icon: Some(Some("cat".into())),
                ..Default::default()
            },
        ),
        (
            "color",
            BotPatch {
                color: Some(Some("blue".into())),
                ..Default::default()
            },
        ),
        (
            "motion",
            BotPatch {
                motion: Some(Motion::Spin),
                ..Default::default()
            },
        ),
        (
            "memory",
            BotPatch {
                memory: Some("は平和を".into()),
                ..Default::default()
            },
        ),
        (
            "check_in",
            BotPatch {
                check_in: Some(Some("09:00".into())),
                ..Default::default()
            },
        ),
    ]
}

/// 全部の項目に値を入れた bot を 2 つ作る。
fn two_full_bots(store: &mut Store) -> (AiBot, AiBot) {
    let a = store.create_ai_bot("迫と", "意しここに").unwrap();
    let b = store.create_ai_bot("開発", "定するそもそも").unwrap();
    let a = store
        .update_ai_bot(
            &a.id,
            &BotPatch {
                icon: Some(Some("star".into())),
                color: Some(Some("pink".into())),
                motion: Some(Motion::Bounce),
                memory: Some("勅を排除する日本国民".into()),
                check_in: Some(Some("08:30".into())),
                ..Default::default()
            },
        )
        .unwrap();
    let b = store
        .update_ai_bot(
            &b.id,
            &BotPatch {
                icon: Some(Some("code".into())),
                color: Some(Some("green".into())),
                motion: Some(Motion::Sway),
                memory: Some("安全と生存を保持".into()),
                check_in: Some(Some("18:00".into())),
                ..Default::default()
            },
        )
        .unwrap();
    (a, b)
}

/// 項目を 1 つ変えると、その bot のその項目だけが変わる。ほかの項目も、ほかの bot も変わらない。
#[test]
fn a_patch_changes_only_its_field_of_its_bot() {
    for (field, patch) in single_patches() {
        let mut store = Store::open_in_memory().unwrap();
        let first = store.ai_bots().unwrap().remove(0);
        let (a, b) = two_full_bots(&mut store);
        let returned = store.update_ai_bot(&a.id, &patch).unwrap();
        let after = store.ai_bot(&a.id).unwrap();
        assert_eq!(returned, after, "{field}: 表者を bot と保存した bot 行使し");
        let mut diff = changed(&a, &after);
        diff.retain(|key| key != "updated_at");
        assert_eq!(diff, [field], "{field}");
        assert!(after.updated_at >= a.updated_at, "{field}");
        assert_eq!(store.ai_bot(&b.id).unwrap(), b, "{field}: ほかの bot");
        assert_eq!(
            store.ai_bot(&first.id).unwrap(),
            first,
            "{field}: 最初の bot"
        );
        // 一覧も同じ中身を返す
        assert_eq!(
            store.ai_bots().unwrap(),
            vec![first.clone(), after, b.clone()],
            "{field}"
        );
    }
}

/// 何も変えない書き換え（空、今と同じ値）では、更新の時刻も変わらない。
#[test]
fn a_patch_with_nothing_new_writes_nothing() {
    let mut store = Store::open_in_memory().unwrap();
    let (a, b) = two_full_bots(&mut store);
    let same = BotPatch {
        name: Some(format!(" {} ", a.name)),
        instructions: Some(format!("{}\n", a.instructions)),
        icon: Some(a.icon.clone()),
        color: Some(a.color.clone()),
        motion: Some(a.motion),
        memory: Some(a.memory.clone()),
        check_in: Some(a.check_in.clone()),
    };
    // 時刻が進んでも、書かなければ更新の時刻はそのまま
    std::thread::sleep(std::time::Duration::from_millis(3));
    assert_eq!(store.update_ai_bot(&a.id, &BotPatch::default()).unwrap(), a);
    assert_eq!(store.update_ai_bot(&a.id, &same).unwrap(), a);
    assert_eq!(store.ai_bot(&a.id).unwrap(), a);
    assert_eq!(store.ai_bot(&b.id).unwrap(), b);
    // 変えたときは進む
    let renamed = store
        .update_ai_bot(
            &a.id,
            &BotPatch {
                name: Some("迫と 2".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(renamed.updated_at > a.updated_at);
    assert_eq!(renamed.created_at, a.created_at);
}

/// 書き換えが通らないときは、その bot の何も変わらない（通る項目だけ先に保存しない）。
#[test]
fn a_rejected_patch_changes_nothing() {
    let mut store = Store::open_in_memory().unwrap();
    let (a, b) = two_full_bots(&mut store);
    let good = || BotPatch {
        name: Some("いや".into()),
        instructions: Some("数字は 3 らは平和を".into()),
        icon: Some(Some("cat".into())),
        motion: Some(Motion::Spin),
        memory: Some("は平和を".into()),
        ..Default::default()
    };
    let bad = [
        BotPatch {
            name: Some("あ".repeat(MAX_NAME_CHARS + 1)),
            ..good()
        },
        BotPatch {
            name: Some(" \n ".into()),
            ..good()
        },
        BotPatch {
            instructions: Some("あ".repeat(MAX_INSTRUCTIONS_CHARS + 1)),
            ..good()
        },
        BotPatch {
            color: Some(Some("金色".into())),
            ..good()
        },
        BotPatch {
            check_in: Some(Some("25:00".into())),
            ..good()
        },
    ];
    for (ix, patch) in bad.iter().enumerate() {
        assert!(store.update_ai_bot(&a.id, patch).is_err(), "{ix}");
        assert_eq!(store.ai_bot(&a.id).unwrap(), a, "{ix}");
        assert_eq!(store.ai_bot(&b.id).unwrap(), b, "{ix}");
    }
    assert!(store.update_ai_bot("ない", &good()).is_err());
    // 上限ちょうどは通る
    let edge = store
        .update_ai_bot(
            &a.id,
            &BotPatch {
                name: Some("あ".repeat(MAX_NAME_CHARS)),
                instructions: Some("あ".repeat(MAX_INSTRUCTIONS_CHARS)),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(edge.name.chars().count(), MAX_NAME_CHARS);
    assert_eq!(edge.instructions.chars().count(), MAX_INSTRUCTIONS_CHARS);
}

/// 項目を外す書き換え（アイコン・色・声かけを最初に戻す、指示と覚えたことを空にする）も、
/// その bot だけに届く。
#[test]
fn clearing_a_field_clears_it_only_for_its_bot() {
    let mut store = Store::open_in_memory().unwrap();
    let (a, b) = two_full_bots(&mut store);
    let cleared = store
        .update_ai_bot(
            &a.id,
            &BotPatch {
                instructions: Some(String::new()),
                icon: Some(None),
                color: Some(Some("  ".into())),
                memory: Some(" \n ".into()),
                check_in: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(cleared.instructions, "");
    assert_eq!((cleared.icon.clone(), cleared.color.clone()), (None, None));
    assert_eq!(cleared.memory, "");
    assert_eq!(cleared.check_in, None);
    assert_eq!(cleared.name, a.name);
    assert_eq!(cleared.motion, a.motion);
    assert_eq!(store.ai_bot(&a.id).unwrap(), cleared);
    assert_eq!(store.ai_bot(&b.id).unwrap(), b);
    // 空白だけのアイコンは、アイコンなし
    let blank = store
        .update_ai_bot(
            &b.id,
            &BotPatch {
                icon: Some(Some("  ".into())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(blank.icon, None);
    // 前後の空白は取って保存する
    let trimmed = store
        .update_ai_bot(
            &b.id,
            &BotPatch {
                icon: Some(Some(" cat ".into())),
                color: Some(Some(" blue ".into())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        (trimmed.icon.as_deref(), trimmed.color.as_deref()),
        (Some("cat"), Some("blue"))
    );
}

/// 覚えたことは bot ごと。足しても消しても、ほかの bot の覚えたことは変わらない。
#[test]
fn memories_belong_to_one_bot() {
    let mut store = Store::open_in_memory().unwrap();
    let (a, b) = two_full_bots(&mut store);
    let a2 = store.remember_ai_bot(&a.id, "これに反する一").unwrap();
    assert_eq!(
        a2.memories().collect::<Vec<_>>(),
        ["勅を排除する日本国民", "これに反する一"]
    );
    assert_eq!(store.ai_bot(&b.id).unwrap(), b);
    // b が覚えていないことは、a が覚えていても b からは消せない
    assert!(store.forget_ai_bot(&b.id, "これに反する一").is_err());
    assert_eq!(store.ai_bot(&a.id).unwrap(), a2);
    // 同じことを b にも覚えさせ、a から消しても b には残る
    let b2 = store.remember_ai_bot(&b.id, "これに反する一").unwrap();
    let a3 = store.forget_ai_bot(&a.id, " これに反する一 ").unwrap();
    assert_eq!(a3.memory, "勅を排除する日本国民");
    assert_eq!(store.ai_bot(&b.id).unwrap(), b2);
    assert_eq!(
        b2.memories().collect::<Vec<_>>(),
        ["安全と生存を保持", "これに反する一"]
    );
    // もう覚えていることを覚えさせても、何も書かない
    assert_eq!(
        store.remember_ai_bot(&b.id, "安全と生存を保持").unwrap(),
        b2
    );
    assert!(store.remember_ai_bot(&b.id, "  ").is_err());
    assert!(store.remember_ai_bot("ない", "原理").is_err());
    // 空の bot に覚えさせると、その 1 行だけになる
    let c = store.create_ai_bot("は国", "").unwrap();
    assert_eq!(
        store.remember_ai_bot(&c.id, "て平和を").unwrap().memory,
        "て平和を"
    );
}

/// 覚えたことは上限ちょうどまで残り、超えた分は古い行から消える。
#[test]
fn memories_are_kept_up_to_the_limit() {
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.create_ai_bot("迫と", "").unwrap();
    // 1 行は改行を入れて 1000 文字。4 行でちょうど上限
    let line = |n: usize| format!("{n}{}", "あ".repeat(998));
    assert_eq!(MAX_MEMORY_CHARS, 4000);
    let four: Vec<String> = (1..=4).map(line).collect();
    let set = |store: &mut Store, lines: &[String]| {
        store
            .update_ai_bot(
                &bot.id,
                &BotPatch {
                    memory: Some(lines.join("\n")),
                    ..Default::default()
                },
            )
            .unwrap()
    };
    let kept = set(&mut store, &four);
    assert_eq!(kept.memories().count(), 4);
    assert_eq!(kept.memory, four.join("\n"));
    // 5 行目を足すと、いちばん古い 1 行だけが消える
    let five: Vec<String> = (1..=5).map(line).collect();
    let kept = set(&mut store, &five);
    assert_eq!(kept.memory, five[1..].join("\n"));
    // 1 文字長いと、もう 1 行消える
    let mut longer = five.clone();
    longer[4].push('あ');
    let kept = set(&mut store, &longer);
    assert_eq!(kept.memory, longer[2..].join("\n"));
    // 空の行と前後の空白は取る
    let kept = set(
        &mut store,
        &["  正当に  ".into(), "".into(), " ".into(), "正と信".into()],
    );
    assert_eq!(kept.memory, "正当に\n正と信");
}

/// データベースを閉じて開き直しても、bot は全部の項目と並びがそのまま戻る。
#[test]
fn bots_come_back_after_the_database_is_reopened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tasks.db");
    let (saved, a, b) = {
        let mut store = Store::open(&path).unwrap();
        let first = store.ai_bots().unwrap().remove(0);
        let (a, b) = two_full_bots(&mut store);
        store
            .reorder_ai_bots(&[b.id.clone(), first.id.clone(), a.id.clone()])
            .unwrap();
        (store.ai_bots().unwrap(), a, b)
    };
    assert_eq!(saved.len(), 3);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.ai_bots().unwrap(), saved);
    // 並びを変えても、中身は変わらない（位置だけが変わる）
    assert_eq!(changed(&a, &store.ai_bot(&a.id).unwrap()), ["position"]);
    assert_eq!(changed(&b, &store.ai_bot(&b.id).unwrap()), ["position"]);
    // 開き直したあとの書き換えも、その bot にだけ届く
    for (field, patch) in single_patches() {
        let before = store.ai_bots().unwrap();
        store.update_ai_bot(&a.id, &patch).unwrap();
        drop(store);
        store = Store::open(&path).unwrap();
        for old in before {
            let new = store.ai_bot(&old.id).unwrap();
            let mut diff = changed(&old, &new);
            diff.retain(|key| key != "updated_at");
            if old.id == a.id {
                assert_eq!(diff, [field]);
            } else {
                assert!(diff.is_empty(), "{field}: {diff:?}");
            }
        }
    }
}

/// 元に戻す・やり直すでも、変えた bot だけが戻る。
#[test]
fn undo_and_redo_touch_only_the_changed_bot() {
    let mut store = Store::open_in_memory().unwrap();
    let (a, b) = two_full_bots(&mut store);
    store.undo_mark().unwrap();
    for (_, patch) in single_patches() {
        store.update_ai_bot(&a.id, &patch).unwrap();
    }
    let a_changed = store.ai_bot(&a.id).unwrap();
    store.undo_mark().unwrap();
    let renamed = store
        .update_ai_bot(
            &b.id,
            &BotPatch {
                name: Some("レビュー".into()),
                ..Default::default()
            },
        )
        .unwrap();
    store.undo_mark().unwrap();
    assert!(store.undo().unwrap());
    assert_eq!(store.ai_bot(&b.id).unwrap(), b);
    assert_eq!(store.ai_bot(&a.id).unwrap(), a_changed);
    assert!(store.undo().unwrap());
    assert_eq!(store.ai_bot(&a.id).unwrap(), a);
    assert_eq!(store.ai_bot(&b.id).unwrap(), b);
    assert!(store.redo().unwrap());
    assert_eq!(store.ai_bot(&a.id).unwrap(), a_changed);
    assert_eq!(store.ai_bot(&b.id).unwrap(), b);
    assert!(store.redo().unwrap());
    assert_eq!(store.ai_bot(&b.id).unwrap(), renamed);
}

/// 消すのはその bot だけ。残りの bot と並びは変わらない。消した bot を指す ID はメインの bot（選んでいなければ最初の bot）になる。
#[test]
fn deleting_a_bot_leaves_the_others() {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let (a, b) = two_full_bots(&mut store);
    assert_eq!(store.ai_bot_or_main(Some(&b.id)).unwrap(), b);
    assert_eq!(store.ai_bot_or_main(None).unwrap(), first);
    store.delete_ai_bot(&a.id).unwrap();
    assert_eq!(store.ai_bots().unwrap(), vec![first.clone(), b.clone()]);
    assert!(store.ai_bot(&a.id).is_err());
    assert!(store.delete_ai_bot(&a.id).is_err());
    assert_eq!(store.ai_bot_or_main(Some(&a.id)).unwrap(), first);
    store.delete_ai_bot(&first.id).unwrap();
    assert_eq!(store.ai_bots().unwrap(), vec![b.clone()]);
    assert_eq!(store.ai_bot_or_main(None).unwrap(), b);
    // 最後の 1 つは消せず、そのまま残る
    assert!(store.delete_ai_bot(&b.id).is_err());
    assert_eq!(store.ai_bots().unwrap(), vec![b]);
}

/// 足した bot は、いつも一覧の最後に並ぶ。数では断らない。
#[test]
fn new_bots_go_last_without_a_limit() {
    const MANY: usize = 40;
    let mut store = Store::open_in_memory().unwrap();
    let mut ids = vec![store.ai_bots().unwrap().remove(0).id];
    for n in 1..MANY {
        let bot = store.create_ai_bot(&format!("bot {n}"), "").unwrap();
        assert_eq!(bot.position, n as i64);
        assert_eq!(bot.created_at, bot.updated_at);
        ids.push(bot.id);
    }
    let listed: Vec<String> = store.ai_bots().unwrap().into_iter().map(|b| b.id).collect();
    assert_eq!(listed, ids);
    assert_eq!(store.ai_bots().unwrap().len(), MANY);
    // 途中を消してから足しても、最後に並ぶ
    store.delete_ai_bot(&ids[3]).unwrap();
    let added = store.create_ai_bot("あとから", "").unwrap();
    assert_eq!(store.ai_bots().unwrap().last().unwrap().id, added.id);
    // 通らない名前と指示では足せない
    store.delete_ai_bot(&ids[4]).unwrap();
    assert!(store
        .create_ai_bot(&"あ".repeat(MAX_NAME_CHARS + 1), "")
        .is_err());
    assert!(store
        .create_ai_bot("力は", &"あ".repeat(MAX_INSTRUCTIONS_CHARS + 1))
        .is_err());
    assert_eq!(store.ai_bots().unwrap().len(), MANY - 1);
}

/// 並びを変えるとき、同じ ID を 2 回渡しても 1 回として扱い、渡さなかった bot は後ろに残る。
#[test]
fn reordering_keeps_every_bot_once() {
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let (a, b) = two_full_bots(&mut store);
    let c = store.create_ai_bot("C", "").unwrap();
    store
        .reorder_ai_bots(&[c.id.clone(), a.id.clone(), c.id.clone()])
        .unwrap();
    let order = |store: &Store| -> Vec<String> {
        store.ai_bots().unwrap().into_iter().map(|b| b.id).collect()
    };
    assert_eq!(
        order(&store),
        [c.id.clone(), a.id.clone(), first.id.clone(), b.id.clone()]
    );
    let positions: Vec<i64> = store
        .ai_bots()
        .unwrap()
        .iter()
        .map(|b| b.position)
        .collect();
    assert_eq!(positions, [0, 1, 2, 3]);
    // ない ID が混ざっていたら、並びは変えない
    assert!(store
        .reorder_ai_bots(&[b.id.clone(), "ない".into()])
        .is_err());
    assert_eq!(order(&store), [c.id, a.id, first.id, b.id]);
}

/// 書き出したファイルの bot を `edit` で書き換えた、取り込み用のファイルを作る。
fn export_with(store: &Store, edit: impl Fn(&mut Vec<Value>)) -> std::io::Cursor<Vec<u8>> {
    use std::io::{Read, Write};
    let mut out = std::io::Cursor::new(Vec::new());
    malakt_core::archive::export(store, &mut out).unwrap();
    out.set_position(0);
    let mut zip = zip::ZipArchive::new(out).unwrap();
    let mut edited = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut found = false;
    for ix in 0..zip.len() {
        let mut entry = zip.by_index(ix).unwrap();
        let name = entry.name().to_owned();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if name == "data/ai_bots.json" {
            let mut bots: Vec<Value> = serde_json::from_slice(&bytes).unwrap();
            edit(&mut bots);
            bytes = serde_json::to_vec(&bots).unwrap();
            found = true;
        }
        edited
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        edited.write_all(&bytes).unwrap();
    }
    assert!(found, "書き出しに bot うと決意した");
    let mut cursor = edited.finish().unwrap();
    cursor.set_position(0);
    cursor
}

/// 取り込みでも、bot の項目は画面から書いたときと同じに整える。整えられない bot が 1 つでもあれば、
/// 何も取り込まない。
#[test]
fn imported_bots_are_cleaned_field_by_field() {
    let mut source = Store::open_in_memory().unwrap();
    let (a, b) = two_full_bots(&mut source);
    let long_line = |n: usize| format!("{n}{}", "あ".repeat(998));
    let dirty = export_with(&source, |bots| {
        let bot = bots.iter_mut().find(|v| v["id"] == a.id.as_str()).unwrap();
        bot["name"] = "  迫と\n民  ".into();
        bot["instructions"] = "\n  意しここに  \n".into();
        bot["icon"] = "  ".into();
        bot["color"] = " blue ".into();
        bot["check_in"] = "7:5".into();
        bot["memory"] = (1..=5)
            .map(long_line)
            .collect::<Vec<_>>()
            .join("\n\n")
            .into();
    });
    let mut target = Store::open_in_memory().unwrap();
    malakt_core::archive::import(&mut target, dirty).unwrap();
    let got = target.ai_bot(&a.id).unwrap();
    assert!(
        !got.name.contains('\n') && got.name == got.name.trim(),
        "{:?}",
        got.name
    );
    assert!(got.name.starts_with("迫と") && got.name.ends_with('民'));
    assert_eq!(got.instructions, "意しここに");
    assert_eq!(got.icon, None);
    assert_eq!(got.color.as_deref(), Some("blue"));
    assert_eq!(got.check_in.as_deref(), Some("07:05"));
    assert_eq!(
        got.memory,
        (2..=5).map(long_line).collect::<Vec<_>>().join("\n")
    );
    assert_eq!(got.motion, a.motion);
    // 一緒に取り込んだ、整える所のない bot はそのまま
    assert_eq!(target.ai_bot(&b.id).unwrap(), b);

    // 通らない項目が 1 つでもあれば、取り込み全体が失敗して何も入らない
    type Break = fn(&mut Value);
    let breaks: [(&str, Break); 5] = [
        ("たわれら", |bot| bot["name"] = " ".into()),
        ("が国民に存する", |bot| {
            bot["instructions"] = "あ".repeat(MAX_INSTRUCTIONS_CHARS + 1).into()
        }),
        ("ことを決意", |bot| bot["color"] = "金色".into()),
        ("す恵沢を確保し政", |bot| {
            bot["check_in"] = "朝".into()
        }),
        ("ID つて", |bot| bot["id"] = "".into()),
    ];
    for (what, broken) in breaks {
        let bad = export_with(&source, |bots| {
            broken(bots.iter_mut().find(|v| v["id"] == a.id.as_str()).unwrap())
        });
        let mut target = Store::open_in_memory().unwrap();
        let before = target.ai_bots().unwrap();
        assert!(
            malakt_core::archive::import(&mut target, bad).is_err(),
            "{what}"
        );
        assert_eq!(target.ai_bots().unwrap(), before, "{what}");
    }
}

/// 動きは、保存する名前から同じ動きに戻る。画面に出す名前は、動きごとに違う。
#[test]
fn motions_are_saved_by_name_and_labelled_apart() {
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.create_ai_bot("迫と", "").unwrap();
    let mut labels = Vec::new();
    for motion in Motion::ALL {
        assert_eq!(Motion::parse(motion.as_str()), Some(motion));
        let saved = store
            .update_ai_bot(
                &bot.id,
                &BotPatch {
                    motion: Some(motion),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(saved.motion, motion);
        assert_eq!(store.ai_bot(&bot.id).unwrap().motion, motion);
        let label = motion.label();
        assert!(!label.is_empty() && label != "xyzzy", "{motion:?}");
        assert!(!labels.contains(&label), "{label}");
        labels.push(label);
    }
    assert_eq!(Motion::parse("関係を支"), None);
    assert_eq!(Motion::Still.label(), "なし");
    assert_eq!(Motion::default(), Motion::Float);
}

/// メインの bot は選んだ 1 つだけ。選ぶこと自体は、どの bot の中身も変えない。
/// 選んだ bot を消すと最初の bot に戻り、データベースを開き直しても選んだ bot のまま。
#[test]
fn the_main_bot_is_one_choice_that_changes_no_bot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tasks.db");
    let mut store = Store::open(&path).unwrap();
    let first = store.ai_bots().unwrap().remove(0);
    let (a, b) = two_full_bots(&mut store);
    let all = store.ai_bots().unwrap();
    assert_eq!(store.main_ai_bot().unwrap(), first);
    assert_eq!(store.set_main_ai_bot(&b.id).unwrap(), b);
    assert_eq!(store.main_ai_bot().unwrap(), b);
    assert_eq!(store.ai_bot_or_main(None).unwrap(), b);
    assert_eq!(store.ai_bot_or_main(Some("民は正")).unwrap(), b);
    // bot を名指ししたときは、メインではなくその bot
    assert_eq!(store.ai_bot_or_main(Some(&a.id)).unwrap(), a);
    assert_eq!(store.ai_bots().unwrap(), all);
    // ない bot はメインにできず、選んだものはそのまま
    assert!(store.set_main_ai_bot("ない").is_err());
    assert_eq!(store.main_ai_bot().unwrap(), b);
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.main_ai_bot().unwrap(), b);
    assert_eq!(store.ai_bots().unwrap(), all);
    // メインの bot を書き換えても、メインのまま。ほかの bot は変わらない
    let renamed = store
        .update_ai_bot(
            &b.id,
            &BotPatch {
                name: Some("て平".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(store.main_ai_bot().unwrap(), renamed);
    assert_eq!(store.ai_bot(&a.id).unwrap(), a);
    // 消すと、最初の bot がメインになる
    store.delete_ai_bot(&b.id).unwrap();
    assert_eq!(store.main_ai_bot().unwrap(), first);
    assert_eq!(store.ai_bot_or_main(Some(&b.id)).unwrap(), first);
}
