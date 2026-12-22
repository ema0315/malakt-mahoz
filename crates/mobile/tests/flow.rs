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
    assert_eq!(call(&mut b, json!({"op":"list"}))["tasks"], json!([]));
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
fn a_retried_task_edit_keeps_desktop_priority_and_assignees() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ps8k4a");
    let mut pc = Store::open(&path).unwrap();
    let id = pc
        .create_task(None, &TaskDraft::titled("x6uh45"))
        .unwrap()
        .id;
    let mut client = Client::open(&path).unwrap();
    let read = |c: &mut Client| call(c, json!({"op":"list"}))["tasks"][0].clone();
    let edit = |original: Value| {
        json!({"op":"task","id":id,"original":original,
        "title":"8d4hgf","description":"","status":"needs_action"})
    };
    let original = read(&mut client);
    let current = pc.update_task(&id, &TaskDraft::titled("w8w7jg")).unwrap();
    let response: Value = serde_json::from_str(&client.call(&edit(original).to_string())).unwrap();
    assert!(response["error"]
        .as_str()
        .unwrap()
        .contains("開き直してください"));
    assert_eq!(pc.task(&id).unwrap(), current);
    let refreshed = read(&mut client);
    let person = pc.create_person("vj7t2p", false).unwrap().id;
    let draft = TaskDraft {
        priority: 3,
        assignee_ids: vec![person.clone()],
        ..TaskDraft::from(&current)
    };
    pc.update_task(&id, &draft).unwrap();
    call(&mut client, edit(refreshed));
    drop(client);
    drop(pc);
    let saved = Store::open(path).unwrap().task(&id).unwrap();
    assert_eq!(saved.title, "8d4hgf");
    assert_eq!(saved.priority, 3);
    assert_eq!(saved.assignee_ids, [person]);
}

#[test]
fn bot_edits_recheck_instructions_and_keep_private_memory() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("xm75h2");
    let mut pc = Store::open(&path).unwrap();
    let id = pc.create_ai_bot("bc7x5a", "qa2ktr").unwrap().id;
    let mut client = Client::open(&path).unwrap();
    let read = |c: &mut Client| {
        call(c, json!({"op":"list"}))["bots"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == id)
            .unwrap()
            .clone()
    };
    let edit = |original: Value| {
        json!({"op":"bot","id":id,"original":original,
        "name":"d85gne","instructions":"42fugk"})
    };
    let original = read(&mut client);
    let current = pc
        .update_ai_bot(
            &id,
            &BotPatch {
                instructions: Some("rw2xz8".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let response: Value = serde_json::from_str(&client.call(&edit(original).to_string())).unwrap();
    assert!(response["error"]
        .as_str()
        .unwrap()
        .contains("開き直してください"));
    assert_eq!(pc.ai_bot(&id).unwrap(), current);
    let refreshed = read(&mut client);
    pc.remember_ai_bot(&id, "r8me5u").unwrap();
    call(&mut client, edit(refreshed));
    drop(client);
    drop(pc);
    let saved = Store::open(path).unwrap().ai_bot(&id).unwrap();
    assert_eq!(saved.name, "d85gne");
    assert_eq!(saved.instructions, "42fugk");
    assert_eq!(saved.memory, "r8me5u");
}

#[test]
fn a_sync_of_over_a_megabyte_goes_over_the_pairing_channel() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("q7xk2mvp");
    let target = root.path().join("k3vn8rtc");
    let description = "吾輩は猫である。".repeat(50_000);
    let mut draft = TaskDraft::titled("名前はまだ無い。");
    draft.description = description.clone();
    let task = Store::open(&path)
        .unwrap()
        .create_task(None, &draft)
        .unwrap();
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
    wait(&mut b, "changes");
    call(&mut b, json!({"op":"apply","choices":[]}));
    let store = Store::open(target).unwrap();
    assert_eq!(store.task(&task.id).unwrap().description, description);
}

#[test]
fn leaving_a_pairing_after_approving_ends_it_for_the_other_side() {
    let root = tempfile::tempdir().unwrap();
    let mut a = Client::open(root.path().join("q7xk2mvp")).unwrap();
    let mut b = Client::open(root.path().join("k3vn8rtc")).unwrap();
    let host = call(
        &mut a,
        json!({"op":"start","address":"127.0.0.1:0","listen":true,"selection":"tasks"}),
    );
    call(
        &mut b,
        json!({"op":"start","address":host["address"],"listen":false,"selection":"tasks"}),
    );
    let code = wait(&mut a, "code");
    assert_eq!(code, wait(&mut b, "code"));
    call(&mut a, json!({"op":"approve","code":code}));
    std::thread::sleep(Duration::from_millis(200));
    drop(a);
    std::thread::sleep(Duration::from_millis(200));
    call(&mut b, json!({"op":"approve","code":code}));
    let start = Instant::now();
    let reply = loop {
        let reply = b.call(r#"{"op":"poll"}"#);
        if reply != "{}" || start.elapsed() > Duration::from_secs(8) {
            break reply;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(reply.contains("error"), "{reply}");
}

#[test]
fn the_addresses_offered_for_pairing_leave_out_this_device_itself() {
    let root = tempfile::tempdir().unwrap();
    let mut a = Client::open(root.path().join("q7xk2mvp")).unwrap();
    let found = call(&mut a, json!({"op":"addresses"}));
    assert!(!found.to_string().contains("127.0.0.1"), "{found}");
}

#[test]
fn two_pair_commands_move_a_task_once_both_sides_answer_yes() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Child, Command, Stdio};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("q7xk2mvp");
    let target = root.path().join("k3vn8rtc");
    Store::open(&path)
        .unwrap()
        .create_task(None, &TaskDraft::titled("吾輩は猫である。"))
        .unwrap();
    drop(Store::open(&target).unwrap());
    let run = |db: &std::path::Path, side: &str, address: &str| -> Child {
        let mut child = Command::new(env!("CARGO_BIN_EXE_malakt-pair"))
            .arg(db)
            .args(["tasks", side, address])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"yes\nyes\n")
            .unwrap();
        child
    };
    let mut host = run(&path, "listen", "127.0.0.1:0");
    let mut shown = BufReader::new(host.stdout.take().unwrap());
    let mut first = String::new();
    shown.read_line(&mut first).unwrap();
    let address = first.split('"').nth(1).expect("address").to_owned();
    let mut guest = run(&target, "connect", &address);
    let mut said = String::new();
    guest
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    assert!(guest.wait().unwrap().success(), "{said}");
    shown.read_to_string(&mut first).unwrap();
    assert!(host.wait().unwrap().success(), "{first}");
    assert!(said.contains("この端末に反映しました"), "{said}");
    let tasks = Store::open(target).unwrap().all_tasks().unwrap();
    assert_eq!(tasks[0].title, "吾輩は猫である。");
}
