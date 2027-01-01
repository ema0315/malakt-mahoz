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

fn made(client: &mut Client, req: Value) -> String {
    act(client, req)["id"].as_str().unwrap().to_owned()
}

fn listed(client: &mut Client, query: Value) -> Vec<String> {
    let mut request = query;
    request["op"] = json!("screen");
    request["view"] = json!("list");
    let shown: Value = serde_json::from_str(&client.call(&request.to_string())).unwrap();
    assert!(shown.get("error").is_none(), "{shown}");
    let mut ids: Vec<String> = shown["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

fn row_of(path: &Path, id: &str) -> Value {
    kept(path)["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[0] == id)
        .unwrap()
        .clone()
}

#[test]
fn an_offline_task_with_due_label_person_and_subtask_syncs_and_pc_edits_come_back() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("h7sw2e");
    let target = root.path().join("c3mq9t");
    let mut phone = Client::open(&path).unwrap();
    let mut pc = Client::open(&target).unwrap();
    let space = made(&mut phone, json!({"act":"new_workspace"}));
    act(
        &mut phone,
        json!({"act":"rename_workspace","id":space,"text":"n6zk4a"}),
    );
    let task = made(
        &mut phone,
        json!({"act":"add_task","scope":space,"title":"吾輩は猫である。"}),
    );
    act(
        &mut phone,
        json!({"act":"date","id":task,"field":"due","value":"2027-02-10"}),
    );
    act(
        &mut phone,
        json!({"act":"add_label","id":task,"text":"t4cy7p"}),
    );
    let person = made(&mut phone, json!({"act":"new_person","id":task}));
    assert!(Store::open(&path)
        .unwrap()
        .task(&task)
        .unwrap()
        .assignee_ids
        .contains(&person));
    let sub = made(
        &mut phone,
        json!({"act":"subtask","id":task,"text":"名前はまだ無い。"}),
    );
    act(
        &mut phone,
        json!({"act":"comment","id":task,"body":"r7wd2e"}),
    );
    act(
        &mut phone,
        json!({"act":"status","id":sub,"status":"completed"}),
    );
    drop(phone);
    let mut phone = Client::open(&path).unwrap();
    assert_eq!(
        Store::open(&path).unwrap().task(&task).unwrap().categories,
        ["t4cy7p"]
    );

    let host = call(
        &mut phone,
        json!({"op":"start","address":"127.0.0.1:0","listen":true,"selection":"work"}),
    );
    call(
        &mut pc,
        json!({"op":"start","address":host["address"],"listen":false,"selection":"work"}),
    );
    let code = wait(&mut phone, "code");
    assert_eq!(code, wait(&mut pc, "code"));
    call(&mut phone, json!({"op":"approve","code":code}));
    call(&mut pc, json!({"op":"approve","code":code}));
    wait(&mut phone, "changes");
    wait(&mut pc, "changes");
    call(&mut phone, json!({"op":"apply","choices":[]}));
    call(&mut pc, json!({"op":"apply","choices":[]}));

    assert_eq!(kept(&path)["tasks"], kept(&target)["tasks"]);
    assert_eq!(kept(&path)["workspaces"], kept(&target)["workspaces"]);
    let synced = Store::open(&target).unwrap();
    let got = synced.task(&task).unwrap();
    assert_eq!(got.categories, ["t4cy7p"]);
    assert_eq!(synced.task(&sub).unwrap().parent_id, Some(task.clone()));
    assert_eq!(row_of(&target, &task)[4], "2027-02-10");

    act(&mut pc, json!({"act":"title","id":task,"text":"8d4hgf"}));
    act(
        &mut pc,
        json!({"act":"date","id":task,"field":"due","value":"2027-03-01"}),
    );
    let host = call(
        &mut pc,
        json!({"op":"start","address":"127.0.0.1:0","listen":true,"selection":"work"}),
    );
    call(
        &mut phone,
        json!({"op":"start","address":host["address"],"listen":false,"selection":"work"}),
    );
    let code = wait(&mut pc, "code");
    assert_eq!(code, wait(&mut phone, "code"));
    call(&mut pc, json!({"op":"approve","code":code}));
    call(&mut phone, json!({"op":"approve","code":code}));
    wait(&mut pc, "changes");
    wait(&mut phone, "changes");
    call(&mut pc, json!({"op":"apply","choices":[]}));
    call(&mut phone, json!({"op":"apply","choices":[]}));

    assert_eq!(kept(&path)["tasks"], kept(&target)["tasks"]);
    let row = row_of(&path, &task);
    assert_eq!(
        (row[1].as_str(), row[4].as_str()),
        (Some("8d4hgf"), Some("2027-03-01"))
    );
}

#[test]
fn a_search_and_status_filter_keep_their_rows_while_a_task_is_edited_and_after_reopening() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("r6xe1u");
    let mut phone = Client::open(&path).unwrap();
    let space = made(&mut phone, json!({"act":"new_workspace"}));
    let first = made(
        &mut phone,
        json!({"act":"add_task","scope":space,"title":"吾輩は猫である。"}),
    );
    let second = made(
        &mut phone,
        json!({"act":"add_task","scope":space,"title":"名前はまだ無い。"}),
    );
    act(
        &mut phone,
        json!({"act":"status","id":second,"status":"completed"}),
    );
    let done = json!({"scope":space,"status":"completed","q":"名前"});
    assert_eq!(
        listed(&mut phone, done.clone()),
        std::slice::from_ref(&second)
    );

    act(
        &mut phone,
        json!({"act":"title","id":first,"text":"名前はまだ"}),
    );
    act(
        &mut phone,
        json!({"act":"status","id":first,"status":"completed"}),
    );
    let mut both = vec![first.clone(), second.clone()];
    both.sort();
    assert_eq!(listed(&mut phone, done.clone()), both);

    drop(phone);
    let mut phone = Client::open(&path).unwrap();
    assert_eq!(listed(&mut phone, done), both);
    act(
        &mut phone,
        json!({"act":"status","id":first,"status":"needs_action"}),
    );
    assert_eq!(
        listed(
            &mut phone,
            json!({"scope":space,"status":"completed","q":"名前"})
        ),
        [second]
    );
}

#[test]
fn completing_a_repeating_task_on_the_phone_makes_the_next_round_when_it_sweeps_and_undo_takes_the_completion_back(
) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("k5pd8o");
    let mut phone = Client::open(&path).unwrap();
    let task = made(
        &mut phone,
        json!({"act":"add_task","scope":"unfiled","title":"k2m7vd"}),
    );
    act(
        &mut phone,
        json!({"act":"date","id":task,"field":"due","value":"2099-04-01"}),
    );
    act(
        &mut phone,
        json!({"act":"repeat","id":task,"rule":{"unit":"day","every":1,"weekdays":[],"from":"2099-04-01"}}),
    );
    let count = || Store::open(&path).unwrap().all_tasks().unwrap().len();
    assert_eq!(count(), 1);

    act(
        &mut phone,
        json!({"act":"status","id":task,"status":"completed"}),
    );
    assert_eq!(row_of(&path, &task)[3], "completed");
    let made_rounds = Store::open(&path)
        .unwrap()
        .sweep_repeats("2099-04-02 00:00")
        .unwrap();
    assert_eq!(made_rounds.len(), 1);
    assert_eq!(count(), 2);
    let next = row_of(&path, &made_rounds[0]);
    assert_eq!(
        (next[1].as_str(), next[3].as_str(), next[4].as_str()),
        (Some("k2m7vd"), Some("needs_action"), Some("2099-04-02"))
    );

    assert_eq!(act(&mut phone, json!({"act":"undo"}))["undone"], true);
    assert_eq!(row_of(&path, &task)[3], "needs_action");
}

