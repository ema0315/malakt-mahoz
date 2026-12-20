use malakt_core::{prefs::NewDue, Status, Store, TaskDraft};
use malakt_mobile::Client;
use serde_json::{json, Value};

fn send(client: &mut Client, mut request: Value) -> Value {
    request["op"] = json!("native");
    let value: Value = serde_json::from_str(&client.call(&request.to_string())).unwrap();
    assert!(value.get("error").is_none(), "{value}");
    value
}

fn save(client: &mut Client, kind: &str, id: Option<&str>, update: Value) -> String {
    let f = send(client, json!({"action":"edit","kind":kind,"id":id}));
    let mut values = f["values"].clone();
    for (k, v) in update.as_object().unwrap() {
        values[k] = v.clone();
    }
    send(
        client,
        json!({"action":"save","kind":kind,"id":id,"original":f["values"],"values":values}),
    )["id"]
        .as_str()
        .unwrap()
        .into()
}

#[test]
fn desktop_and_native_editors_share_preferences_task_fields_and_comments() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wq85uz");
    let mut m = Client::open(&path).unwrap();
    let parent = save(&mut m, "workspace", None, json!({"name":"p3uckq"}));
    let ws = save(
        &mut m,
        "workspace",
        None,
        json!({"name":"gfc6t3","parent":parent}),
    );
    let person = save(
        &mut m,
        "person",
        None,
        json!({"name":"w73hps","note":"4cwmb7"}),
    );
    save(
        &mut m,
        "settings",
        None,
        json!({"theme":"dark","density":"compact","status":"in_process","due":"tomorrow","priority":"1","workspace":ws}),
    );
    let id = save(
        &mut m,
        "task",
        None,
        json!({"title":"吾輩は猫である。","people":person,"percent":"30","labels":"5f4dk3\nu2q9v3","estimate":"2h","urls":"https://x74ph2.example"}),
    );
    save(
        &mut m,
        "task",
        Some(&id),
        json!({"comment":"3yh5xt","description":"vtu6by"}),
    );
    let sub = save(&mut m, "task", None, json!({"title":"1a2xyc","parent":id}));
    let list = send(
        &mut m,
        json!({"action":"home","workspace":parent,"query":"3yh5xt","filter":"home","order":"due"}),
    );
    assert_eq!(list["tasks"][0]["id"], id);
    let form = send(&mut m, json!({"action":"edit","kind":"task","id":id}));
    assert!(form["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n.as_str().unwrap().contains("3yh5xt")));
    drop(m);
    let mut pc = Store::open(&path).unwrap();
    assert_eq!(pc.task_prefs().unwrap().due, NewDue::Tomorrow);
    assert_eq!(pc.workspace(&ws).unwrap().parent_id, Some(parent));
    let t = pc.task(&id).unwrap();
    assert_eq!(t.workspace_id.as_deref(), Some(ws.as_str()));
    assert_eq!(
        (t.status, t.percent, t.priority),
        (Status::InProcess, 30, 1)
    );
    assert_eq!(t.assignee_ids, [person]);
    assert_eq!(t.categories.len(), 2);
    assert_eq!(t.urls, ["https://x74ph2.example"]);
    assert_eq!(t.estimate.unwrap().total_minutes(), 120);
    assert_eq!(pc.task(&sub).unwrap().parent_id, Some(id.clone()));
    assert_eq!(pc.comments(&id).unwrap()[0].body, "3yh5xt");
    let mut m = Client::open(path).unwrap();
    pc.update_task(&id, &TaskDraft::titled("4hk9se")).unwrap();
    let stale = json!({"op":"native","action":"save","kind":"task","id":id,"original":form["values"],"values":form["values"]});
    assert!(m.call(&stale.to_string()).contains("開き直し"));
    assert_eq!(pc.task(&id).unwrap().title, "4hk9se");
    let home = send(&mut m, json!({"action":"home","order":"priority"}));
    assert_eq!(home["density"], "compact");
    assert_eq!(home["theme"], "dark");
}

#[test]
fn bot_memory_and_clocks_survive_reopening_the_profile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("7tzj2b");
    let mut m = Client::open(&path).unwrap();
    let id = save(
        &mut m,
        "bot",
        None,
        json!({"name":"v53adk","instructions":"ta5eyh"}),
    );
    save(&mut m, "bot", Some(&id), json!({"memory":"bs6v9m"}));
    save(&mut m, "focus", None, json!({"work":"40","short":"6"}));
    let task = save(&mut m, "task", None, json!({"title":"t5ac9y"}));
    let clock = send(
        &mut m,
        json!({"action":"clock","command":"select","task":task}),
    );
    assert_eq!(clock["task"], task);
    assert_eq!(clock["focus"], "40:00");
    for cmd in [
        "work",
        "pause",
        "skip",
        "stop",
        "length",
        "start",
        "hold",
        "reset",
        "stopwatch",
        "countdown",
    ] {
        let clock = send(&mut m, json!({"action":"clock","command":cmd,"length":300}));
        assert_eq!(clock["active"], cmd == "work");
        assert_eq!(clock["running"], cmd == "start");
    }
    send(&mut m, json!({"action":"read_notices"}));
    drop(m);
    let pc = Store::open(path).unwrap();
    assert_eq!(pc.ai_bot(&id).unwrap().memory, "bs6v9m");
    assert_eq!(pc.pomodoro_settings().unwrap().short_break, 6);
}

#[test]
fn an_archive_carries_a_task_and_its_files_to_a_separate_profile() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path().join("wc72qa")).unwrap();
    let task = save(&mut client, "task", None, json!({"title":"k5eb7r"}));
    let file = dir.path().join("gzx7uh");
    std::fs::write(&file, b"k6rc95").unwrap();
    send(
        &mut client,
        json!({"action":"attach","id":task,"path":file}),
    );
    send(
        &mut client,
        json!({"action":"toggle","id":task,"status":"needs_action"}),
    );
    let archive = dir.path().join("9pct3f.zip");
    send(&mut client, json!({"action":"export","path":archive}));
    let mut other = Client::open(dir.path().join("5fk4um")).unwrap();
    send(&mut other, json!({"action":"import","path":archive}));
    let data = send(&mut other, json!({"action":"edit","kind":"task","id":task}));
    assert_eq!(data["values"]["status"], "completed");
    let copy = dir.path().join("hmf4j8");
    send(
        &mut other,
        json!({"action":"copy_file","id":data["files"][0]["id"],"path":copy}),
    );
    assert_eq!(std::fs::read(copy).unwrap(), b"k6rc95");
}
