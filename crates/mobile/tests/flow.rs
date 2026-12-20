use malakt_core::{bots::BotPatch, peer::Selection, Store, TaskDraft};
use malakt_mobile::Client;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn call(client: &mut Client, req: Value) -> Value {
    let res: Value = serde_json::from_str(&client.call(&req.to_string())).unwrap();
    assert!(res.get("error").is_none(), "{res}");
    res
}

fn wait(client: &mut Client, key: &str) -> Value {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
        let event = call(client, json!({"op":"poll"}));
        if event.get(key).is_some() {
            return event[key].clone();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timeout");
}

#[test]
fn offline_then_connect_and_review_each_side() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("m8fr7g");
    let mut a = Client::open(&path).unwrap();
    let mut b = Client::open(root.path().join("p5yer8")).unwrap();
    let id =
        call(&mut a, json!({"op":"workspace","name":"23bl4yr"}))["workspaces"][0]["id"].clone();
    let before = call(
        &mut a,
        json!({"op":"task","title":"吾輩は猫である。","description":"r2a79g".repeat(12000),"workspace":id,"status":"in_process"}),
    );
    drop(a);
    let mut a = Client::open(&path).unwrap();
    assert_eq!(before, call(&mut a, json!({"op":"list"})));
    call(
        &mut b,
        json!({"op":"bot","name":"bd0x2f","instructions":"9vidt1"}),
    );
    let original = call(&mut b, json!({"op":"list"}))["bots"][0].clone();
    call(
        &mut b,
        json!({"op":"bot","name":"mt2e58","id":original["id"],"instructions":"rc0q35","original":original}),
    );
    call(&mut a, json!({"op":"addresses"}));
    let listen = json!({"op":"start","address":"127.0.0.1:0","listen":true,"selection":"profile"});
    call(&mut a, listen.clone());
    call(&mut a, json!({"op":"cancel"}));
    let host = call(&mut a, listen);
    call(
        &mut b,
        json!({"op":"start","address":host["address"],"listen":false,"selection":"profile"}),
    );
    let code = wait(&mut a, "code");
    assert_eq!(code, wait(&mut b, "code"));
    call(&mut a, json!({"op":"approve","code":code}));
    assert_eq!(call(&mut b, json!({"op":"list"}))["tasks"], json!([]));
    call(&mut b, json!({"op":"approve","code":code}));
    assert!(wait(&mut a, "changes").as_array().unwrap().len() >= 2);
    assert!(wait(&mut b, "changes").as_array().unwrap().len() >= 3);
    let ra = call(&mut a, json!({"op":"apply","choices":[]}));
    let rb = call(&mut b, json!({"op":"apply","choices":[]}));
    assert_eq!(ra, rb);
    let t = &rb["tasks"][0];
    call(
        &mut b,
        json!({"op":"task","id":t["id"],"title":t["title"],"description":t["description"],"status":"completed","original":t}),
    );
    assert_eq!(
        call(&mut b, json!({"op":"list"}))["tasks"][0]["status"],
        "completed"
    );
    drop(a);
    assert_eq!(
        ra,
        call(&mut Client::open(path).unwrap(), json!({"op":"list"}))
    );
}

#[test]
fn bot_only_is_a_projection_and_does_not_replace_local_memories() {
    let mut a = Store::open_in_memory().unwrap();
    let mut b = Store::open_in_memory().unwrap();
    a.create_task(None, &TaskDraft::titled("q5vn8ag")).unwrap();
    let id = a.create_ai_bot("n249mf", "j8r5ej").unwrap().id;
    a.remember_ai_bot(&id, "cu75gb").unwrap();
    let data = a.peer_packet(Selection::Bots).unwrap();
    let wire = serde_json::to_string(&data).unwrap();
    assert!(!wire.contains("cu75gb") && !wire.contains("q5vn8ag"));
    b.peer_packet(Selection::Bots)
        .unwrap()
        .review(data)
        .unwrap()
        .apply(&mut b, &[])
        .unwrap();
    b.remember_ai_bot(&id, "aws89q").unwrap();
    a.update_ai_bot(
        &id,
        &BotPatch {
            instructions: Some("mey3c2".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let review = b
        .peer_packet(Selection::Bots)
        .unwrap()
        .review(a.peer_packet(Selection::Bots).unwrap())
        .unwrap();
    assert_eq!(review.changes().len(), 1);
    review.apply(&mut b, &[]).unwrap();
    let bot = b.ai_bot(&id).unwrap();
    assert_eq!(
        (bot.memory.as_str(), bot.instructions.as_str()),
        ("aws89q", "mey3c2")
    );
    assert!(b.all_tasks().unwrap().is_empty());
}

#[test]
fn concurrent_fields_merge_and_overlaps_require_an_explicit_choice() {
    let mut a = Store::open_in_memory().unwrap();
    let mut b = Store::open_in_memory().unwrap();
    let root = a.create_workspace(None, "uj4cd8").unwrap();
    let ws = a.create_workspace(Some(&root.id), "6rp8we").unwrap();
    let id = a
        .create_task(Some(&ws.id), &TaskDraft::titled("m6q4zv"))
        .unwrap()
        .id;
    let select = Selection::Tasks;
    let take = |a: &mut Store, b: &mut Store| {
        b.peer_packet(select)
            .unwrap()
            .review(a.peer_packet(select).unwrap())
            .unwrap()
    };
    take(&mut a, &mut b).apply(&mut b, &[]).unwrap();
    assert_eq!(b.workspace(&ws.id).unwrap().parent_id, Some(root.id));
    a.set_task_status(&id, malakt_core::Status::Completed)
        .unwrap();
    b.update_task(&id, &TaskDraft::titled("k0x674")).unwrap();
    take(&mut a, &mut b).apply(&mut b, &[]).unwrap();
    take(&mut b, &mut a).apply(&mut a, &[]).unwrap();
    let t = a.task(&id).unwrap();
    assert_eq!(t.title, "k0x674");
    assert_eq!(t.status, malakt_core::Status::Completed);
    assert!(take(&mut a, &mut b).changes().is_empty());
    a.update_task(&id, &TaskDraft::titled("n8e9ze")).unwrap();
    b.update_task(&id, &TaskDraft::titled("6fbdhv")).unwrap();
    let r = take(&mut a, &mut b);
    assert!(r.changes().iter().any(|c| c.conflict));
    r.apply(&mut b, &[false]).unwrap();
    take(&mut b, &mut a).apply(&mut a, &[]).unwrap();
    assert_eq!(a.task(&id).unwrap().title, "6fbdhv");
    let pending = take(&mut a, &mut b);
    b.update_task(&id, &TaskDraft::titled("w9t8i3")).unwrap();
    assert!(pending.apply(&mut b, &[]).is_err());
    assert_eq!(b.task(&id).unwrap().title, "w9t8i3");
}