#[test]
fn phone_settings_for_due_and_priority_still_apply_to_new_tasks_after_reopening() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("t3ua9w");
    let mut phone = Client::open(&path).unwrap();
    for (key, value) in [("due", "tomorrow"), ("priority", "1")] {
        act(
            &mut phone,
            json!({"act":"put","kind":"settings","id":"","key":key,"value":value}),
        );
    }
    let first = made(
        &mut phone,
        json!({"act":"add_task","scope":"unfiled","title":"q8ng4z"}),
    );
    let before = Store::open(&path).unwrap().task(&first).unwrap();
    assert_eq!((before.priority, before.due.is_some()), (1, true));
    drop(phone);

    let mut phone = Client::open(&path).unwrap();
    let second = made(
        &mut phone,
        json!({"act":"add_task","scope":"unfiled","title":"w2hb6r"}),
    );
    let store = Store::open(&path).unwrap();
    let after = store.task(&second).unwrap();
    assert_eq!((after.priority, after.due), (before.priority, before.due));
    assert_eq!(store.task(&first).unwrap().priority, 1);
    assert_eq!(listed(&mut phone, json!({"scope":"unfiled"})).len(), 2);
}

#[test]
fn the_main_bot_and_the_bot_edits_chosen_on_the_phone_survive_reopening() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("b4ym7k");
    let mut phone = Client::open(&path).unwrap();
    let first = made(&mut phone, json!({"act":"new_bot"}));
    let second = made(&mut phone, json!({"act":"new_bot"}));
    for (id, name, instructions) in [(&first, "k2w9v4", "t5ma1q"), (&second, "h8re3z", "n3sb6c")] {
        for (key, value) in [("name", name), ("instructions", instructions)] {
            act(
                &mut phone,
                json!({"act":"put","kind":"bot","id":id,"key":key,"value":value}),
            );
        }
    }
    act(&mut phone, json!({"act":"main_bot","id":second}));
    drop(phone);

    let mut phone = Client::open(&path).unwrap();
    act(
        &mut phone,
        json!({"act":"put","kind":"bot","id":first,"key":"instructions","value":"x4d7ne"}),
    );
    drop(phone);

    let store = Store::open(&path).unwrap();
    assert_eq!(store.main_ai_bot().unwrap().id, second);
    let first_bot = store.ai_bot(&first).unwrap();
    let second_bot = store.ai_bot(&second).unwrap();
    assert_eq!(
        (first_bot.name.as_str(), first_bot.instructions.as_str()),
        ("k2w9v4", "x4d7ne")
    );
    assert_eq!(
        (second_bot.name.as_str(), second_bot.instructions.as_str()),
        ("h8re3z", "n3sb6c")
    );
}

