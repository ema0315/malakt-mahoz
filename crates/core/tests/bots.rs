use std::collections::BTreeMap;

use malakt_core::bots::{AiBot, Backdrop, BackdropStyle, BotPatch, Effect, Effects, Motion};
use malakt_core::Store;
use serde_json::Value;

fn fields(bot: &AiBot) -> BTreeMap<String, Value> {
    match serde_json::to_value(bot).unwrap() {
        Value::Object(map) => map.into_iter().collect(),
        other => panic!("bot した感じがあったばかりである: {other}"),
    }
}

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

fn single_patches() -> Vec<(&'static str, BotPatch)> {
    vec![
        (
            "name",
            BotPatch {
                name: Some("うと".into()),
                ..Default::default()
            },
        ),
        (
            "instructions",
            BotPatch {
                instructions: Some("数字は 3 ったただ彼".into()),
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
                memory: Some("たただ彼".into()),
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
        (
            "background",
            BotPatch {
                background: Some(Some("fade text:#ffffff".into())),
                ..Default::default()
            },
        ),
        (
            "bubbles",
            BotPatch {
                bubbles: Some(Some("me:#d6409f".into())),
                ..Default::default()
            },
        ),
    ]
}

fn two_full_bots(store: &mut Store) -> (AiBot, AiBot) {
    let a = store.create_ai_bot("たば", "は猫である").unwrap();
    let b = store.create_ai_bot("開発", "浮いた時ばかり").unwrap();
    let a = store
        .update_ai_bot(
            &a.id,
            &BotPatch {
                icon: Some(Some("star".into())),
                color: Some(Some("pink".into())),
                motion: Some(Motion::Bounce),
                memory: Some("うわりと浮いた時ばか".into()),
                check_in: Some(Some("08:30".into())),
                background: Some(Some("tint:#3e63dd text:#000000".into())),
                bubbles: Some(Some("bot:fill=#ffe4f0,text=#8a1f5c".into())),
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
                memory: Some("吾輩はここで始め".into()),
                check_in: Some(Some("18:00".into())),
                background: Some(Some("lines text:#ffffff".into())),
                bubbles: Some(Some("me:fill=#30a46c me.dark:border=#12a594".into())),
                ..Default::default()
            },
        )
        .unwrap();
    (a, b)
}

#[test]
fn a_patch_changes_only_its_field_of_its_bot() {
    for (field, patch) in single_patches() {
        let mut store = Store::open_in_memory().unwrap();
        let first = store.ai_bots().unwrap().remove(0);
        let (a, b) = two_full_bots(&mut store);
        let returned = store.update_ai_bot(&a.id, &patch).unwrap();
        let after = store.ai_bot(&a.id).unwrap();
        assert_eq!(returned, after, "{field}: という bot と保存した bot 煮て食");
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
        assert_eq!(
            store.ai_bots().unwrap(),
            vec![first.clone(), after, b.clone()],
            "{field}"
        );
    }
}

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
        background: Some(a.background.clone()),
        bubbles: Some(a.bubbles.clone()),
    };
    std::thread::sleep(std::time::Duration::from_millis(3));
    assert_eq!(store.update_ai_bot(&a.id, &BotPatch::default()).unwrap(), a);
    assert_eq!(store.update_ai_bot(&a.id, &same).unwrap(), a);
    assert_eq!(store.ai_bot(&a.id).unwrap(), a);
    assert_eq!(store.ai_bot(&b.id).unwrap(), b);
    let renamed = store
        .update_ai_bot(
            &a.id,
            &BotPatch {
                name: Some("たば 2".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(renamed.updated_at > a.updated_at);
    assert_eq!(renamed.created_at, a.created_at);
}

#[test]
fn a_rejected_patch_changes_nothing() {
    let mut store = Store::open_in_memory().unwrap();
    let (a, b) = two_full_bots(&mut store);
    let good = || BotPatch {
        name: Some("うと".into()),
        instructions: Some("数字は 3 ったただ彼".into()),
        icon: Some(Some("cat".into())),
        motion: Some(Motion::Spin),
        memory: Some("たただ彼".into()),
        ..Default::default()
    };
    let bad = [
        BotPatch {
            name: Some(" \n ".into()),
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
        BotPatch {
            bubbles: Some(Some("q7xk2mvp:#ffffff".into())),
            ..good()
        },
        BotPatch {
            bubbles: Some(Some("bot:fill=red".into())),
            ..good()
        },
    ];
    for (ix, patch) in bad.iter().enumerate() {
        assert!(store.update_ai_bot(&a.id, patch).is_err(), "{ix}");
        assert_eq!(store.ai_bot(&a.id).unwrap(), a, "{ix}");
        assert_eq!(store.ai_bot(&b.id).unwrap(), b, "{ix}");
    }
    assert!(store.update_ai_bot("に載", &good()).is_err());
    let edge = store
        .update_ai_bot(
            &a.id,
            &BotPatch {
                name: Some("あ".repeat(500)),
                instructions: Some("あ".repeat(30_000)),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(edge.name.chars().count(), 500);
    assert_eq!(edge.instructions.chars().count(), 30_000);
}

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
                bubbles: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(cleared.bubbles, None);
    assert_eq!(cleared.instructions, "");
    assert_eq!((cleared.icon.clone(), cleared.color.clone()), (None, None));
    assert_eq!(cleared.memory, "");
    assert_eq!(cleared.check_in, None);
    assert_eq!(cleared.name, a.name);
    assert_eq!(cleared.motion, a.motion);
    assert_eq!(store.ai_bot(&a.id).unwrap(), cleared);
    assert_eq!(store.ai_bot(&b.id).unwrap(), b);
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

#[test]
fn memories_belong_to_one_bot() {
    let mut store = Store::open_in_memory().unwrap();
    let (a, b) = two_full_bots(&mut store);
    let a2 = store.remember_ai_bot(&a.id, "話であるしかし").unwrap();
    assert_eq!(
        a2.memories().collect::<Vec<_>>(),
        ["うわりと浮いた時ばか", "話であるしかし"]
    );
    assert_eq!(store.ai_bot(&b.id).unwrap(), b);
    assert!(store.forget_ai_bot(&b.id, "話であるしかし").is_err());
    assert_eq!(store.ai_bot(&a.id).unwrap(), a2);
    let b2 = store.remember_ai_bot(&b.id, "話であるしかし").unwrap();
    let a3 = store.forget_ai_bot(&a.id, " 話であるしかし ").unwrap();
    assert_eq!(a3.memory, "うわりと浮いた時ばか");
    assert_eq!(store.ai_bot(&b.id).unwrap(), b2);
    assert_eq!(
        b2.memories().collect::<Vec<_>>(),
        ["吾輩はここで始め", "話であるしかし"]
    );
    assert_eq!(
        store.remember_ai_bot(&b.id, "吾輩はここで始め").unwrap(),
        b2
    );
    assert!(store.remember_ai_bot(&b.id, "  ").is_err());
    assert!(store.remember_ai_bot("に載", "わな").is_err());
    let c = store.create_ai_bot("この", "").unwrap();
    assert_eq!(
        store.remember_ai_bot(&c.id, "フワした").unwrap().memory,
        "フワした"
    );
}

#[test]
fn any_length_of_memories_is_kept_and_nothing_is_dropped() {
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.create_ai_bot("たば", "").unwrap();
    let line = |n: usize| format!("{n}{}", "あ".repeat(998));
    let many: Vec<String> = (1..=40).map(line).collect();
    let set = |store: &mut Store, lines: &[String]| {
        store.update_ai_bot(
            &bot.id,
            &BotPatch {
                memory: Some(lines.join("\n")),
                ..Default::default()
            },
        )
    };
    let kept = set(&mut store, &many).unwrap();
    assert_eq!(kept.memories().count(), 40);
    assert_eq!(store.ai_bot(&bot.id).unwrap().memory, many.join("\n"));
    let kept = set(
        &mut store,
        &["  それは  ".into(), "".into(), " ".into(), "た時ば".into()],
    )
    .unwrap();
    assert_eq!(kept.memory, "それは\nた時ば");
}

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
    assert_eq!(changed(&a, &store.ai_bot(&a.id).unwrap()), ["position"]);
    assert_eq!(changed(&b, &store.ai_bot(&b.id).unwrap()), ["position"]);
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
    assert!(store.delete_ai_bot(&b.id).is_err());
    assert_eq!(store.ai_bots().unwrap(), vec![b]);
}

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
    store.delete_ai_bot(&ids[3]).unwrap();
    let added = store.create_ai_bot("あとから", "").unwrap();
    assert_eq!(store.ai_bots().unwrap().last().unwrap().id, added.id);
    store.delete_ai_bot(&ids[4]).unwrap();
    assert_eq!(store.ai_bots().unwrap().len(), MANY - 1);
}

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
    assert!(store
        .reorder_ai_bots(&[b.id.clone(), "に載".into()])
        .is_err());
    assert_eq!(order(&store), [c.id, a.id, first.id, b.id]);
}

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
    assert!(found, "書き出しに bot 段恐ろしいと");
    let mut cursor = edited.finish().unwrap();
    cursor.set_position(0);
    cursor
}

#[test]
fn imported_bots_are_cleaned_field_by_field() {
    let mut source = Store::open_in_memory().unwrap();
    let (a, b) = two_full_bots(&mut source);
    let long_line = |n: usize| format!("{n}{}", "あ".repeat(998));
    let dirty = export_with(&source, |bots| {
        let bot = bots.iter_mut().find(|v| v["id"] == a.id.as_str()).unwrap();
        bot["name"] = "  たば\n民  ".into();
        bot["instructions"] = "\n  は猫である  \n".into();
        bot["icon"] = "  ".into();
        bot["color"] = " blue ".into();
        bot["check_in"] = "7:5".into();
        bot["bubbles"] = " BOT: #F7A ".into();
        bot["memory"] = (1..=4)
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
    assert!(got.name.starts_with("たば") && got.name.ends_with('民'));
    assert_eq!(got.instructions, "は猫である");
    assert_eq!(got.icon, None);
    assert_eq!(got.color.as_deref(), Some("blue"));
    assert_eq!(got.check_in.as_deref(), Some("07:05"));
    assert_eq!(got.bubbles.as_deref(), Some("bot:fill=#ff77aa"));
    assert_eq!(
        got.memory,
        (1..=4).map(long_line).collect::<Vec<_>>().join("\n")
    );
    assert_eq!(got.motion, a.motion);
    assert_eq!(target.ai_bot(&b.id).unwrap(), b);

    type Break = fn(&mut Value);
    let breaks: [(&str, Break); 5] = [
        ("て煮て食", |bot| bot["name"] = " ".into()),
        ("ていた事だ", |bot| bot["color"] = "金色".into()),
        ("んと見当がつかぬ", |bot| {
            bot["check_in"] = "朝".into()
        }),
        ("ID それ", |bot| bot["id"] = "".into()),
        ("q7xk2mvp", |bot| bot["bubbles"] = "me:alpha=濃い".into()),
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

#[test]
fn motions_are_saved_by_name_and_labelled_apart() {
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.create_ai_bot("たば", "").unwrap();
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
    assert_eq!(Motion::parse("番獰悪な"), None);
    assert_eq!(Motion::Still.label(), "なし");
    assert_eq!(Motion::default(), Motion::Float);
}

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
    assert_eq!(store.ai_bot_or_main(Some("も思わ")).unwrap(), b);
    assert_eq!(store.ai_bot_or_main(Some(&a.id)).unwrap(), a);
    assert_eq!(store.ai_bots().unwrap(), all);
    assert!(store.set_main_ai_bot("に載").is_err());
    assert_eq!(store.main_ai_bot().unwrap(), b);
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.main_ai_bot().unwrap(), b);
    assert_eq!(store.ai_bots().unwrap(), all);
    let renamed = store
        .update_ai_bot(
            &b.id,
            &BotPatch {
                name: Some("ある".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(store.main_ai_bot().unwrap(), renamed);
    assert_eq!(store.ai_bot(&a.id).unwrap(), a);
    store.delete_ai_bot(&b.id).unwrap();
    assert_eq!(store.main_ai_bot().unwrap(), first);
    assert_eq!(store.ai_bot_or_main(Some(&b.id)).unwrap(), first);
}

#[test]
fn a_background_is_saved_in_one_spelling_and_read_back() {
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let mut set = |text: &str| {
        store
            .update_ai_bot(
                &bot.id,
                &BotPatch {
                    background: Some(Some(text.into())),
                    ..Default::default()
                },
            )
            .map(|bot| (bot.background.clone(), bot.backdrop()))
    };
    assert_eq!(
        set(" tint ").unwrap(),
        (Some("tint".into()), Some(Backdrop::Tint(Vec::new())))
    );
    assert_eq!(
        set("fade: #8E4EC6 , #3e63dd").unwrap(),
        (
            Some("fade:#8e4ec6,#3e63dd".into()),
            Some(Backdrop::Fade(vec![0x8e4ec6, 0x3e63dd]))
        )
    );
    assert_eq!(
        set("fade:#8e4ec6").unwrap(),
        (
            Some("fade:#8e4ec6".into()),
            Some(Backdrop::Fade(vec![0x8e4ec6]))
        )
    );
    assert_eq!(
        set("lines:#30a46c").unwrap(),
        (
            Some("lines:#30a46c".into()),
            Some(Backdrop::Lines(vec![0x30a46c]))
        )
    );
    assert_eq!(set("").unwrap(), (None, None));
    assert_eq!(
        set("fade:#ffd23f, #F7A, #8e4ec6,#3e63dd").unwrap(),
        (
            Some("fade:#ffd23f,#ff77aa,#8e4ec6,#3e63dd".into()),
            Some(Backdrop::Fade(vec![0xffd23f, 0xff77aa, 0x8e4ec6, 0x3e63dd]))
        )
    );
    assert_eq!(
        set("tint:#8e4ec6,#3e63dd").unwrap(),
        (
            Some("tint:#8e4ec6,#3e63dd".into()),
            Some(Backdrop::Tint(vec![0x8e4ec6, 0x3e63dd]))
        )
    );
    assert_eq!(
        set("lines:#30a46c,#ffd23f,#3e63dd").unwrap(),
        (
            Some("lines:#30a46c,#ffd23f,#3e63dd".into()),
            Some(Backdrop::Lines(vec![0x30a46c, 0xffd23f, 0x3e63dd]))
        )
    );
    assert_eq!(
        set("fade: #8E4EC6,#3e63dd  sparkle vivid").unwrap(),
        (
            Some("fade:#8e4ec6,#3e63dd vivid sparkle".into()),
            Some(Backdrop::Fade(vec![0x8e4ec6, 0x3e63dd]))
        )
    );
    let styled = store.ai_bot(&bot.id).unwrap().backdrop_style();
    assert_eq!(
        styled,
        BackdropStyle {
            vivid: true,
            effects: Effects::from([Effect::Sparkle])
        }
    );
    let mut set = |text: &str| {
        store
            .update_ai_bot(
                &bot.id,
                &BotPatch {
                    background: Some(Some(text.into())),
                    ..Default::default()
                },
            )
            .map(|bot| (bot.background.clone(), bot.backdrop_style()))
    };
    assert_eq!(
        set("lines spin").unwrap(),
        (
            Some("lines spin".into()),
            BackdropStyle {
                vivid: false,
                effects: Effects::from([Effect::Spin])
            }
        )
    );
    assert_eq!(
        set("tint vivid").unwrap(),
        (
            Some("tint vivid".into()),
            BackdropStyle {
                vivid: true,
                effects: Effects::default()
            }
        )
    );
    assert!(set("tint float").unwrap().1.effects.contains(Effect::Float));
    assert!(set("vivid").is_err());
    assert_eq!(
        set("spin vivid float").unwrap(),
        (
            Some("vivid spin float".into()),
            BackdropStyle {
                vivid: true,
                effects: Effects::from([Effect::Float, Effect::Spin])
            }
        )
    );
    assert_eq!(
        set("tint spin float sparkle vivid").unwrap(),
        (
            Some("tint vivid spin float sparkle".into()),
            BackdropStyle {
                vivid: true,
                effects: Effects::from([Effect::Sparkle, Effect::Float, Effect::Spin])
            }
        )
    );
    assert_eq!(
        set("lines spin vivid spin").unwrap().0.as_deref(),
        Some("lines vivid spin spin")
    );
    assert_eq!(set("sparkle").unwrap().0.as_deref(), Some("sparkle"));
    assert_eq!(store.ai_bot(&bot.id).unwrap().backdrop(), None);
    assert!(store.ai_bot(&bot.id).unwrap().has_backdrop());
    let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &[7; 16]].concat();
    let name = store.add_custom_icon(&png).unwrap();
    let saved = store
        .update_ai_bot(
            &bot.id,
            &BotPatch {
                background: Some(Some(format!("image:{name}"))),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(saved.backdrop(), Some(Backdrop::Image(name.clone())));
    assert_eq!(store.ai_bot(&bot.id).unwrap(), saved);
    let moving = store
        .update_ai_bot(
            &bot.id,
            &BotPatch {
                background: Some(Some(format!("image:{name} float vivid"))),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(moving.background, Some(format!("image:{name} vivid float")));
    assert_eq!(moving.backdrop(), Some(Backdrop::Image(name)));
}

#[test]
fn a_background_stacks_any_layers_with_their_own_settings_in_the_written_order() {
    use malakt_core::bots::{Fit, Layer, Scene, Tuning};
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let photo = store
        .add_custom_icon(&[b"\x89PNG\r\n\x1a\n".as_slice(), &[3; 16]].concat())
        .unwrap();
    let heart = store
        .add_custom_icon(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"/>"#)
        .unwrap();
    let text = format!(
        "fade:#FF4FA3, #ffd23f,angle=135  image:{photo},veil=0,fit=contain \
         sparkle:#fff,#ffd23f,count=300,size=18-4,speed=1.5 sparkle:count=100000,shape=heart,alpha=1 \
         fall:#ffb3d9,shape={heart},angle=160,size=5000 vivid"
    );
    let saved = store
        .update_ai_bot(
            &bot.id,
            &BotPatch {
                background: Some(Some(text)),
                ..Default::default()
            },
        )
        .unwrap();
    let key = format!(
        "fade:#ff4fa3,#ffd23f,angle=135 image:{photo},veil=0,fit=contain vivid \
         sparkle:#ffffff,#ffd23f,count=300,size=4-18,speed=1.5 sparkle:alpha=1,count=100000,shape=heart \
         fall:#ffb3d9,angle=160,size=5000,shape={heart}"
    );
    assert_eq!(saved.background.as_deref(), Some(key.as_str()));
    assert_eq!(store.ai_bot(&bot.id).unwrap(), saved);
    let scene = saved.scene();
    assert!(scene.vivid);
    assert_eq!(
        scene.layers[1],
        Layer::Paint(
            Backdrop::Image(photo.clone()),
            Tuning {
                veil: Some(0.),
                fit: Some(Fit::Contain),
                ..Default::default()
            }
        )
    );
    assert_eq!(
        scene.layers[2],
        Layer::Motion(
            Effect::Sparkle,
            vec![0xffffff, 0xffd23f],
            Tuning {
                count: Some(300),
                size: Some((4., 18.)),
                speed: Some(1.5),
                ..Default::default()
            }
        )
    );
    assert_eq!(scene.layers.len(), 5);
    assert_eq!(Scene::parse(&key).unwrap(), scene);
    assert_eq!(scene.key().as_deref(), Some(key.as_str()));
    assert_eq!(saved.custom_images(), [photo, heart]);
    assert_eq!(
        saved.backdrop(),
        Some(Backdrop::Fade(vec![0xff4fa3, 0xffd23f]))
    );
    assert_eq!(
        saved.backdrop_style(),
        BackdropStyle {
            vivid: true,
            effects: Effects::from([Effect::Sparkle, Effect::Fall])
        }
    );
    let again = store
        .update_ai_bot(
            &bot.id,
            &BotPatch {
                background: Some(Some(key.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(again, saved);
}

#[test]
fn bubble_colors_are_saved_in_one_spelling_and_read_per_speaker_and_theme() {
    use malakt_core::bots::{BubbleLook, Bubbles, Speaker};
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let mut set = |text: &str| {
        store
            .update_ai_bot(
                &bot.id,
                &BotPatch {
                    bubbles: Some(Some(text.into())),
                    ..Default::default()
                },
            )
            .map(|bot| (bot.bubbles.clone(), bot.bubbles()))
    };
    let (saved, read) = set(
        " me.dark: text=#FFF  bot: #FFE4F0 , #8a1f5c, #f8c, alpha=0.8 me:fill=#d6409f bot.dark:fill=#4a1d33,text=#ffd6e8 ",
    )
    .unwrap();
    assert_eq!(
        saved.as_deref(),
        Some(
            "bot:fill=#ffe4f0,alpha=0.8,text=#8a1f5c,border=#ff88cc \
             bot.dark:fill=#4a1d33,text=#ffd6e8 me:fill=#d6409f me.dark:text=#ffffff"
        )
    );
    assert_eq!(
        read.look(Speaker::Bot, false),
        BubbleLook {
            fill: Some(0xffe4f0),
            alpha: Some(0.8),
            text: Some(0x8a1f5c),
            border: Some(0xff88cc),
        }
    );
    assert_eq!(
        read.look(Speaker::Bot, true),
        BubbleLook {
            fill: Some(0x4a1d33),
            alpha: Some(0.8),
            text: Some(0xffd6e8),
            border: Some(0xff88cc),
        }
    );
    assert_eq!(read.look(Speaker::Me, false), BubbleLook::filled(0xd6409f));
    assert_eq!(
        read.look(Speaker::Me, true),
        BubbleLook {
            text: Some(0xffffff),
            ..BubbleLook::filled(0xd6409f)
        }
    );
    assert_eq!(set(saved.as_deref().unwrap()).unwrap().0, saved);
    let chosen = read.with(Speaker::Bot, BubbleLook::filled(0x30a46c));
    assert_eq!(
        chosen.key().as_deref(),
        Some("bot:fill=#30a46c me:fill=#d6409f me.dark:text=#ffffff")
    );
    assert_eq!(
        chosen.look(Speaker::Bot, true),
        BubbleLook::filled(0x30a46c)
    );
    assert_eq!(set("").unwrap(), (None, Bubbles::default()));
    assert_eq!(
        set("bot:alpha=1.5").unwrap().0.as_deref(),
        Some("bot:alpha=1.5")
    );
}

#[test]
fn a_background_keeps_the_text_color_between_its_layers_and_its_shadow() {
    use malakt_core::bots::Scene;
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let saved = store
        .update_ai_bot(
            &bot.id,
            &BotPatch {
                background: Some(Some(
                    "shadow:alpha=0.4 text:#FFF lines:#2f3a55 vivid".into(),
                )),
                ..Default::default()
            },
        )
        .unwrap();
    let key = "lines:#2f3a55 vivid text:#ffffff shadow:alpha=0.4";
    assert_eq!(saved.background.as_deref(), Some(key));
    assert_eq!(store.ai_bot(&bot.id).unwrap(), saved);
    let scene = saved.scene();
    assert_eq!(scene.text, Some(0xffffff));
    assert_eq!(Scene::parse(key).unwrap(), scene);
    assert_eq!(
        scene.clone().with_text(Some(0x000000)).key().as_deref(),
        Some("lines:#2f3a55 vivid text:#000000 shadow:alpha=0.4")
    );
    assert_eq!(
        scene.with_text(None).key().as_deref(),
        Some("lines:#2f3a55 vivid shadow:alpha=0.4")
    );
}

#[test]
fn a_background_keeps_the_text_shadow_after_its_layers() {
    use malakt_core::bots::{Scene, Shadow};
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    let saved = store
        .update_ai_bot(
            &bot.id,
            &BotPatch {
                background: Some(Some(
                    "shadow:#FFF,blur=5,alpha=0.4,width=1 lines:#2f3a55 vivid".into(),
                )),
                ..Default::default()
            },
        )
        .unwrap();
    let key = "lines:#2f3a55 vivid shadow:#ffffff,alpha=0.4,width=1,blur=5";
    assert_eq!(saved.background.as_deref(), Some(key));
    assert_eq!(store.ai_bot(&bot.id).unwrap(), saved);
    let scene = saved.scene();
    let shadow = Shadow {
        color: Some(0xffffff),
        alpha: Some(0.4),
        width: Some(1.),
        blur: Some(5.),
    };
    assert_eq!(scene.shadow, Some(shadow.clone()));
    assert_eq!(Scene::parse(key).unwrap(), scene);
    assert_eq!(
        scene
            .clone()
            .with_shadow(Shadow::default())
            .key()
            .as_deref(),
        Some("lines:#2f3a55 vivid")
    );
    assert_eq!(
        scene
            .clone()
            .with_shadow(Shadow {
                color: None,
                ..shadow
            })
            .key()
            .as_deref(),
        Some("lines:#2f3a55 vivid shadow:alpha=0.4,width=1,blur=5")
    );
    assert_eq!(scene.with_base(None).key().as_deref(), None);
}

#[test]
fn plugin_background_keeps_effects_and_is_not_an_image_file() {
    use malakt_core::bots::Scene;
    let key = "plugin:q7xk2mvp/k3vn8rtc";
    let scene = Scene::parse(&format!("{key} vivid sparkle text:#abcdef")).unwrap();
    assert_eq!(scene.backdrop(), Some(Backdrop::Plugin(key.into())));
    assert!(scene.images().is_empty());
    assert_eq!(Scene::parse(&scene.key().unwrap()).unwrap(), scene);
    assert_eq!(
        scene.still().key().unwrap(),
        format!("{key} vivid text:#abcdef")
    );
    assert!(Scene::parse("plugin:q7xk2mvp/../k3vn8rtc").is_err());
}

#[test]
fn deleting_a_bot_keeps_the_memories_and_routines_of_the_others_and_undo_brings_its_own_back() {
    use malakt_core::repeat::Rule;

    let mut store = Store::open_in_memory().unwrap();
    let first = store.main_ai_bot().unwrap();
    let a = store.create_ai_bot("q7xk2mvp", "").unwrap();
    let b = store.create_ai_bot("b3lw9ztd", "").unwrap();
    store.remember_ai_bot(&a.id, "名前はまだ無い").unwrap();
    store
        .remember_ai_bot(&a.id, "どこで生れたかとんと見当がつかぬ")
        .unwrap();
    let b = store
        .remember_ai_bot(&b.id, "薄暗いじめじめした所")
        .unwrap();
    let rule = Rule::weekly("2026-11-30");
    let now = "2026-11-27 12:00";
    let routine_first = store
        .create_routine(None, Some(&first.id), "r5nc8hay", Some(&rule), now)
        .unwrap();
    let routine_a = store
        .create_routine(None, Some(&a.id), "m8fd2kqo", Some(&rule), now)
        .unwrap();
    let routine_b = store
        .create_routine(None, Some(&b.id), "k4xw7vzt", Some(&rule), now)
        .unwrap();
    let names = |store: &Store| -> Vec<String> {
        store
            .all_routines()
            .unwrap()
            .into_iter()
            .map(|r| r.name)
            .collect()
    };
    assert_eq!(names(&store), ["r5nc8hay", "m8fd2kqo", "k4xw7vzt"]);

    let b = store.set_main_ai_bot(&b.id).unwrap();
    assert_eq!(store.ai_bot_or_main(None).unwrap(), b);
    let a_before = store.ai_bot(&a.id).unwrap();

    store.undo_mark().unwrap();
    store.delete_ai_bot(&a.id).unwrap();
    store.undo_mark().unwrap();
    assert_eq!(store.ai_bots().unwrap(), vec![first.clone(), b.clone()]);
    assert_eq!(
        store.ai_bot(&b.id).unwrap().memories().collect::<Vec<_>>(),
        ["薄暗いじめじめした所"]
    );
    assert_eq!(names(&store), ["r5nc8hay", "k4xw7vzt"]);
    assert!(store.routine(&routine_a.id).is_err());
    assert_eq!(store.routine(&routine_b.id).unwrap().bot_id, b.id);
    assert_eq!(store.routine(&routine_first.id).unwrap().bot_id, first.id);
    assert_eq!(store.ai_bot_or_main(Some(&a.id)).unwrap(), b);
    assert_eq!(store.ai_bot_or_main(None).unwrap(), b);

    assert!(store.undo().unwrap());
    assert_eq!(
        store.ai_bots().unwrap(),
        vec![first.clone(), a_before.clone(), b.clone()]
    );
    assert_eq!(store.ai_bot(&a.id).unwrap(), a_before);
    assert_eq!(
        store.ai_bot(&a.id).unwrap().memories().collect::<Vec<_>>(),
        ["名前はまだ無い", "どこで生れたかとんと見当がつかぬ"]
    );
    assert_eq!(names(&store), ["r5nc8hay", "m8fd2kqo", "k4xw7vzt"]);
    assert_eq!(store.routine(&routine_a.id).unwrap().bot_id, a.id);
    assert_eq!(store.ai_bot_or_main(None).unwrap(), b);
}

#[test]
fn a_text_shadow_is_off_until_it_is_written_and_stays_off_until_it_is_turned_on() {
    use malakt_core::bots::Shadow;

    assert_eq!(Shadow::default().strength(), 0.);
    for written in [
        Shadow {
            color: Some(0xffffff),
            ..Shadow::default()
        },
        Shadow {
            width: Some(3.),
            ..Shadow::default()
        },
        Shadow {
            blur: Some(4.),
            ..Shadow::default()
        },
    ] {
        assert_eq!(written.strength(), 1., "{written:?}");
        assert_eq!(written.faded(0.).strength(), 0., "{written:?}");
        assert_eq!(written.faded(1.), written, "{written:?}");
    }
    let on = Shadow::default().faded(1.);
    assert_eq!(on.key(), "shadow:alpha=1");
    assert_eq!(on.faded(0.), Shadow::default());
    let widened = Shadow::default().styled(|shadow| shadow.width = Some(3.));
    assert_eq!(widened.key(), "shadow:width=3");
    assert_eq!(widened.styled(|shadow| shadow.width = None), on);
}

#[test]
fn two_windows_remember_on_one_bot_and_a_bot_deleted_in_the_other_keeps_every_memory_after_reopen()
{
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t6gy2sfd");
    let mut here = Store::open(&path).unwrap();
    let mut there = Store::open(&path).unwrap();
    let a = here.create_ai_bot("q7xk2mvp", "").unwrap();
    let b = here.create_ai_bot("b3lw9ztd", "").unwrap();
    here.remember_ai_bot(&a.id, "名前はまだ無い").unwrap();
    assert_eq!(
        there.ai_bot(&a.id).unwrap().memories().collect::<Vec<_>>(),
        ["名前はまだ無い"]
    );
    there
        .remember_ai_bot(&a.id, "どこで生れたかとんと見当がつかぬ")
        .unwrap();
    here.remember_ai_bot(&a.id, "薄暗いじめじめした所").unwrap();
    there.delete_ai_bot(&b.id).unwrap();
    drop(here);
    drop(there);
    let s = Store::open(&path).unwrap();
    let names: Vec<String> = s.ai_bots().unwrap().into_iter().map(|b| b.name).collect();
    assert_eq!(names, [s.main_ai_bot().unwrap().name, "q7xk2mvp".into()]);
    assert_eq!(
        s.ai_bot(&a.id).unwrap().memories().collect::<Vec<_>>(),
        [
            "名前はまだ無い",
            "どこで生れたかとんと見当がつかぬ",
            "薄暗いじめじめした所"
        ]
    );
    assert!(s.ai_bot(&b.id).is_err());
}

#[test]
fn a_bot_with_its_memories_and_routine_is_exported_and_read_into_another_store_and_goes_on() {
    use malakt_core::repeat::Rule;

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("w2pn7cxe.zip");
    let mut from = Store::open_in_memory().unwrap();
    let a = from.create_ai_bot("q7xk2mvp", "").unwrap();
    from.remember_ai_bot(&a.id, "名前はまだ無い").unwrap();
    let a = from
        .remember_ai_bot(&a.id, "どこで生れたかとんと見当がつかぬ")
        .unwrap();
    let rule = Rule::weekly("2026-11-30");
    let routine = from
        .create_routine(
            None,
            Some(&a.id),
            "m8fd2kqo",
            Some(&rule),
            "2026-11-27 12:00",
        )
        .unwrap();
    malakt_core::archive::export_to_path(&from, &file).unwrap();
    drop(from);

    let path = dir.path().join("j4ld8uqr");
    let mut to = Store::open(&path).unwrap();
    malakt_core::archive::import_from_path(&mut to, &file).unwrap();
    assert_eq!(to.ai_bot(&a.id).unwrap(), a);
    assert_eq!(to.routine(&routine.id).unwrap().bot_id, a.id);
    to.remember_ai_bot(&a.id, "薄暗いじめじめした所").unwrap();
    drop(to);

    let to = Store::open(&path).unwrap();
    assert_eq!(
        to.ai_bot(&a.id).unwrap().memories().collect::<Vec<_>>(),
        [
            "名前はまだ無い",
            "どこで生れたかとんと見当がつかぬ",
            "薄暗いじめじめした所"
        ]
    );
    assert_eq!(to.routine(&routine.id).unwrap().name, "m8fd2kqo");
}

#[test]
fn a_bot_deleted_in_one_window_is_not_brought_back_by_a_memory_added_in_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("n3ua9xkb");
    let mut here = Store::open(&path).unwrap();
    let mut there = Store::open(&path).unwrap();
    let a = here.create_ai_bot("q7xk2mvp", "").unwrap();
    let main = here.main_ai_bot().unwrap();
    there.delete_ai_bot(&a.id).unwrap();
    assert!(here.remember_ai_bot(&a.id, "名前はまだ無い").is_err());
    assert_eq!(here.ai_bot_or_main(Some(&a.id)).unwrap(), main);
    drop(here);
    drop(there);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.ai_bots().unwrap(), [main]);
    assert!(s.ai_bot(&a.id).is_err());
}
