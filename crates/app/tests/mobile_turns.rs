use std::{collections::BTreeSet, fs, path::PathBuf};

use malakt_core::Store;
use malakt_mahoz::ai::{
    item_json, AgentBatch, AgentJob, AgentRun, Item, JobState, RefKind, ShownFile, ShownRef,
    ThreadResult, ToolState,
};
use serde_json::{json, Value};

fn run() -> AgentRun {
    AgentRun {
        cli: "claude".into(),
        id: "fj48a6".into(),
        shell: String::new(),
        dir: String::new(),
        inner: None,
    }
}

fn after(item: &Item) -> Option<Item> {
    Some(match item {
        Item::User(_) => Item::Refs(vec![ShownRef {
            kind: RefKind::Task,
            id: "m5zg7q".into(),
            name: "k92cvb".into(),
        }]),
        Item::Refs(_) => Item::Files(vec![ShownFile {
            name: "b8nq3v.txt".into(),
            path: PathBuf::new(),
            image: false,
        }]),
        Item::Files(_) => Item::Made(vec![ShownFile {
            name: "p6wd2k.mp3".into(),
            path: PathBuf::new(),
            image: false,
        }]),
        Item::Made(_) => Item::Assistant("名前はまだ無い。".into()),
        Item::Assistant(_) => Item::Choices(vec!["y64ncr".into(), "rsv9ct".into()]),
        Item::Choices(_) => Item::Tool {
            summary: "q3w8rn".into(),
            state: ToolState::Done,
            tab: None,
        },
        Item::Tool { .. } => Item::Agent(run()),
        Item::Agent(_) => Item::AgentTalk {
            run: run(),
            prompt: "どこで生れたか".into(),
            reply: "とんと見当がつかぬ".into(),
        },
        Item::AgentTalk { .. } => Item::Agents(AgentBatch {
            id: "u3tq94".into(),
            jobs: vec![AgentJob {
                title: "xf84kn".into(),
                cli: "claude".into(),
                task: "m5zg7q".into(),
                state: JobState::Done,
                started: Some(0),
                ended: Some(5000),
                run: None,
            }],
        }),
        Item::Agents(_) => Item::Thread(ThreadResult {
            chat: "gz5shq".into(),
            title: "9afhv7".into(),
            reply: "薄暗いじめじめした所で".into(),
            error: None,
            ms: 4000,
            told: true,
        }),
        Item::Thread(_) => Item::Notice("f4tm8y".into()),
        Item::Notice(_) => Item::Error("mv83bz".into()),
        Item::Error(_) => return None,
    })
}

fn every_item() -> Vec<Item> {
    let first = Item::User("吾輩は猫である。".into());
    std::iter::successors(Some(first), after).collect()
}

fn phone_rows() -> Vec<(String, bool)> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("w4n9zt");
    let mut s = Store::open(&path).unwrap();
    let bot = s.main_ai_bot().unwrap().id;
    let id = malakt_core::model::new_id();
    let items: Vec<Value> = every_item().iter().map(item_json).collect();
    let chat = json!({"id":id,"bot":bot,"turns":[],"items":items});
    s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
        .unwrap();
    drop(s);
    let ask = json!({"op":"screen","view":"talk","bot":bot,"id":id});
    let told = malakt_mobile::request(path.to_str().unwrap(), &ask.to_string());
    let told: Value = serde_json::from_str(&told).unwrap();
    let rows = told["rows"].as_array();
    rows.unwrap_or_else(|| panic!("{told}"))
        .iter()
        .map(|row| {
            let kind = row["kind"].as_str().unwrap().to_owned();
            (kind, row["made"] == true)
        })
        .collect()
}

#[test]
fn every_row_of_a_desktop_chat_has_its_own_row_on_the_phone() {
    let rows = phone_rows();
    assert_eq!(rows.len(), every_item().len(), "{rows:?}");
    let different: BTreeSet<&(String, bool)> = rows.iter().collect();
    assert_eq!(different.len(), rows.len(), "{rows:?}");
}

#[test]
fn both_phones_draw_every_row_of_a_chat() {
    let mobile = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../mobile");
    let read = |files: [&str; 2]| files.map(|f| fs::read_to_string(mobile.join(f)).unwrap());
    let kotlin = "android/src/main/kotlin/app/malakt/mobile";
    let android = read([&format!("{kotlin}/Chat.kt"), &format!("{kotlin}/Turns.kt")]).concat();
    let ios = read(["ios/Chat.swift", "ios/Turns.swift"]).concat();
    let list = |source: &str, start: &str, end: char| {
        let from = source.split_once(start).unwrap().1;
        from.split_once(end).unwrap().0.to_owned()
    };
    let turned = list(&android, "val TURNS = setOf(", ')');
    let sorted = list(&ios, "static let kinds: Set<String> = [", ']');
    let missing: Vec<String> = phone_rows()
        .into_iter()
        .map(|(kind, _)| kind)
        .filter(|kind| kind != "bot")
        .flat_map(|kind| {
            let quoted = format!("\"{kind}\"");
            let on_android = android.contains(&format!("{quoted} ->"));
            let on_ios = ios.contains(&format!("case {quoted}")) || sorted.contains(&quoted);
            let own = ["me", "note", "tools"].contains(&kind.as_str());
            let sent = own || turned.contains(&quoted);
            [
                (!on_android || !sent).then(|| format!("Android: {kind}")),
                (!on_ios).then(|| format!("iPhone: {kind}")),
            ]
        })
        .flatten()
        .collect();
    assert!(missing.is_empty(), "スマホに描く所がない行: {missing:?}");
}
