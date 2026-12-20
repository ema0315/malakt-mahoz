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

#[test]
fn shared_workspace_defaults_roles_due_notifications_and_stats_are_persistent() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ru73f2");
    let mut m = Client::open(&path).unwrap();
    let space = save(&mut m, "workspace", None, json!({"name":"ph8qmb"}));
    let user = save(&mut m, "person", None, json!({"name":"p58rye"}));
    save(
        &mut m,
        "settings",
        None,
        json!({"timed":"5,10","days":"1,2","hour":"10","week":"monday","period":"all","basis":"created>completed","all_done":"false"}),
    );
    save(
        &mut m,
        "workspace",
        Some(&space),
        json!({"people":user,"priority":"5","labels":"y8txq6","description":"m54stq","due":"3","time":"11:25","basis":"assigned>completed"}),
    );
    let req = json!({"action":"edit","kind":"task","workspace":space});
    let mut form = send(&mut m, req);
    assert_eq!(form["values"]["people"], user);
    assert_eq!(form["values"]["description"], "m54stq");
    assert_eq!(form["values"]["priority"], "5");
    let original = form["values"].clone();
    form["values"]["title"] = json!("w8jv94");
    let id = send(
        &mut m,
        json!({"action":"save","kind":"task","values":form["values"],"original":original}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    save(
        &mut m,
        "task",
        Some(&id),
        json!({format!("roles_{user}"):"A,C",format!("done_{user}"):"true","basis":"created>self_done"}),
    );
    let report = send(
        &mut m,
        json!({"action":"edit","kind":"stats","workspace":space}),
    );
    assert_eq!(report["notes"].as_array().unwrap().len(), 4);
    drop(m);
    let pc = Store::open(path).unwrap();
    assert_eq!(pc.stats_prefs().unwrap().week.key(), "monday");
    assert_eq!(pc.stats_prefs().unwrap().period.key(), "all");
    assert_eq!(pc.due_alert_standard().unwrap().hour, 10);
    assert_eq!(pc.due_alert_standard().unwrap().timed, [5, 10]);
    assert_eq!(pc.task_defaults(&space).unwrap().due_time, "11:25");
    assert_eq!(
        pc.workspace(&space).unwrap().time_basis.unwrap().code(),
        "assigned>completed"
    );
    assert_eq!(
        pc.time_basis_standard().unwrap().code(),
        "created>completed"
    );
    let task = pc.task(&id).unwrap();
    assert_eq!(task.time_basis.unwrap().code(), "created>self_done");
    assert_eq!(task.roles_of(&user).unwrap().to_string(), "A,C");
    assert!(task.is_done_by(&user));
}

#[test]
fn a_weekly_task_keeps_its_schedule_and_pinned_comments_across_reopens() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("zm8cv5");
    let mut m = Client::open(&path).unwrap();
    let id = save(&mut m, "task", None, json!({"title":"v8szq5"}));
    save(
        &mut m,
        "task",
        Some(&id),
        json!({"comment":"m7bpk9","repeat":"week","weekdays":"0,3","at":"09:20","repeat_ai":"3hdf5g"}),
    );
    let form = send(&mut m, json!({"action":"edit","kind":"task","id":id}));
    let pin = form["values"]
        .as_object()
        .unwrap()
        .keys()
        .find(|k| k.starts_with("pin_"))
        .unwrap();
    save(&mut m, "task", Some(&id), json!({pin:"true"}));
    drop(m);
    let pc = Store::open(path).unwrap();
    let r = pc.repeat(&id).unwrap().unwrap();
    assert_eq!(r.ai, "3hdf5g");
    assert_eq!(r.rule.weekdays, [0, 3]);
    assert_eq!(r.rule.time.as_deref(), Some("09:20"));
    assert!(pc.comments(&id).unwrap()[0].pinned);
}

#[test]
fn scheduled_templates_and_bot_rules_round_trip_in_their_workspace() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("c4z7t6");
    let mut m = Client::open(&path).unwrap();
    let ws = save(&mut m, "workspace", None, json!({"name":"7qye8f"}));
    let bot = save(&mut m, "bot", None, json!({"name":"9bca2z"}));
    let schedule = save(
        &mut m,
        "schedule",
        None,
        json!({"title":"8cg5dy","workspace":ws,"due_days":"2","subtasks":"vrq78u","description":"m5k2rw"}),
    );
    let routine = save(
        &mut m,
        "routine",
        None,
        json!({"bot":bot,"name":"4bh7sr","workspace":ws,"prompt":"br35kj"}),
    );
    let rule = save(
        &mut m,
        "rule",
        None,
        json!({"body":"pt9y5c","name":"r8ktg3","workspace":ws,"apply":"chat"}),
    );
    let initial = send(&mut m, json!({"action":"home"}));
    for (kind, id) in [
        ("rule", &rule),
        ("routine", &routine),
        ("schedule", &schedule),
    ] {
        assert!(initial[kind]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == *id));
        let form = send(&mut m, json!({"action":"edit","kind":kind,"id":id}));
        assert_eq!(form["values"]["enabled"], "false");
        save(&mut m, kind, Some(id), json!({"enabled":"true"}));
    }
    let zip = root.path().join("3jt9ew.zip");
    send(&mut m, json!({"action":"export","path":zip}));
    drop(m);
    let mut pc = Store::open(root.path().join("da48vg")).unwrap();
    malakt_core::archive::import_from_path(&mut pc, zip).unwrap();
    let entry = pc.schedule(&schedule).unwrap();
    assert!(entry.enabled);
    assert_eq!(entry.task.subtasks, ["vrq78u"]);
    assert_eq!(entry.due_days, Some(2));
    assert_eq!(entry.workspace_id.as_ref(), Some(&ws));
    let r = pc.routine(&routine).unwrap();
    assert!(r.enabled);
    assert_eq!(r.bot_id, bot);
    assert_eq!(r.prompt, "br35kj");
    let policy = pc.ai_rule(&rule).unwrap();
    assert!(policy.enabled);
    assert_eq!(policy.apply.as_str(), "chat");
    assert_eq!(policy.workspace_id, Some(ws));
}

#[test]
fn mobile_creation_inherits_links_and_later_edits_keep_the_same_task() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("drz75s");
    let mut m = Client::open(&path).unwrap();
    let primary = save(&mut m, "workspace", None, json!({"name":"se2d8x"}));
    let secondary = save(&mut m, "workspace", None, json!({"name":"4e5ump"}));
    let another = save(&mut m, "workspace", None, json!({"name":"enq6bx"}));
    save(
        &mut m,
        "workspace",
        Some(&primary),
        json!({"links":secondary}),
    );
    let id = save(
        &mut m,
        "task",
        None,
        json!({"title":"mc85dk","workspace":primary}),
    );
    for ws in [&primary, &secondary] {
        let home = send(&mut m, json!({"action":"home","workspace":ws}));
        assert_eq!(home["tasks"][0]["id"], id);
    }
    save(&mut m, "task", Some(&id), json!({"description":"4hqyz9"}));
    assert_eq!(
        send(&mut m, json!({"action":"edit","kind":"task","id":id}))["values"]["links"],
        secondary
    );
    save(&mut m, "task", Some(&id), json!({"links":another}));
    drop(m);
    let pc = Store::open(path).unwrap();
    let t = pc.task(&id).unwrap();
    assert_eq!(t.workspace_id, Some(primary));
    assert_eq!(t.linked_workspace_ids, [another]);
    assert_eq!(t.description, "4hqyz9");
}
