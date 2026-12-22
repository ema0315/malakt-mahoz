use malakt_core::{bots::BotPatch, peer::Selection, Scope, Store, TaskDraft};
use malakt_mobile::Client;
use serde_json::{json, Value};
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn call(client: &mut Client, req: Value) -> Value {
    let res: Value = serde_json::from_str(&client.call(&req.to_string())).unwrap();
    assert!(res.get("error").is_none(), "{res}");
    res
}

fn act(client: &mut Client, mut req: Value) -> Value {
    req["op"] = json!("act");
    call(client, req)
}

fn kept(path: &Path) -> Value {
    let store = Store::open(path).unwrap();
    let tasks = store.tasks(Scope::All, &Default::default()).unwrap();
    let mut bots = store.ai_bots().unwrap();
    bots.sort_by(|a, b| a.id.cmp(&b.id));
    let tasks: Vec<Value> = tasks
        .iter()
        .map(|t| {
            json!([
                t.id,
                t.title,
                t.description,
                t.status,
                t.due,
                t.workspace_id
            ])
        })
        .collect();
    let workspaces: Vec<Value> = store
        .workspaces()
        .unwrap()
        .iter()
        .map(|w| json!([w.id, w.name]))
        .collect();
    let bots: Vec<Value> = bots
        .iter()
        .map(|b| json!([b.id, b.name, b.instructions]))
        .collect();
    json!({"tasks":tasks,"workspaces":workspaces,"bots":bots})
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
    let target = root.path().join("p5yer8");
    let mut a = Client::open(&path).unwrap();
    let mut b = Client::open(&target).unwrap();
    let space = act(&mut a, json!({"act":"new_workspace"}))["id"].clone();
    act(
        &mut a,
        json!({"act":"rename_workspace","id":space,"text":"23bl4yr"}),
    );
    let task = act(
        &mut a,
        json!({"act":"add_task","scope":space,"title":"吾輩は猫である。"}),
    )["id"]
        .clone();
    act(
        &mut a,
        json!({"act":"description","id":task,"text":"r2a79g".repeat(12000)}),
    );
    act(
        &mut a,
        json!({"act":"status","id":task,"status":"in_process"}),
    );
    let before = kept(&path);
    drop(a);
    let mut a = Client::open(&path).unwrap();
    assert_eq!(before, kept(&path));
    let bot = act(&mut b, json!({"act":"new_bot"}))["id"].clone();
    for (key, value) in [("name", "mt2e58"), ("instructions", "rc0q35")] {
        act(
            &mut b,
            json!({"act":"put","kind":"bot","id":bot,"key":key,"value":value}),
        );
    }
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
    assert_eq!(kept(&target)["tasks"], json!([]));
    call(&mut b, json!({"op":"approve","code":code}));
    assert!(wait(&mut a, "changes").as_array().unwrap().len() >= 2);
    assert!(wait(&mut b, "changes").as_array().unwrap().len() >= 3);
    call(&mut a, json!({"op":"apply","choices":[]}));
    call(&mut b, json!({"op":"apply","choices":[]}));
    let both = kept(&path);
    assert_eq!(both, kept(&target));
    act(
        &mut b,
        json!({"act":"status","id":task,"status":"completed"}),
    );
    assert_eq!(kept(&target)["tasks"][0][3], "completed");
    drop(a);
    Client::open(&path).unwrap();
    assert_eq!(both, kept(&path));
}

#[test]
fn work_requires_approval_and_transfers_linked_tasks_and_comments_over_the_pairing_channel() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("us4qcv");
    let target = root.path().join("nz3h64");
    let mut store = Store::open(&path).unwrap();
    let t = store
        .create_task(None, &TaskDraft::titled("吾輩は猫である。"))
        .unwrap();
    let comment = store.add_comment(&t.id, None, "名前はまだ無い。").unwrap();
    let mut child = TaskDraft::titled("p6abs7");
    child.parent_id = Some(t.id.clone());
    let second = store.create_task(None, &child).unwrap();
    drop(store);
    let mut a = Client::open(&path).unwrap();
    let mut b = Client::open(&target).unwrap();
    let host = call(
        &mut a,
        json!({"op":"start","address":"127.0.0.1:0","listen":true,"selection":"work"}),
    );
    call(
        &mut b,
        json!({"op":"start","address":host["address"],"listen":false,"selection":"work"}),
    );
    let code = wait(&mut a, "code");
    assert_eq!(code, wait(&mut b, "code"));
    call(&mut a, json!({"op":"approve","code":code}));
    call(&mut b, json!({"op":"approve","code":code}));
    assert!(!wait(&mut b, "changes").as_array().unwrap().is_empty());
    assert_eq!(kept(&target)["tasks"], json!([]));
    call(&mut b, json!({"op":"apply","choices":[]}));
    drop(b);
    let store = Store::open(target).unwrap();
    assert_eq!(store.task(&second.id).unwrap().parent_id, Some(t.id));
    assert_eq!(store.comment(&comment.id).unwrap().body, "名前はまだ無い。");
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

