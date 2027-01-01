use malakt_core::chats::{self, Marks, Row, ThreadInfo, ThreadOf, Turn};
use malakt_core::Store;
use serde_json::{json, Value};

fn store() -> Store {
    Store::open_in_memory().unwrap()
}

fn read(s: &Store, key: &str) -> Value {
    serde_json::from_str(&s.setting(key).unwrap().unwrap()).unwrap()
}

fn index_on_pc() -> Value {
    json!({"current": "q7xk2m", "chats": [
        {"id": "q7xk2m", "title": "吾輩は猫である。", "task": "t4hz9w", "bot": "b8nq3v",
         "comment": null, "updated": 7, "preview": "名前はまだ無い。"},
        {"id": "p3v8rk", "title": "h8mk45", "task": null, "bot": null,
         "comment": "c5drx9", "updated": 3, "preview": ""},
    ]})
}

#[test]
fn an_index_saved_on_the_pc_is_read_and_saved_back_the_same() {
    let mut s = store();
    s.set_setting("ai.chats", Some(&index_on_pc().to_string()))
        .unwrap();
    let index = chats::index(&s).unwrap();
    assert_eq!(index.chats[0].task.as_deref(), Some("t4hz9w"));
    chats::save_index(&mut s, &index).unwrap();
    assert_eq!(read(&s, "ai.chats"), index_on_pc());
}

#[test]
fn a_row_saved_on_the_phone_or_in_the_terminal_is_read() {
    let mut s = store();
    let saved = json!({"current": null, "chats": [
        {"id": "q7xk2m", "title": "w8jv94", "task": null, "bot": "b8nq3v", "comment": null,
         "updated": 9, "preview": "z4w9tn", "model": "m2x7", "elapsed": 1200},
        {"id": "p3v8rk", "title": "h8mk45", "bot": "b8nq3v", "updated": 3, "preview": "k3"},
    ]});
    s.set_setting("ai.chats", Some(&saved.to_string())).unwrap();
    let index = chats::index(&s).unwrap();
    assert_eq!(index.chats[1].title, "h8mk45");
    assert_eq!(index.chats[1].task, None);
    chats::save_index(&mut s, &index).unwrap();
    assert_eq!(read(&s, "ai.chats")["chats"][0], saved["chats"][0]);
}

#[test]
fn a_chat_that_went_on_moves_to_the_top_and_keeps_its_title() {
    let mut s = store();
    let row = |id: &str, title: &str, updated| Row {
        id: id.into(),
        title: title.into(),
        updated,
        preview: format!("{updated}"),
        ..Row::default()
    };
    chats::touch(&mut s, row("q7xk2m", "w8jv94", 1)).unwrap();
    chats::touch(&mut s, row("p3v8rk", "h8mk45", 2)).unwrap();
    chats::touch(&mut s, row("q7xk2m", "c5drx9", 3)).unwrap();
    let index = chats::index(&s).unwrap();
    assert_eq!(index.current.as_deref(), Some("q7xk2m"));
    let told = index.chats.iter().map(|c| (&*c.title, &*c.preview));
    assert_eq!(told.collect::<Vec<_>>(), [("w8jv94", "3"), ("h8mk45", "2")]);
}

#[test]
fn turns_saved_before_are_read_and_saved_back_the_same() {
    let turns = json!([
        {"k": "files", "files": [{"name": "q7.png", "mime": "image/png", "kind": "image",
                                  "size": 3, "hash": "x2", "path": "/q7/x2"}]},
        {"k": "user", "t": "吾輩は猫である。"},
        {"k": "assistant", "t": "", "calls": [{"id": "c1", "name": "get_task", "args": {"id": "t4"}}],
         "raw": {"wire": "Messages", "v": [{"type": "thinking", "signature": "s9"}]}},
        {"k": "tool", "id": "c1", "name": "get_task", "t": "h8mk45", "e": false},
        {"k": "assistant", "t": "名前はまだ無い。", "calls": []},
    ]);
    let read: Vec<Turn> = chats::turns(&json!({"turns": turns})).collect();
    assert_eq!(json!(read), turns);
}

#[test]
fn turns_saved_on_the_phone_are_read() {
    let chat = json!({"turns": [
        {"k": "user", "t": "k3", "at": 1},
        {"k": "assistant", "t": "k5", "at": 2, "model": "m2x7", "elapsed": 1},
    ]});
    let read: Vec<Turn> = chats::turns(&chat).collect();
    let said = Turn::Assistant {
        text: "k5".into(),
        calls: Vec::new(),
        raw: None,
    };
    assert_eq!(read, [Turn::User { text: "k3".into() }, said]);
}