fn home_due(client: &mut Client) -> Vec<(String, String)> {
    let shown: Value =
        serde_json::from_str(&client.call(&json!({"op":"screen","view":"home"}).to_string()))
            .unwrap();
    assert!(shown.get("error").is_none(), "{shown}");
    shown["due"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["title"].as_str().unwrap().to_owned(),
                row["due"]["text"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn notice_texts(client: &mut Client) -> Vec<String> {
    let shown: Value =
        serde_json::from_str(&client.call(&json!({"op":"screen","view":"notices"}).to_string()))
            .unwrap();
    shown["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["text"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_phone_day_postpones_completes_and_adds_and_the_home_follows_each_step() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("d6vr3k");
    let mut phone = Client::open(&path).unwrap();
    Store::open(&path).unwrap().set_due_alert_hour(0).unwrap();
    let day = |n| malakt_core::view::add_days(&malakt_core::view::today(), n);
    let overdue = made(
        &mut phone,
        json!({"act":"add_task","scope":"unfiled","title":"どこで生れたか"}),
    );
    act(
        &mut phone,
        json!({"act":"date","id":overdue,"field":"due","value":day(-1)}),
    );
    let morning = made(
        &mut phone,
        json!({"act":"add_task","scope":"unfiled","title":"吾輩は猫である。"}),
    );
    act(
        &mut phone,
        json!({"act":"date","id":morning,"field":"due","value":day(0)}),
    );
    let noon = made(
        &mut phone,
        json!({"act":"add_task","scope":"unfiled","title":"名前はまだ無い。"}),
    );
    act(
        &mut phone,
        json!({"act":"date","id":noon,"field":"due","value":day(0)}),
    );
    let titles = |rows: &[(String, String)]| -> Vec<String> {
        rows.iter().map(|(title, _)| title.clone()).collect()
    };
    let start = home_due(&mut phone);
    assert_eq!(
        titles(&start),
        ["どこで生れたか", "吾輩は猫である。", "名前はまだ無い。"]
    );

    act(
        &mut phone,
        json!({"act":"date","id":morning,"field":"due","value":day(1)}),
    );
    let moved = home_due(&mut phone);
    assert_eq!(
        titles(&moved),
        ["どこで生れたか", "名前はまだ無い。", "吾輩は猫である。"]
    );
    assert!(
        start[1].1.contains("今日") && !moved[2].1.contains("今日"),
        "{moved:?}"
    );

    act(
        &mut phone,
        json!({"act":"status","id":noon,"status":"completed"}),
    );
    let done = home_due(&mut phone);
    assert_eq!(titles(&done), ["どこで生れたか", "吾輩は猫である。"]);

    let added = made(
        &mut phone,
        json!({"act":"add_task","scope":"unfiled","title":"書生という人間","quick":{"due":day(0)}}),
    );
    let after_add = home_due(&mut phone);
    assert_eq!(
        titles(&after_add),
        ["どこで生れたか", "書生という人間", "吾輩は猫である。"]
    );

    act(&mut phone, json!({"act":"sweep"}));
    let texts = notice_texts(&mut phone);
    assert!(
        texts.iter().any(|text| text.contains("書生という人間")),
        "{texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text.contains("吾輩は猫である。")),
        "{texts:?}"
    );
    drop(phone);

    let mut phone = Client::open(&path).unwrap();
    assert_eq!(home_due(&mut phone), after_add);
    assert_eq!(row_of(&path, &added)[3], "needs_action");
    assert_eq!(row_of(&path, &noon)[3], "completed");
}

#[test]
fn a_notice_opens_its_task_where_a_comment_and_a_completion_clear_the_badge() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("n4cq8j");
    let mut phone = Client::open(&path).unwrap();
    Store::open(&path).unwrap().set_due_alert_hour(0).unwrap();
    let today = malakt_core::view::today();
    let task = made(
        &mut phone,
        json!({"act":"add_task","scope":"unfiled","title":"吾輩は猫である。"}),
    );
    act(
        &mut phone,
        json!({"act":"date","id":task,"field":"due","value":today}),
    );
    act(&mut phone, json!({"act":"sweep"}));
    let unread = |client: &mut Client| -> Value {
        let shown: Value = serde_json::from_str(
            &client.call(&json!({"op":"screen","view":"notices"}).to_string()),
        )
        .unwrap();
        json!([shown["unread"], shown["rows"].as_array().unwrap().len()])
    };
    assert_eq!(unread(&mut phone), json!([1, 1]));
    let shown: Value =
        serde_json::from_str(&phone.call(&json!({"op":"screen","view":"notices"}).to_string()))
            .unwrap();
    let notice = shown["rows"][0].clone();
    assert_eq!(notice["go"]["id"], task);
    act(&mut phone, json!({"act":"read_notice","id":notice["id"]}));
    assert_eq!(unread(&mut phone), json!([0, 1]));
    let other = made(
        &mut phone,
        json!({"act":"add_task","scope":"unfiled","title":"名前はまだ無い。"}),
    );
    act(
        &mut phone,
        json!({"act":"date","id":other,"field":"due","value":today}),
    );
    act(&mut phone, json!({"act":"sweep"}));
    assert_eq!(unread(&mut phone), json!([1, 2]));
    let shown: Value =
        serde_json::from_str(&phone.call(&json!({"op":"screen","view":"notices"}).to_string()))
            .unwrap();
    let removed = shown["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["go"]["id"] == other)
        .unwrap()["id"]
        .clone();
    act(&mut phone, json!({"act":"remove_notice","id":removed}));
    act(&mut phone, json!({"act":"sweep"}));
    assert_eq!(unread(&mut phone), json!([0, 1]));

    act(
        &mut phone,
        json!({"act":"comment","id":task,"body":"名前はまだ無い。"}),
    );
    act(
        &mut phone,
        json!({"act":"status","id":task,"status":"completed"}),
    );
    act(&mut phone, json!({"act":"sweep"}));
    assert_eq!(unread(&mut phone), json!([0, 1]));
    drop(phone);

    let mut phone = Client::open(&path).unwrap();
    assert_eq!(unread(&mut phone), json!([0, 1]));
    assert_eq!(row_of(&path, &task)[3], "completed");
    let opened: Value = serde_json::from_str(
        &phone.call(&json!({"op":"screen","view":"task","id":task}).to_string()),
    )
    .unwrap();
    assert!(opened.to_string().contains("名前はまだ無い。"), "{opened}");
}

#[test]
fn a_workspace_gets_its_icon_and_default_holds_moved_tasks_and_comes_back_with_undo_after_a_delete()
{
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("w5ld2p");
    let mut phone = Client::open(&path).unwrap();
    let home = made(&mut phone, json!({"act":"new_workspace"}));
    act(
        &mut phone,
        json!({"act":"rename_workspace","id":home,"text":"q3ct7s"}),
    );
    let trip = made(&mut phone, json!({"act":"new_workspace"}));
    act(
        &mut phone,
        json!({"act":"rename_workspace","id":trip,"text":"k8ne4w"}),
    );
    act(
        &mut phone,
        json!({"act":"workspace_icon","id":trip,"icon":"star","color":"red"}),
    );
    act(
        &mut phone,
        json!({"act":"workspace_basis","id":trip,"value":"assigned>completed"}),
    );
    let started = Store::open(&path).unwrap().workspace(&trip).unwrap();
    assert_eq!(
        (
            started.name.as_str(),
            started.icon.as_deref(),
            started.color.as_deref()
        ),
        ("k8ne4w", Some("star"), Some("red"))
    );
    let basis = started.time_basis.map(|basis| basis.code());

    let ticket = made(
        &mut phone,
        json!({"act":"add_task","scope":trip,"title":"吾輩は猫である。"}),
    );
    let sub = made(
        &mut phone,
        json!({"act":"subtask","id":ticket,"text":"名前はまだ無い。"}),
    );
    let mut pair = vec![ticket.clone(), sub.clone()];
    pair.sort();
    assert_eq!(listed(&mut phone, json!({"scope":trip})), pair);
    act(
        &mut phone,
        json!({"act":"move","ids":[ticket, sub],"workspace":home}),
    );
    assert_eq!(
        listed(&mut phone, json!({"scope":trip})),
        Vec::<String>::new()
    );
    assert_eq!(listed(&mut phone, json!({"scope":home})), pair);
    assert_eq!(
        Store::open(&path).unwrap().task(&sub).unwrap().parent_id,
        Some(ticket.clone())
    );

    let stay = made(
        &mut phone,
        json!({"act":"add_task","scope":trip,"title":"どこで生れたか"}),
    );
    act(&mut phone, json!({"act":"delete_workspace","id":trip}));
    assert!(Store::open(&path)
        .unwrap()
        .workspaces()
        .unwrap()
        .iter()
        .all(|w| w.id != trip));
    assert_eq!(listed(&mut phone, json!({"scope":home})), pair);
    assert_eq!(act(&mut phone, json!({"act":"undo"}))["undone"], true);

    drop(phone);
    let mut phone = Client::open(&path).unwrap();
    let back = Store::open(&path).unwrap().workspace(&trip).unwrap();
    assert_eq!(
        (
            back.name.as_str(),
            back.icon.as_deref(),
            back.color.as_deref()
        ),
        ("k8ne4w", Some("star"), Some("red"))
    );
    assert_eq!(back.time_basis.map(|basis| basis.code()), basis);
    assert_eq!(
        listed(&mut phone, json!({"scope":trip})),
        std::slice::from_ref(&stay)
    );
    assert_eq!(row_of(&path, &stay)[1], "どこで生れたか");
}

#[test]
fn a_phone_list_filtered_by_priority_and_label_is_bulk_completed_and_moved_then_undone() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("f2bk9x");
    let mut phone = Client::open(&path).unwrap();
    let space = made(&mut phone, json!({"act":"new_workspace"}));
    act(
        &mut phone,
        json!({"act":"rename_workspace","id":space,"text":"v7hs3m"}),
    );
    let other = made(&mut phone, json!({"act":"new_workspace"}));
    act(
        &mut phone,
        json!({"act":"rename_workspace","id":other,"text":"e5ju1n"}),
    );
    let mut tasks = Vec::new();
    for (title, priority, label) in [
        ("吾輩は猫である。", 1, Some("c9rk2t")),
        ("名前はまだ無い。", 5, Some("c9rk2t")),
        ("どこで生れたか", 1, None),
    ] {
        let id = made(
            &mut phone,
            json!({"act":"add_task","scope":space,"title":title}),
        );
        act(
            &mut phone,
            json!({"act":"priority","id":id,"value":priority}),
        );
        if let Some(label) = label {
            act(&mut phone, json!({"act":"add_label","id":id,"text":label}));
        }
        tasks.push(id);
    }
    let (first, second, third) = (tasks[0].clone(), tasks[1].clone(), tasks[2].clone());
    let sorted = |mut ids: Vec<String>| {
        ids.sort();
        ids
    };
    assert_eq!(
        listed(&mut phone, json!({"scope":space,"priority":1})),
        sorted(vec![first.clone(), third.clone()])
    );
    assert_eq!(
        listed(&mut phone, json!({"scope":space,"label":"c9rk2t"})),
        sorted(vec![first.clone(), second.clone()])
    );
    assert_eq!(
        listed(
            &mut phone,
            json!({"scope":space,"priority":1,"label":"c9rk2t"})
        ),
        vec![first.clone()]
    );

    act(
        &mut phone,
        json!({"act":"bulk","ids":[first.clone(), third.clone()],"to":{"status":"completed"}}),
    );
    assert_eq!(
        listed(&mut phone, json!({"scope":space,"status":"completed"})),
        sorted(vec![first.clone(), third.clone()])
    );
    act(
        &mut phone,
        json!({"act":"move","ids":[first.clone(), third.clone()],"workspace":other}),
    );
    assert_eq!(
        listed(&mut phone, json!({"scope":space})),
        vec![second.clone()]
    );
    assert_eq!(
        listed(&mut phone, json!({"scope":other,"status":"completed"})),
        sorted(vec![first.clone(), third.clone()])
    );

    assert_eq!(act(&mut phone, json!({"act":"undo"}))["undone"], true);
    assert_eq!(
        listed(&mut phone, json!({"scope":other})),
        Vec::<String>::new()
    );
    assert_eq!(
        listed(&mut phone, json!({"scope":space})),
        vec![second.clone()]
    );
    let done_here = || sorted(vec![first.clone(), third.clone()]);
    assert_eq!(
        listed(&mut phone, json!({"scope":space,"status":"completed"})),
        done_here()
    );
    drop(phone);

    let mut phone = Client::open(&path).unwrap();
    assert_eq!(
        listed(&mut phone, json!({"scope":space,"status":"completed"})),
        done_here()
    );
    assert_eq!(listed(&mut phone, json!({"scope":space})), [second]);
}

#[test]
fn a_phone_clock_started_from_a_task_is_counted_on_the_task_screen() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("c8wm1y");
    let mut phone = Client::open(&path).unwrap();
    let task = made(
        &mut phone,
        json!({"act":"add_task","scope":"unfiled","title":"吾輩は猫である。"}),
    );
    let clock = |client: &mut Client, body: Value| -> Value {
        let mut request = body;
        request["op"] = json!("native");
        request["action"] = json!("clock");
        let shown: Value = serde_json::from_str(&client.call(&request.to_string())).unwrap();
        assert!(shown.get("error").is_none(), "{shown}");
        shown
    };
    let selected = clock(&mut phone, json!({"command":"select","task":task}));
    assert_eq!(selected["task"], task);
    let started = clock(&mut phone, json!({"command":"work"}));
    assert_eq!(started["active"], true);
    drop(phone);

    let mut pc = Store::open(&path).unwrap();
    pc.pomodoro(
        malakt_core::pomodoro::Op::Stop,
        malakt_core::model::now_ms() + 10 * 60 * 1000,
    )
    .unwrap();
    let (rounds, secs) = pc.work_total(&task).unwrap();
    assert_eq!(rounds, 1);
    assert!(secs >= 600, "{secs}");
    drop(pc);

    let mut phone = Client::open(&path).unwrap();
    let after = clock(&mut phone, json!({"command":"stop"}));
    assert_eq!(after["active"], false);
    assert_eq!(
        after["worked"],
        format!("今日 1 回・{}", malakt_core::pomodoro::duration_label(secs))
    );
    let opened: Value = serde_json::from_str(
        &phone.call(&json!({"op":"screen","view":"task","id":task}).to_string()),
    )
    .unwrap();
    assert!(
        opened.to_string().contains(&format!(
            "{}（1 回）",
            malakt_core::pomodoro::duration_label(secs)
        )),
        "{opened}"
    );
    assert_eq!(row_of(&path, &task)[3], "needs_action");
}

#[test]
fn a_parent_with_three_subtasks_is_reordered_completed_and_one_leaves_it_found_by_search() {
    let root = tempfile::tempdir().unwrap();
    let mut phone = Client::open(root.path().join("v5dq8n")).unwrap();
    let space = made(&mut phone, json!({"act":"new_workspace"}));
    let parent = made(
        &mut phone,
        json!({"act":"add_task","scope":space,"title":"h7sw2e"}),
    );
    let first = made(
        &mut phone,
        json!({"act":"subtask","id":parent,"text":"t4cy7p"}),
    );
    let second = made(
        &mut phone,
        json!({"act":"subtask","id":parent,"text":"r6xe1u"}),
    );
    let third = made(
        &mut phone,
        json!({"act":"subtask","id":parent,"text":"k9mq2b"}),
    );
    let sheet = |phone: &mut Client| {
        let shown: Value = serde_json::from_str(
            &phone.call(&json!({"op":"screen","view":"task","id":parent}).to_string()),
        )
        .unwrap();
        assert!(shown.get("error").is_none(), "{shown}");
        shown["subtasks"].clone()
    };
    let order = |phone: &mut Client| -> Vec<String> {
        sheet(phone)["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(sheet(&mut phone)["text"], "（0/3 件が完了）");
    assert_eq!(
        order(&mut phone),
        [first.clone(), second.clone(), third.clone()]
    );

    act(
        &mut phone,
        json!({"act":"task_order","ids":[third.clone(), first.clone(), second.clone()]}),
    );
    assert_eq!(
        order(&mut phone),
        [third.clone(), first.clone(), second.clone()]
    );

    act(
        &mut phone,
        json!({"act":"status","id":first,"status":"completed"}),
    );
    act(
        &mut phone,
        json!({"act":"status","id":third,"status":"completed"}),
    );
    assert_eq!(sheet(&mut phone)["text"], "（2/3 件が完了）");
    assert_eq!(
        order(&mut phone),
        [third.clone(), first.clone(), second.clone()]
    );

    act(
        &mut phone,
        json!({"act":"parent","id":second,"parent":null}),
    );
    assert_eq!(sheet(&mut phone)["text"], "（2/2 件が完了）");
    assert_eq!(order(&mut phone), [third.clone(), first.clone()]);
    assert_eq!(
        listed(&mut phone, json!({"scope":space,"q":"r6xe1u"})),
        std::slice::from_ref(&second)
    );
    let all = listed(&mut phone, json!({"scope":space}));
    assert!(all.contains(&parent) && all.contains(&second));
}

fn sync_pair(host: &mut Client, guest: &mut Client) {
    let host_addr = call(
        host,
        json!({"op":"start","address":"127.0.0.1:0","listen":true,"selection":"work"}),
    );
    call(
        guest,
        json!({"op":"start","address":host_addr["address"],"listen":false,"selection":"work"}),
    );
    let code = wait(host, "code");
    assert_eq!(code, wait(guest, "code"));
    call(host, json!({"op":"approve","code":code}));
    call(guest, json!({"op":"approve","code":code}));
    wait(host, "changes");
    wait(guest, "changes");
    call(host, json!({"op":"apply","choices":[]}));
    call(guest, json!({"op":"apply","choices":[]}));
}

#[test]
fn two_phone_tasks_moved_to_another_workspace_sync_to_the_pc_and_a_pc_due_change_and_a_phone_completion_come_back(
) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("v8ns4l");
    let target = root.path().join("t2fk7x");
    let mut phone = Client::open(&path).unwrap();
    let mut pc = Client::open(&target).unwrap();
    let day = |n| malakt_core::view::add_days(&malakt_core::view::today(), n);
    let space = made(&mut phone, json!({"act":"new_workspace"}));
    act(
        &mut phone,
        json!({"act":"rename_workspace","id":space,"text":"h4qd9w"}),
    );
    let other = made(&mut phone, json!({"act":"new_workspace"}));
    act(
        &mut phone,
        json!({"act":"rename_workspace","id":other,"text":"s6bp2n"}),
    );
    let first = made(
        &mut phone,
        json!({"act":"add_task","scope":space,"title":"吾輩は猫である。"}),
    );
    act(
        &mut phone,
        json!({"act":"date","id":first,"field":"due","value":day(1)}),
    );
    let second = made(
        &mut phone,
        json!({"act":"add_task","scope":space,"title":"名前はまだ無い。"}),
    );
    act(
        &mut phone,
        json!({"act":"date","id":second,"field":"due","value":day(2)}),
    );
    act(
        &mut phone,
        json!({"act":"move","ids":[first.clone(), second.clone()],"workspace":other}),
    );
    let mut pair = vec![first.clone(), second.clone()];
    pair.sort();
    assert_eq!(listed(&mut phone, json!({"scope":other})), pair);
    assert!(listed(&mut phone, json!({"scope":space})).is_empty());
    let before = home_due(&mut phone);
    let before_text = before
        .iter()
        .find(|(title, _)| title == "吾輩は猫である。")
        .unwrap()
        .1
        .clone();

    sync_pair(&mut phone, &mut pc);
    let synced = row_of(&target, &first);
    assert_eq!(synced[5], other.as_str());
    let d1 = day(1);
    assert_eq!(synced[4], d1.as_str());
    assert_eq!(row_of(&target, &second)[5], other.as_str());

    act(
        &mut pc,
        json!({"act":"date","id":first,"field":"due","value":day(5)}),
    );
    sync_pair(&mut pc, &mut phone);
    let after = home_due(&mut phone);
    let after_text = after
        .iter()
        .find(|(title, _)| title == "吾輩は猫である。")
        .unwrap()
        .1
        .clone();
    assert_ne!(before_text, after_text);
    let d5 = day(5);
    assert_eq!(row_of(&path, &first)[4], d5.as_str());

    act(
        &mut phone,
        json!({"act":"status","id":first,"status":"completed"}),
    );
    sync_pair(&mut phone, &mut pc);
    assert_eq!(
        Store::open(&target).unwrap().task(&first).unwrap().status,
        malakt_core::Status::Completed
    );
    assert_eq!(
        Store::open(&target).unwrap().task(&second).unwrap().status,
        malakt_core::Status::NeedsAction
    );
}

#[test]
fn a_phone_move_that_hits_a_task_another_phone_deleted_moves_the_rest() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("m4tz8yqe");
    let mut phone = Client::open(&path).unwrap();
    let space = made(&mut phone, json!({"act":"new_workspace"}));
    act(
        &mut phone,
        json!({"act":"rename_workspace","id":space,"text":"c2nw6ud0"}),
    );
    let other = made(&mut phone, json!({"act":"new_workspace"}));
    act(
        &mut phone,
        json!({"act":"rename_workspace","id":other,"text":"j9ks1fra"}),
    );
    let first = made(
        &mut phone,
        json!({"act":"add_task","scope":space,"title":"吾輩は猫である。"}),
    );
    let second = made(
        &mut phone,
        json!({"act":"add_task","scope":space,"title":"名前はまだ無い。"}),
    );
    let third = made(
        &mut phone,
        json!({"act":"add_task","scope":space,"title":"どこで生れたか"}),
    );
    let mut other_phone = Client::open(&path).unwrap();
    act(
        &mut other_phone,
        json!({"act":"delete_tasks","ids":[second.clone()]}),
    );
    act(
        &mut phone,
        json!({"act":"move","ids":[first.clone(), second.clone(), third.clone()],"workspace":other}),
    );
    let mut both = vec![first.clone(), third.clone()];
    both.sort();
    assert_eq!(listed(&mut phone, json!({"scope":other})), both);
    assert_eq!(
        listed(&mut phone, json!({"scope":space})),
        Vec::<String>::new()
    );
}

#[test]
fn a_routine_edited_on_the_phone_and_deleted_on_the_pc_refuses_the_next_save_and_is_not_brought_back(
) {
    let dir = tempfile::tempdir().unwrap();
    let mut pc = Store::open(dir.path().join("k8wq3d")).unwrap();
    let routine = pc
        .create_routine(None, None, "k3vn8rtc", None, "2019-12-31 00:00")
        .unwrap();
    let edit = |name: &str| -> malakt_screens::native::earlier::Draft {
        serde_json::from_value(json!({
            "source": {"kind": "routine", "id": routine.id, "values": {"name": "k3vn8rtc"}},
            "values": {"name": name}
        }))
        .unwrap()
    };

    let saved = edit("w2hq7dms").resume(&mut pc).unwrap();
    assert_eq!(saved["id"], json!(routine.id));
    assert_eq!(pc.routine(&routine.id).unwrap().name, "w2hq7dms");

    pc.delete_routine(&routine.id).unwrap();
    let refused = edit("q7xk2mvp").resume(&mut pc);
    assert!(refused.is_err(), "{refused:?}");
    assert!(pc.all_routines().unwrap().is_empty());
}

#[test]
fn a_bot_name_edited_on_the_phone_keeps_the_instructions_and_memory_the_pc_changed_while_it_was_open(
) {
    let dir = tempfile::tempdir().unwrap();
    let mut pc = Store::open(dir.path().join("k8wq3d")).unwrap();
    let bot = pc.create_ai_bot("q7xk2m", "").unwrap();
    let phone_draft: malakt_screens::native::earlier::Draft = serde_json::from_value(json!({
        "source": {"kind": "bot", "id": bot.id, "values": {"name": "q7xk2m", "instructions": ""}},
        "values": {"name": "w2hq7dms", "instructions": ""}
    }))
    .unwrap();

    pc.update_ai_bot(
        &bot.id,
        &BotPatch {
            instructions: Some("r4sw9bfz".into()),
            ..Default::default()
        },
    )
    .unwrap();
    pc.remember_ai_bot(&bot.id, "n6ck2vwa").unwrap();

    let saved = phone_draft.resume(&mut pc).unwrap();
    assert_eq!(saved["id"], json!(bot.id));
    let now = pc.ai_bot(&bot.id).unwrap();
    assert_eq!(now.name, "w2hq7dms");
    assert_eq!(now.instructions, "r4sw9bfz");
    assert!(now.memory.contains("n6ck2vwa"), "{}", now.memory);
}