#[test]
fn syncing_the_primary_workspace_preserves_local_memberships() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("v9km2gt");
    let mut pc = Store::open(&path).unwrap();
    let mut phone = Store::open_in_memory().unwrap();
    let home = pc.create_workspace(None, "f73kyp").unwrap().id;
    let second = pc.create_workspace(None, "xb8f3q").unwrap().id;
    let third = pc.create_workspace(None, "zh52wk").unwrap().id;
    let id = pc
        .create_task(Some(&home), &TaskDraft::titled("nv2fg9"))
        .unwrap()
        .id;
    pc.link_task(&id, &second).unwrap();
    let before = pc.link_task(&id, &third).unwrap().linked_workspace_ids;
    let sync = |from: &mut Store, to: &mut Store| {
        let incoming = from.peer_packet(Selection::Tasks).unwrap();
        to.peer_packet(Selection::Tasks)
            .unwrap()
            .review(incoming)
            .unwrap()
            .apply(to, &[])
            .unwrap();
    };
    sync(&mut pc, &mut phone);
    assert!(phone.task(&id).unwrap().linked_workspace_ids.is_empty());
    phone.move_task(&id, None).unwrap();
    sync(&mut phone, &mut pc);
    drop(pc);
    let mut pc = Store::open(&path).unwrap();
    let task = pc.task(&id).unwrap();
    assert_eq!(task.workspace_id, None);
    assert_eq!(task.linked_workspace_ids, before);
    phone.move_task(&id, Some(&second)).unwrap();
    sync(&mut phone, &mut pc);
    let task = pc.task(&id).unwrap();
    assert_eq!(task.workspace_id, Some(second));
    assert_eq!(task.linked_workspace_ids, [third]);
}

#[test]
fn a_task_edit_keeps_desktop_priority_and_assignees() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ps8k4a");
    let mut pc = Store::open(&path).unwrap();
    let id = pc
        .create_task(None, &TaskDraft::titled("x6uh45"))
        .unwrap()
        .id;
    let mut client = Client::open(&path).unwrap();
    call(&mut client, json!({"op":"screen","view":"task","id":id}));
    let person = pc.create_person("vj7t2p", false).unwrap().id;
    let draft = TaskDraft {
        priority: 3,
        assignee_ids: vec![person.clone()],
        ..TaskDraft::titled("w8w7jg")
    };
    pc.update_task(&id, &draft).unwrap();
    act(&mut client, json!({"act":"title","id":id,"text":"8d4hgf"}));
    drop(client);
    drop(pc);
    let saved = Store::open(path).unwrap().task(&id).unwrap();
    assert_eq!(saved.title, "8d4hgf");
    assert_eq!(saved.priority, 3);
    assert_eq!(saved.assignee_ids, [person]);
}

#[test]
fn bot_edits_keep_what_the_desktop_remembered() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("xm75h2");
    let mut pc = Store::open(&path).unwrap();
    let id = pc.create_ai_bot("bc7x5a", "qa2ktr").unwrap().id;
    let mut client = Client::open(&path).unwrap();
    call(&mut client, json!({"op":"screen","view":"bot","id":id}));
    pc.remember_ai_bot(&id, "r8me5u").unwrap();
    for (key, value) in [("name", "d85gne"), ("instructions", "42fugk")] {
        act(
            &mut client,
            json!({"act":"put","kind":"bot","id":id,"key":key,"value":value}),
        );
    }
    drop(client);
    drop(pc);
    let saved = Store::open(path).unwrap().ai_bot(&id).unwrap();
    assert_eq!(saved.name, "d85gne");
    assert_eq!(saved.instructions, "42fugk");
    assert_eq!(saved.memory, "r8me5u");
}