#[test]
fn turns_are_kept_from_the_first_ask() {
    let chat = json!({"turns": [{"k": "assistant", "t": "k5"}, {"k": "user", "t": "k3"}]});
    let turns: Vec<Turn> = chats::turns(&chat).collect();
    assert_eq!(chats::from_first_ask(&turns), &turns[1..]);
    assert!(chats::from_first_ask(&turns[..1]).is_empty());
}

#[test]
fn the_marks_of_an_item_are_read_and_saved_back_the_same() {
    let item = json!({"k": "user", "t": "k3", "at": 5, "span": [1, 4], "ed": true, "un": true,
        "from": "p3v8rk", "r": [{"e": "👍", "bot": false}, {"e": "🎉", "bot": true}]});
    let mut plain = json!({"k": "user", "t": "k3"});
    Marks::of(&item).put(&mut plain);
    assert_eq!(plain, item);
    let mut bare = json!({"k": "user", "t": "k3"});
    Marks::of(&bare.clone()).put(&mut bare);
    assert_eq!(bare, json!({"k": "user", "t": "k3"}));
}

#[test]
fn a_title_is_the_first_line_asked_or_the_first_file() {
    let file = json!({"k": "files", "f": [{"name": "q7.png"}]});
    let asked = json!({"k": "user", "t": "w8jv94\nh8mk45"});
    assert_eq!(chats::title([&file, &asked]), "w8jv94");
    assert_eq!(chats::title([&file]), "q7.png");
    assert_eq!(chats::title::<Value>([]), "新しいチャット");
    let long = json!({"k": "user", "t": "猫".repeat(41)});
    assert_eq!(chats::title([&long]), format!("{}…", "猫".repeat(40)));
}

#[test]
fn a_preview_is_the_first_line_of_what_was_said_last() {
    let items = [
        json!({"k": "user", "t": "w8jv94"}),
        json!({"k": "assistant", "t": "\n h8mk45 \nc5drx9"}),
        json!({"k": "error", "t": "mv83bz"}),
    ];
    assert_eq!(chats::preview(items.iter()), "h8mk45");
    assert_eq!(chats::preview(items[..1].iter()), "w8jv94");
}

#[test]
fn deleting_a_chat_takes_its_threads_with_it() {
    let mut s = store();
    s.set_setting("ai.chats", Some(&index_on_pc().to_string()))
        .unwrap();
    for (id, of) in [("r1", "q7xk2m"), ("r2", "p3v8rk")] {
        let thread = ThreadInfo {
            id: id.into(),
            of: ThreadOf {
                chat: of.into(),
                at: 2,
                root: None,
            },
            bot: None,
            replies: 1,
            updated: 4,
            failed: false,
        };
        chats::put_thread(&mut s, thread).unwrap();
    }
    for id in ["q7xk2m", "p3v8rk", "r1", "r2"] {
        chats::save(&mut s, id, &json!({"id": id})).unwrap();
    }
    let gone = chats::delete(&mut s, "q7xk2m").unwrap();
    assert_eq!(gone.iter().map(|t| &*t.id).collect::<Vec<_>>(), ["r1"]);
    assert_eq!(
        s.setting_keys("ai.chat.*").unwrap(),
        ["ai.chat.p3v8rk", "ai.chat.r2"]
    );
    assert_eq!(chats::load(&s, "r2").unwrap(), Some(json!({"id": "r2"})));
    assert_eq!(
        read(&s, "ai.threads"),
        json!([{"id": "r2", "of": {"chat": "p3v8rk", "at": 2}, "bot": null,
                "replies": 1, "updated": 4, "failed": false}])
    );
    let index = chats::index(&s).unwrap();
    assert_eq!((index.current, index.chats.len()), (None, 1));
}

#[test]
fn chats_are_the_same_after_the_store_is_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m5zx82");
    let chat = json!({"id": "q7xk2m", "turns": [{"k": "user", "t": "吾輩は猫である。"}]});
    let mut s = Store::open(&path).unwrap();
    s.set_setting("ai.chats", Some(&index_on_pc().to_string()))
        .unwrap();
    chats::save(&mut s, "q7xk2m", &chat).unwrap();
    drop(s);
    for _ in 0..2 {
        let s = Store::open(&path).unwrap();
        chats::index(&s).unwrap();
        chats::threads(&s).unwrap();
        assert_eq!(chats::load(&s, "q7xk2m").unwrap(), Some(chat.clone()));
        assert_eq!(read(&s, "ai.chats"), index_on_pc());
        assert_eq!(s.setting("ai.threads").unwrap(), None);
    }
}

#[test]
fn a_chat_that_goes_on_keeps_what_another_window_saved_since() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m5zx82");
    let row = |id: &str, bot: &str, updated| Row {
        id: id.into(),
        title: id.into(),
        bot: Some(bot.into()),
        updated,
        ..Row::default()
    };
    let mut here = Store::open(&path).unwrap();
    let mut there = Store::open(&path).unwrap();
    chats::touch(&mut here, row("q7xk2m", "b8nq3v", 1)).unwrap();
    assert_eq!(chats::index(&here).unwrap().chats.len(), 1);
    chats::touch(&mut there, row("p3v8rk", "c5drx9", 2)).unwrap();
    chats::touch(&mut here, row("q7xk2m", "b8nq3v", 3)).unwrap();
    let index = chats::index(&there).unwrap();
    let told = index.chats.iter().map(|c| (&*c.id, c.bot.as_deref()));
    assert_eq!(
        told.collect::<Vec<_>>(),
        [("q7xk2m", Some("b8nq3v")), ("p3v8rk", Some("c5drx9"))]
    );
}

#[test]
fn deleting_one_of_three_chats_keeps_the_others_in_order_after_the_store_is_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("w5tq18");
    let row = |id: &str, updated| Row {
        id: id.into(),
        title: id.into(),
        updated,
        preview: format!("{updated}"),
        ..Row::default()
    };
    let ids = |index: &chats::Index| index.chats.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    let mut s = Store::open(&path).unwrap();
    chats::touch(&mut s, row("q7xk2m", 1)).unwrap();
    chats::touch(&mut s, row("p3v8rk", 2)).unwrap();
    chats::touch(&mut s, row("c5drx9", 3)).unwrap();
    for id in ["q7xk2m", "p3v8rk", "c5drx9"] {
        chats::save(&mut s, id, &json!({"id": id})).unwrap();
    }
    assert_eq!(
        ids(&chats::index(&s).unwrap()),
        ["c5drx9", "p3v8rk", "q7xk2m"]
    );
    chats::delete(&mut s, "p3v8rk").unwrap();
    assert_eq!(ids(&chats::index(&s).unwrap()), ["c5drx9", "q7xk2m"]);
    drop(s);
    let s = Store::open(&path).unwrap();
    assert_eq!(ids(&chats::index(&s).unwrap()), ["c5drx9", "q7xk2m"]);
    assert_eq!(chats::load(&s, "p3v8rk").unwrap(), None);
    assert_eq!(
        chats::load(&s, "q7xk2m").unwrap(),
        Some(json!({"id": "q7xk2m"}))
    );
    assert_eq!(
        chats::load(&s, "c5drx9").unwrap(),
        Some(json!({"id": "c5drx9"}))
    );
}

#[test]
fn a_chat_saved_in_one_window_while_another_deletes_a_chat_keeps_the_rest_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("k8rb3wnf");
    let row = |id: &str, updated| Row {
        id: id.into(),
        title: id.into(),
        updated,
        preview: format!("{updated}"),
        ..Row::default()
    };
    let mut here = Store::open(&path).unwrap();
    let mut there = Store::open(&path).unwrap();
    chats::touch(&mut here, row("q7xk2m", 1)).unwrap();
    chats::touch(&mut here, row("p3v8rk", 2)).unwrap();
    chats::save(&mut here, "q7xk2m", &json!({"id": "q7xk2m", "turns": []})).unwrap();
    chats::save(&mut here, "p3v8rk", &json!({"id": "p3v8rk", "turns": []})).unwrap();
    chats::delete(&mut there, "p3v8rk").unwrap();
    let talked = json!({"id": "q7xk2m", "turns": [{"k": "user", "t": "名前はまだ無い。"}]});
    chats::save(&mut here, "q7xk2m", &talked).unwrap();
    chats::touch(&mut here, row("q7xk2m", 3)).unwrap();
    let ids = |index: &chats::Index| index.chats.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    let index = chats::index(&there).unwrap();
    assert_eq!(ids(&index), ["q7xk2m"]);
    assert_eq!(index.current.as_deref(), Some("q7xk2m"));
    assert_eq!(chats::load(&there, "p3v8rk").unwrap(), None);
    assert_eq!(chats::load(&there, "q7xk2m").unwrap(), Some(talked.clone()));
    drop(here);
    drop(there);
    let s = Store::open(&path).unwrap();
    assert_eq!(ids(&chats::index(&s).unwrap()), ["q7xk2m"]);
    assert_eq!(chats::load(&s, "q7xk2m").unwrap(), Some(talked));
    assert_eq!(chats::load(&s, "p3v8rk").unwrap(), None);
}
