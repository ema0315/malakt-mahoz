use malakt_core::{prefs::NewDue, Status, Store, TaskDraft};
use malakt_mobile::Client;
use serde_json::{json, Value};

fn call(client: &mut Client, op: &str, mut request: Value) -> Value {
    request["op"] = json!(op);
    let value: Value = serde_json::from_str(&client.call(&request.to_string())).unwrap();
    assert!(value.get("error").is_none(), "{value}");
    value
}

fn send(client: &mut Client, request: Value) -> Value {
    call(client, "native", request)
}

fn act(client: &mut Client, request: Value) -> Value {
    call(client, "act", request)
}

fn view(client: &mut Client, request: Value) -> Value {
    call(client, "screen", request)
}

fn put(client: &mut Client, kind: &str, id: &str, values: Value) {
    for (key, value) in values.as_object().unwrap() {
        act(
            client,
            json!({"act":"put","kind":kind,"id":id,"key":key,"value":value}),
        );
    }
}

fn make(client: &mut Client, kind: &str, workspace: Option<&str>, values: Value) -> String {
    let made = act(
        client,
        json!({"act":"make","kind":kind,"workspace":workspace}),
    );
    let id = made["id"].as_str().unwrap().to_owned();
    put(client, kind, &id, values);
    id
}

fn space(client: &mut Client, name: &str, parent: Option<&str>) -> String {
    let made = act(client, json!({"act":"new_workspace","parent":parent}));
    let id = made["id"].as_str().unwrap().to_owned();
    act(
        client,
        json!({"act":"rename_workspace","id":id,"text":name}),
    );
    id
}

fn listed(client: &mut Client, scope: &str) -> Vec<Value> {
    let list = view(client, json!({"view":"list","scope":scope}));
    list["rows"].as_array().unwrap().clone()
}

fn setting(client: &mut Client, id: &str) -> Value {
    let pages = view(client, json!({"view":"settings"}))["pages"].clone();
    pages
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|page| page["sections"].as_array().unwrap())
        .flat_map(|section| section["rows"].as_array().unwrap())
        .find(|row| row["id"] == id)
        .unwrap()
        .clone()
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
    let parent = space(&mut m, "p3uckq", None);
    let ws = space(&mut m, "gfc6t3", Some(&parent));
    let person = make(&mut m, "person", None, json!({"name":"w73hps"}));
    put(
        &mut m,
        "settings",
        "",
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
    let list = view(
        &mut m,
        json!({"view":"list","scope":parent,"open":[ws],"tab":"others","q":"3yh5xt"}),
    );
    let found = list["rows"].as_array().unwrap();
    assert!(found.iter().any(|row| row["id"] == id));
    let sheet = view(&mut m, json!({"view":"task","id":id}));
    assert!(sheet.to_string().contains("3yh5xt"));
    let form = send(&mut m, json!({"action":"edit","kind":"task","id":id}));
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
    let look = view(&mut m, json!({"view":"look"}));
    assert_eq!(look["rows"], 0.75);
    assert_eq!(look["theme"], "dark");
}

#[test]
fn bot_memory_and_clocks_survive_reopening_the_profile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("7tzj2b");
    let mut m = Client::open(&path).unwrap();
    let id = make(
        &mut m,
        "bot",
        None,
        json!({"name":"v53adk","instructions":"ta5eyh"}),
    );
    act(
        &mut m,
        json!({"act":"bot_icon","id":id,"icon":null,"color":"teal"}),
    );
    Store::open(&path)
        .unwrap()
        .update_ai_bot(
            &id,
            &malakt_core::bots::BotPatch {
                memory: Some("bs6v9m\nk4t7qz".into()),
                ..Default::default()
            },
        )
        .unwrap();
    act(&mut m, json!({"act":"forget","id":id,"fact":"k4t7qz"}));
    put(&mut m, "focus", "", json!({"work":40,"short_break":6}));
    let shown = send(&mut m, json!({"action":"edit","kind":"focus"}));
    assert_eq!(
        (&shown["values"]["work"], &shown["values"]["short"]),
        (&json!("40"), &json!("6"))
    );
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
    let t = send(
        &mut m,
        json!({"action":"clock","command":"duration","task":"2:05"}),
    );
    assert_eq!(t["timer"], "02:05");
    assert_eq!(t["faces"].as_array().unwrap().len(), 10);
    assert_eq!(t["focusFaces"].as_array().unwrap().len(), 10);
    assert_eq!(
        send(&mut m, json!({"action":"clock","command":"add"}))["length"],
        185
    );
    send(
        &mut m,
        json!({"action":"clock","command":"face","task":"hourglass"}),
    );
    let selected = send(
        &mut m,
        json!({"action":"clock","command":"focusFace","task":"tomato"}),
    );
    assert_eq!(selected["face"], "hourglass");
    assert_eq!(selected["focusFace"], "tomato");
    act(&mut m, json!({"act":"read_notices"}));
    drop(m);
    let pc = Store::open(path).unwrap();
    assert_eq!(pc.ai_bot(&id).unwrap().memory, "bs6v9m");
    assert_eq!(pc.ai_bot(&id).unwrap().color.as_deref(), Some("teal"));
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
    act(
        &mut client,
        json!({"act":"status","id":task,"status":"completed"}),
    );
    let archive = dir.path().join("9pct3f.zip");
    send(&mut client, json!({"action":"export","path":archive}));
    let mut other = Client::open(dir.path().join("5fk4um")).unwrap();
    send(&mut other, json!({"action":"import","path":archive}));
    let data = send(&mut other, json!({"action":"edit","kind":"task","id":task}));
    assert_eq!(data["values"]["status"], "completed");
    let sheet = view(&mut other, json!({"view":"task","id":task}));
    let copy = dir.path().join("hmf4j8");
    send(
        &mut other,
        json!({"action":"copy_file","id":sheet["files"][0]["id"],"path":copy}),
    );
    assert_eq!(std::fs::read(copy).unwrap(), b"k6rc95");
}

#[test]
fn shared_workspace_defaults_roles_due_notifications_and_stats_are_persistent() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ru73f2");
    let mut m = Client::open(&path).unwrap();
    let space = space(&mut m, "ph8qmb", None);
    let user = make(&mut m, "person", None, json!({"name":"p58rye"}));
    put(
        &mut m,
        "settings",
        "",
        json!({"timed":"5,10","days":"1,2","hour":"10","week":"monday","period":"all","basis":"created>completed","all_done":"false"}),
    );
    let before = view(&mut m, json!({"view":"space","id":space}))["before"].clone();
    act(
        &mut m,
        json!({"act":"save_space","before":before,"id":space,"date":"","people":[user],"links":[],"due":"relative","days":"3","fixed":"","time":"11:25","priority":5,"labels":"y8txq6","description":"m54stq"}),
    );
    act(
        &mut m,
        json!({"act":"workspace_basis","id":space,"value":"assigned>completed"}),
    );
    let id = act(
        &mut m,
        json!({"act":"add_task","scope":space,"title":"w8jv94"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let form = send(&mut m, json!({"action":"edit","kind":"task","id":id}));
    assert_eq!(form["values"]["title"], "w8jv94");
    assert_eq!(form["values"]["people"], user);
    assert_eq!(form["values"]["description"], "m54stq");
    assert_eq!(form["values"]["priority"], "5");
    save(
        &mut m,
        "task",
        Some(&id),
        json!({format!("roles_{user}"):"A,C",format!("done_{user}"):"true","basis":"created>self_done"}),
    );
    let report = view(&mut m, json!({"view":"stats","scope":space}));
    assert_eq!(report["title"], "「ph8qmb」の統計");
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
        json!({"comment":"m7bpk9","repeat":"week","weekdays":"0,3","at":"09:20"}),
    );
    let form = send(&mut m, json!({"action":"edit","kind":"task","id":id}));
    Store::open(&path)
        .unwrap()
        .set_repeat_ai(&id, "3hdf5g", &malakt_core::view::now())
        .unwrap();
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
    let ws = space(&mut m, "7qye8f", None);
    let bot = make(&mut m, "bot", None, json!({"name":"9bca2z"}));
    let schedule = make(
        &mut m,
        "schedule",
        Some(&ws),
        json!({"name":"8cg5dy","due_days":2,"subtasks":"vrq78u","description":"m5k2rw"}),
    );
    let routine = make(
        &mut m,
        "routine",
        Some(&ws),
        json!({"bot":bot,"name":"4bh7sr","prompt":"br35kj"}),
    );
    let rule = make(
        &mut m,
        "rule",
        Some(&ws),
        json!({"body":"pt9y5c","name":"r8ktg3","apply":"chat"}),
    );
    for (kind, id) in [
        ("rule", &rule),
        ("routine", &routine),
        ("schedule", &schedule),
    ] {
        put(&mut m, kind, id, json!({"enabled":false}));
        let shown = view(&mut m, json!({"view":"auto","kind":kind,"workspace":ws}));
        let rows = shown["rows"].as_array().unwrap();
        let row = rows.iter().find(|row| row["id"] == *id).unwrap();
        assert_eq!(row["enabled"], false);
        put(&mut m, kind, id, json!({"enabled":true}));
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
    let primary = space(&mut m, "se2d8x", None);
    let secondary = space(&mut m, "4e5ump", None);
    let another = space(&mut m, "enq6bx", None);
    let before = view(&mut m, json!({"view":"space","id":primary}))["before"].clone();
    act(
        &mut m,
        json!({"act":"save_space","before":before,"id":primary,"date":"","people":[],"links":[secondary],"due":"none","days":"","fixed":"","time":"","priority":null,"labels":"","description":""}),
    );
    let id = save(
        &mut m,
        "task",
        None,
        json!({"title":"mc85dk","workspace":primary}),
    );
    for ws in [&primary, &secondary] {
        assert_eq!(listed(&mut m, ws)[0]["id"], id);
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

#[test]
fn new_profiles_assign_the_same_self_after_reopening() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("mx5v89");
    let mut m = Client::open(&path).unwrap();
    let people = |m: &mut Client| {
        let people = json!({"op":"screen","view":"people"}).to_string();
        serde_json::from_str::<Value>(&m.call(&people)).unwrap()["rows"].clone()
    };
    let first = people(&mut m);
    assert_eq!(first.as_array().unwrap().len(), 1);
    let task = json!({"op":"act","act":"add_task","title":"4yfh2k"}).to_string();
    let task: Value = serde_json::from_str(&m.call(&task)).unwrap();
    drop(m);
    let mut m = Client::open(&path).unwrap();
    m.call(&json!({"op":"act","act":"sweep"}).to_string());
    assert_eq!(people(&mut m), first);
    let s = Store::open(path).unwrap();
    let me = s
        .people()
        .unwrap()
        .into_iter()
        .filter(|p| p.is_self)
        .collect::<Vec<_>>();
    assert_eq!(me.len(), 1);
    let task = s.task(task["id"].as_str().unwrap()).unwrap();
    assert_eq!(task.assignee_ids, [me[0].id.clone()]);
}

#[test]
fn preview_large_documents_from_a_private_directory_without_overwriting_files() {
    let root = tempfile::tempdir().unwrap();
    let mut m = Client::open(root.path().join("ws72q5")).unwrap();
    let id = save(
        &mut m,
        "artifact",
        None,
        json!({"title":"9xam83","body":"j5evb3"}),
    );
    let values = |m: &mut Client| {
        send(m, json!({"action":"edit","kind":"artifact","id":id}))["values"].clone()
    };
    for i in 0..5 {
        let asset = root.path().join(format!("g5m47s{i}.txt"));
        std::fs::write(&asset, vec![b'a' + i; 3_500_000]).unwrap();
        let v = values(&mut m);
        send(
            &mut m,
            json!({"action":"add_asset","id":id,"path":asset,"stamp":v["stamp"]}),
        );
    }
    let v = values(&mut m);
    let cache = root.path().join("c5j3ya");
    let request = json!({"op":"native","action":"preview","id":id,"values":v,"cache":cache});
    let page = send(&mut m, request.clone());
    assert_eq!(page["assets"].as_array().unwrap().len(), 5);
    assert!(page.to_string().len() < 10000);
    for file in page["assets"].as_array().unwrap() {
        let bytes = std::fs::read(cache.join(file["slot"].as_str().unwrap())).unwrap();
        assert_eq!(bytes.len(), 3_500_000);
        assert_eq!(
            bytes[0],
            b'a' + file["name"].as_str().unwrap().as_bytes()[6] - b'0'
        );
    }
    let result: Value = serde_json::from_str(&m.call(&request.to_string())).unwrap();
    assert!(result.get("error").is_some());
    assert_eq!(std::fs::read_dir(cache).unwrap().count(), 5);
}

#[test]
fn edit_preview_compose_restore_and_export_artifacts_offline() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("sc8zv5");
    let mut m = Client::open(&path).unwrap();
    let task = save(&mut m, "task", None, json!({"title":"v49p3t"}));
    let id = save(
        &mut m,
        "artifact",
        None,
        json!({"title":"4mf9ba","task":task,"body":"# 吾輩は猫である。"}),
    );
    let edit = |m: &mut Client| {
        send(m, json!({"action":"edit","kind":"artifact","id":id}))["values"].clone()
    };
    let initial = edit(&mut m);
    let file = root.path().join("r3v9dh.txt");
    std::fs::write(&file, "h8p5vj").unwrap();
    send(
        &mut m,
        json!({"action":"add_asset","id":id,"path":file,"stamp":initial["stamp"]}),
    );
    save(
        &mut m,
        "artifact",
        Some(&id),
        json!({"format":"html","body":"<b>名前はまだ無い。</b>"}),
    );
    let mut v = edit(&mut m);
    let page = send(&mut m, json!({"action":"preview","id":id,"values":v}));
    assert!(page["html"]
        .as_str()
        .unwrap()
        .contains("<b>名前はまだ無い。</b>"));
    assert_eq!(page["assets"][0]["name"], "r3v9dh.txt");
    v["version"] = json!("1");
    let first = send(&mut m, json!({"action":"preview","id":id,"values":v}));
    assert!(first["html"]
        .as_str()
        .unwrap()
        .contains("<h1>吾輩は猫である。</h1>"));
    assert_eq!(first["assets"], json!([]));
    let stale = m.call(
        &json!({"op":"native","action":"restore","id":id,"n":1,"stamp":initial["stamp"]})
            .to_string(),
    );
    assert!(serde_json::from_str::<Value>(&stale).unwrap()["error"].is_string());
    send(
        &mut m,
        json!({"action":"restore","id":id,"n":2,"stamp":v["stamp"]}),
    );
    let parent = save(
        &mut m,
        "artifact",
        None,
        json!({"title":"h5r9mg","format":"composed","parts":id}),
    );
    let form = send(
        &mut m,
        json!({"action":"edit","kind":"artifact","id":parent}),
    );
    let preview = send(
        &mut m,
        json!({"action":"preview","id":parent,"values":form["values"]}),
    );
    assert!(preview["html"]
        .as_str()
        .unwrap()
        .contains("吾輩は猫である。"));
    let zip = root.path().join("rpa4w7.zip");
    send(
        &mut m,
        json!({"action":"bundle","id":parent,"path":zip,"stamp":form["values"]["stamp"]}),
    );
    let made = view(&mut m, json!({"view":"artifacts"}));
    assert_eq!(made["rows"].as_array().unwrap().len(), 2);
    let archive = root.path().join("hz2c6t.zip");
    send(&mut m, json!({"action":"export","path":archive}));
    let mut other = Client::open(root.path().join("r8kf73")).unwrap();
    send(&mut other, json!({"action":"import","path":archive}));
    let restored = edit(&mut other);
    assert_eq!(restored["task"], task);
    let page = send(&mut other, json!({"action":"preview","id":id,"values":v}));
    assert_eq!(page, first);
    let latest = send(
        &mut other,
        json!({"action":"preview","id":id,"values":restored}),
    );
    assert_eq!(latest["assets"][0]["name"], "r3v9dh.txt");
    drop(m);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.task_artifacts(&task).unwrap()[0].id, id);
    assert_eq!(s.artifact_versions(&id).unwrap()[0].restored, Some(2));
    assert_eq!(s.artifact_file(&id, "r3v9dh.txt").unwrap(), b"h8p5vj");
    let (a, files) = s.artifact_download(&s.artifact(&parent).unwrap()).unwrap();
    assert_eq!(
        std::fs::read(zip).unwrap(),
        malakt_core::artifact::bundle(&a, &files).unwrap()
    );
}

#[test]
fn moving_to_unfiled_requires_explicitly_removing_all_secondary_workspaces() {
    let root = tempfile::tempdir().unwrap();
    let mut m = Client::open(root.path().join("m5tj2k")).unwrap();
    let primary = space(&mut m, "c86bf2", None);
    let link = space(&mut m, "b3td7n", None);
    let id = save(
        &mut m,
        "task",
        None,
        json!({"title":"7hjf4s","workspace":primary}),
    );
    save(&mut m, "task", Some(&id), json!({"links":link}));
    let original = send(&mut m, json!({"action":"edit","kind":"task","id":id}))["values"].clone();
    let mut fields = original.clone();
    fields["workspace"] = json!("");
    let result=m.call(&json!({"op":"native","action":"save","kind":"task","id":id,"original":original,"values":fields}).to_string());
    assert!(serde_json::from_str::<Value>(&result).unwrap()["error"]
        .as_str()
        .unwrap()
        .contains("副所属"));
    let held = send(&mut m, json!({"action":"edit","kind":"task","id":id}));
    assert_eq!(held["values"], original);
    save(
        &mut m,
        "task",
        Some(&id),
        json!({"workspace":"","links":""}),
    );
    for ws in [primary, link] {
        assert!(listed(&mut m, &ws).is_empty());
    }
    assert_eq!(listed(&mut m, "unfiled")[0]["id"], id);
}

#[test]
fn settings_pages_themes_and_bot_styles_follow_the_open_profile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("w96h4c");
    let mut client = Client::open(&path).unwrap();
    let request = json!({"view":"settings"});
    let first = view(&mut client, request.clone());
    assert_eq!(first["pages"].as_array().unwrap().len(), 11);
    assert_eq!(view(&mut client, request.clone()), first);
    for (index, id) in ["Accent", "Light", "Dark"].into_iter().enumerate() {
        let row = setting(&mut client, id);
        for name in ["sky", "forest", "dusk"] {
            let color = malakt_core::appearance::scene_colors(name).unwrap()[index];
            assert!(row["choices"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["id"] == name && v["name"] == color));
        }
    }
    let chosen = |client: &mut Client| {
        let themes = setting(client, "Themes")["choices"].clone();
        let on = |theme: &&Value| theme["on"] == true;
        let theme = themes.as_array().unwrap().iter().find(on).cloned();
        theme.unwrap()["id"].clone()
    };
    let themes = setting(&mut client, "Themes")["choices"].clone();
    for theme in themes.as_array().unwrap() {
        put(&mut client, "settings", "", json!({"preset":theme["id"]}));
        assert_eq!(chosen(&mut client), theme["id"]);
    }
    let bot = make(
        &mut client,
        "bot",
        None,
        json!({"name":"d3gt4f","instructions":"q6h8fa","background":"fade:#112233,#abcdef sparkle","bubbles":"bot:#123456,#ffffff me:#eef1fe,#334455","checkIn":"09:05","model":"j4gq1i"}),
    );
    act(&mut client, json!({"act":"main_bot","id":bot}));
    put(
        &mut client,
        "settings",
        "",
        json!({"AiArrange":"true","AiTrack":"true","TextZoom":"125","TaskRemember":"false","WorkspaceAiIcon":"false","DoneOn":"true","AutoLock":"5","LockedNotices":"hidden"}),
    );
    let old = view(&mut client, request.clone());
    drop(client);
    let mut pc = Store::open(&path).unwrap();
    assert_eq!(pc.main_ai_bot().unwrap().id, bot);
    assert_eq!(pc.setting("text.zoom").unwrap().as_deref(), Some("125"));
    assert!(!pc.task_prefs().unwrap().remember_quick);
    assert!(pc.done_notices().unwrap().enabled);
    let mut reopened = Client::open(&path).unwrap();
    assert_eq!(view(&mut reopened, request), old);
    let talk = view(&mut reopened, json!({"view":"talk","bot":bot}));
    let layers = talk["look"]["layers"].as_array().unwrap();
    assert_eq!(layers[0]["colors"][0], "#112233");
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[1]["kind"], "sparkle");
    assert_eq!(talk["bubbles"]["light"]["bot"]["fill"], "#123456ff");
    assert_eq!(talk["botModel"], "j4gq1i");
    let daily = format!("mobile.daily.{bot}");
    let check_in = |pc: &Store| pc.ai_bot(&bot).unwrap().check_in;
    assert_eq!(check_in(&pc).as_deref(), Some("09:05"));
    assert_eq!(pc.setting(&daily).unwrap().as_deref(), Some("1"));
    put(&mut reopened, "bot", &bot, json!({"checkIn":null}));
    assert_eq!(check_in(&pc), None);
    assert_eq!(pc.setting(&daily).unwrap(), None);
    pc.set_setting("color.accent", Some("#356781")).unwrap();
    put(&mut reopened, "settings", "", json!({"TextZoom":"110"}));
    assert_eq!(
        pc.setting("color.accent").unwrap().as_deref(),
        Some("#356781")
    );
    let mut second = Client::open(dir.path().join("p4k1vm")).unwrap();
    assert_eq!(chosen(&mut second), "standard");
    let base = view(&mut second, json!({"view":"base"}));
    assert_eq!(base["arrange"], false);
    assert_eq!(base["autoLock"], 30);
    put(&mut second, "settings", "", json!({"AutoLock":""}));
    drop(second);
    let mut second = Client::open(dir.path().join("p4k1vm")).unwrap();
    assert_eq!(
        view(&mut second, json!({"view":"base"}))["autoLock"],
        Value::Null
    );
    assert_eq!(setting(&mut second, "AutoLock")["value"], "");
}

#[test]
fn device_notifications_follow_the_profile_and_respect_title_privacy() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("z3un9v")).unwrap();
    put(
        &mut m,
        "settings",
        "",
        json!({"days":"0,1","hour":"11","LockedNotices":"hidden"}),
    );
    let due = malakt_core::view::add_days(&malakt_core::view::today(), 4);
    let id = save(&mut m, "task", None, json!({"title":"ov2n7j","due":due}));
    let plan = send(&mut m, json!({"action":"alerts"}));
    assert_eq!(plan["alerts"].as_array().unwrap().len(), 2);
    assert!(!plan.to_string().contains("ov2n7j"));
    put(&mut m, "settings", "", json!({"LockedNotices":"title"}));
    assert_eq!(
        send(&mut m, json!({"action":"alerts"}))["alerts"][0]["title"],
        "ov2n7j"
    );
    save(&mut m, "task", Some(&id), json!({"status":"completed"}));
    assert_eq!(
        send(&mut m, json!({"action":"alerts"}))["alerts"],
        json!([])
    );
}

#[test]
fn named_colors_can_be_saved_and_reapplied_after_reopening() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("mngyr4");
    let mut m = Client::open(&path).unwrap();
    for (key, value) in [
        ("Accent", "#127369"),
        ("theme", "dark"),
        ("AiEffort", "xhigh"),
        ("presetName", "mb2wn8"),
        ("Accent", "#997799"),
        ("theme", "light"),
    ] {
        put(&mut m, "settings", "", json!({key:value}));
    }
    drop(m);
    let mut m = Client::open(&path).unwrap();
    assert_eq!(setting(&mut m, "AiEffort")["value"], "xhigh");
    let themes = setting(&mut m, "Themes");
    let preset = themes["choices"].as_array().unwrap().last().unwrap();
    assert_eq!(preset["name"], "mb2wn8");
    put(&mut m, "settings", "", json!({"preset":preset["id"]}));
    assert_eq!(view(&mut m, json!({"view":"look"}))["theme"], "dark");
    assert_eq!(setting(&mut m, "Accent")["value"], "#127369");
}

#[test]
fn caldav_accounts_link_workspaces_without_exporting_credentials() {
    use malakt_caldav::http::Found;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("y4g5wq");
    let mut m = Client::open(&path).unwrap();
    let ws = space(&mut m, "6g84t4", None);
    let mut db = Store::open(&path).unwrap();
    let a = db
        .add_caldav_account(
            "https://w4m65p.example",
            "m4ufy3",
            "v9c7te",
            &[],
            &[Found {
                href: "/j7c4vc/".into(),
                name: "g557p8".into(),
                read_only: false,
            }],
        )
        .unwrap();
    let catalog = send(&mut m, json!({"action":"caldav","command":"list"}));
    let cal = &catalog["accounts"][0]["calendars"][0]["id"];
    let changed = send(
        &mut m,
        json!({"action":"caldav","command":"link","values":{"id":a.id,"calendar":cal,"workspace":ws}}),
    );
    assert_eq!(changed["accounts"][0]["calendars"][0]["workspace"], ws);
    assert_eq!(
        db.caldav_calendar_of(&ws).unwrap().unwrap().account_id,
        a.id
    );
    assert!(!changed.to_string().contains("token"));
    let freed = send(
        &mut m,
        json!({"action":"caldav","command":"link","values":{"id":a.id,"calendar":cal,"workspace":""}}),
    );
    assert_eq!(
        freed["accounts"][0]["calendars"][0]["workspace"],
        Value::Null
    );
    assert!(db.caldav_calendar_of(&ws).unwrap().is_none());
    let out = send(
        &mut m,
        json!({"action":"caldav","command":"remove","values":{"id":a.id}}),
    );
    assert_eq!(out["accounts"], json!([]));
    assert!(db.workspace(&ws).is_ok());
}

#[test]
fn installed_wasm_reads_real_mobile_tasks_and_runs_all_four_exports() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("z6tr3s")).unwrap();
    let ws = space(&mut m, "g5v42w", None);
    let id = save(
        &mut m,
        "task",
        None,
        json!({"title":"吾輩は猫である。","workspace":ws,"description":"名前はまだ無い。".repeat(1000)}),
    );
    let pkg = send(&mut m, json!({"action":"plugin","command":"list"}));
    let p = &pkg["packages"][0];
    let mut settings = p["settings"].clone();
    settings["heading"] = json!("s5f56r");
    send(
        &mut m,
        json!({"action":"plugin","command":"save","values":{"id":p["id"],"settings":settings.to_string()}}),
    );
    for c in p["commands"].as_array().unwrap() {
        let target = if c["on"] == "workspace" { &ws } else { &id };
        let r = send(
            &mut m,
            json!({"action":"plugin","command":"run","values":{"id":p["id"],"command":c["id"],"export":c["export"],"target":target}}),
        );
        if c["export"] == "command" || c["export"] == "tool" {
            let out = r["output"].as_str().unwrap();
            assert!(
                out.contains("吾輩は猫である。") && out.contains("s5f56r"),
                "{out}"
            );
        }
    }
}

#[test]
fn external_notifications_respect_filters_and_only_prepare_a_draft() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("w7a4ss")).unwrap();
    let id = make(
        &mut m,
        "catch",
        None,
        json!({"name":"cm58rr","app":"c77xj9","text":"d4v4w5","skip":"s8qk4r","enabled":true,"prompt":"g6k2he"}),
    );
    let capture = json!({"action":"incoming","command":"capture","values":{"source":"browser","app":"c77xj9","title":"d4v4w5","body":"p34p7s"}});
    assert_eq!(send(&mut m, capture.clone())["changed"], false);
    put(&mut m, "settings", "", json!({"AiCatchBrowser":"true"}));
    let mut excluded = capture.clone();
    excluded["values"]["body"] = json!("s8qk4r");
    assert_eq!(send(&mut m, excluded)["changed"], false);
    assert_eq!(send(&mut m, capture.clone())["changed"], true);
    let again = send(&mut m, capture.clone());
    assert_eq!(again["changed"], false);
    let key = &again["items"][0]["id"];
    let draft = send(
        &mut m,
        json!({"action":"incoming","command":"draft","values":{"id":key}}),
    );
    assert!(draft["message"].as_str().unwrap().contains("g6k2he"));
    let done = send(
        &mut m,
        json!({"action":"incoming","command":"dismiss","values":{"id":key}}),
    );
    assert_eq!(done["items"], json!([]));
    for n in 1..=101 {
        let item = json!({"action":"incoming","command":"capture","values":{"source":"browser","app":"c77xj9","title":"d4v4w5","body":n.to_string()}});
        let got = send(&mut m, item);
        assert_eq!(got["items"].as_array().unwrap().len(), n);
    }
    act(&mut m, json!({"act":"drop","kind":"catch","id":id}));
    assert_eq!(send(&mut m, capture)["changed"], false);
}

#[test]
fn a_removed_person_leaves_the_list_of_people() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("vm2duz")).unwrap();
    let id = make(&mut m, "person", None, json!({"name":"vp9d2x"}));
    let listed = |m: &mut Client| {
        let people = view(m, json!({"view":"people"}));
        people["rows"].to_string().contains("vp9d2x")
    };
    assert!(listed(&mut m));
    act(&mut m, json!({"act":"drop","kind":"person","id":id}));
    assert!(!listed(&mut m));
}

#[test]
fn settings_actions_have_a_destination_in_both_clients() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("mp85qm")).unwrap();
    let shown = view(&mut m, json!({"view":"settings"}));
    let clients = [
        include_str!("../ios/Settings.swift"),
        include_str!("../android/src/main/kotlin/app/malakt/mobile/Settings.kt"),
    ];
    assert_eq!(
        shown["pages"].as_array().unwrap().len(),
        malakt_mobile::settings_catalog().as_array().unwrap().len()
    );
    for category in shown["pages"].as_array().unwrap() {
        for section in category["sections"].as_array().unwrap() {
            for row in section["rows"].as_array().unwrap() {
                let id = row["id"].as_str().unwrap();
                let look = row["look"].as_str().unwrap();
                for client in clients {
                    assert!(client.contains(&format!("\"{look}\"")), "{id}: {look}");
                }
                if row["field"].is_string() {
                    assert!(row["value"].is_string(), "{id}");
                }
            }
        }
    }
}

#[test]
fn removing_a_workspace_and_its_local_tasks_is_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path().join("en3tk6")).unwrap();
    let ws = space(&mut client, "pf76qy", None);
    save(
        &mut client,
        "task",
        None,
        json!({"title":"ky88r2","workspace":ws}),
    );
    act(&mut client, json!({"act":"delete_workspace","id":ws}));
    let shell = view(&mut client, json!({"view":"shell"}));
    assert_eq!(shell["workspaces"], json!([]));
    assert!(listed(&mut client, "all").is_empty());
}

#[test]
fn desktop_services_are_selectable_and_file_intake_reuses_existing_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("w5p6zy");
    let mut m = Client::open(&db).unwrap();
    let ws = space(&mut m, "bxza5w", None);
    let list = send(&mut m, json!({"action":"caldav","command":"list"}));
    let services = list["services"].as_array().unwrap();
    for kind in malakt_caldav::service::Kind::SERVICES {
        assert!(services
            .iter()
            .any(|r| r["id"] == kind.tag() && r["name"] == kind.name()));
    }
    let path = dir.path().join("s1nv8q.data");
    std::fs::write(
        &path,
        "Task ID,Task Name,Task Content,Status\nbkv81n,pq2zvc,k5qfgp,complete\n",
    )
    .unwrap();
    let req = json!({"action":"caldav","command":"import","values":{"path":path,"workspace":ws,"provider":"clickup"}});
    send(&mut m, req.clone());
    send(&mut m, req);
    let store = Store::open(&db).unwrap();
    let tasks = store
        .tasks(malakt_core::Scope::All, &Default::default())
        .unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "pq2zvc");
    assert_eq!(tasks[0].workspace_id.as_deref(), Some(ws.as_str()));
    assert_eq!(tasks[0].status, Status::Completed);
}

#[test]
fn wasi_programs_keep_arguments_pipes_and_profiles_separate() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("wj5s2vf.sqlite3");
    let path = dir.path().join("y53rh8.wasm");
    let bytes=wat::parse_str(r#"(module
        (import "wasi_snapshot_preview1" "args_get" (func $args (param i32 i32)(result i32)))
        (import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32)(result i32)))
        (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32)(result i32)))
        (memory (export "memory") 1)
        (func (export "_start")
            (drop (call $args (i32.const 64) (i32.const 256)))
            (i32.store (i32.const 0) (i32.load (i32.const 68)))
            (i32.store (i32.const 4) (i32.const 6))
            (drop (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 24)))
            (i32.store (i32.const 0) (i32.const 20000))
            (i32.store (i32.const 4) (i32.const 8192))
            (drop (call $read (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 4)))
            (drop (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 24)))))"#).unwrap();
    assert_eq!(
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes),
        include_str!("fixtures/pipe.b64").trim()
    );
    std::fs::write(&path, bytes).unwrap();
    let mut client = Client::open(&profile).unwrap();
    let list = send(
        &mut client,
        json!({"action":"program","command":"install","name":"y53rh8","path":path}),
    );
    drop(client);
    let mut client = Client::open(&profile).unwrap();
    assert_eq!(
        send(&mut client, json!({"action":"program","command":"list"})),
        list
    );
    assert_eq!(
        send(&mut client, json!({"action":"console","line":"programs"}))["output"],
        "y53rh8"
    );
    let reply = send(
        &mut client,
        json!({"action":"console","line":"run y53rh8 'af 76d'"}),
    );
    assert_eq!(reply["output"], "af 76d");
    save(
        &mut client,
        "task",
        None,
        json!({"title":"吾輩は猫である。"}),
    );
    let out = send(
        &mut client,
        json!({"action":"console","line":"tasks | run y53rh8 qx7hvb | grep 吾輩"}),
    );
    assert!(out["output"].as_str().unwrap().starts_with("qx7hvb"));
    let mut other = Client::open(dir.path().join("zf8u2n.sqlite3")).unwrap();
    assert_eq!(
        send(&mut other, json!({"action":"program","command":"list"}))["items"],
        json!([])
    );
    assert_eq!(
        send(
            &mut client,
            json!({"action":"program","command":"remove","name":"y53rh8","path":list["items"][0]["hash"]})
        )["items"],
        json!([])
    );
}

#[test]
fn a_command_shows_everything_it_printed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2m.wasm");
    let bytes = wat::parse_str(
        r#"(module
        (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32)(result i32)))
        (memory (export "memory") 1)
        (func (export "_start") (local $n i32)
            (memory.fill (i32.const 64) (i32.const 97) (i32.const 50000))
            (i32.store (i32.const 0) (i32.const 64))
            (i32.store (i32.const 4) (i32.const 50000))
            (loop $again
                (drop (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 24)))
                (local.set $n (i32.add (local.get $n) (i32.const 1)))
                (br_if $again (i32.lt_u (local.get $n) (i32.const 6))))))"#,
    )
    .unwrap();
    std::fs::write(&path, bytes).unwrap();
    let mut client = Client::open(dir.path().join("t4hz9w.sqlite3")).unwrap();
    send(
        &mut client,
        json!({"action":"program","command":"install","name":"q7xk2m","path":path}),
    );
    let reply = send(&mut client, json!({"action":"console","line":"run q7xk2m"}));
    assert_eq!(reply["output"], "a".repeat(300_000));
}

#[test]
fn enabled_plugin_follows_the_profile_and_shows_its_own_columns_fields_commands_and_tools() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v3m6fb.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let task = store.add_task_in(None, "q546rn").unwrap();
    store
        .create_task(
            None,
            &TaskDraft {
                parent_id: Some(task.id.clone()),
                ..TaskDraft::titled("nm7v4s")
            },
        )
        .unwrap();
    drop(store);
    let mut client = Client::open(&path).unwrap();
    let sheet = json!({"view":"task","id":task.id});
    assert_eq!(view(&mut client, sheet.clone())["plugins"], json!([]));
    let v = json!({"id":"bundled"});
    send(
        &mut client,
        json!({"action":"plugin","command":"enable","values":v}),
    );
    drop(client);
    let mut client = Client::open(&path).unwrap();
    let detail = view(&mut client, sheet.clone());
    assert_eq!(detail["plugins"][0]["actions"].as_array().unwrap().len(), 1);
    assert_eq!(detail["plugins"][0]["actions"][0]["id"], "copy");
    assert!(detail["plugins"][0]["fields"][0]["markdown"]
        .as_str()
        .unwrap()
        .contains("0 / 1"));
    let rows = listed(&mut client, "all");
    let row = rows.iter().find(|row| row["id"] == task.id).unwrap();
    assert_eq!(row["columns"][0]["name"], "サブタスク");
    assert!(row["columns"][0]["value"].as_str().unwrap().contains("0/1"));
    let tools = send(&mut client, json!({"action":"console","line":"tools"}));
    assert!(tools["output"]
        .as_str()
        .unwrap()
        .contains("task-markdown__checklist"));
    let line = format!("task-markdown__checklist {}", json!({"task_id":task.id}));
    let result = send(&mut client, json!({"action":"console","line":line}));
    assert!(result["output"].as_str().unwrap().contains("nm7v4s"));
    let mut other = Client::open(dir.path().join("h7b2qe.sqlite3")).unwrap();
    assert_eq!(
        send(&mut other, json!({"action":"plugin","command":"list"}))["packages"][0]["enabled"],
        false
    );
    send(
        &mut client,
        json!({"action":"plugin","command":"disable","values":v}),
    );
    assert_eq!(view(&mut client, sheet)["plugins"], json!([]));
}

#[test]
fn periodic_jobs_create_due_tasks_once_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a34sfe.sqlite3");
    let mut s = Store::open(&path).unwrap();
    let before = "2025-03-02 12:00";
    let rule = s.create_schedule(None, "qv5k2r", None, before).unwrap();
    s.update_schedule(
        &rule.id,
        &malakt_core::schedule::SchedulePatch {
            enabled: Some(true),
            ..Default::default()
        },
        before,
    )
    .unwrap();
    drop(s);
    let mut m = Client::open(&path).unwrap();
    assert_eq!(
        send(&mut m, json!({"action":"job","command":"settings"}))["auto"],
        false
    );
    let tick = json!({"action":"job","command":"tick"});
    assert_eq!(send(&mut m, tick.clone())["changed"], true);
    drop(m);
    let mut m = Client::open(&path).unwrap();
    assert_eq!(send(&mut m, tick)["changed"], false);
    let made = |t: &Value| t["title"] == "qv5k2r";
    assert_eq!(listed(&mut m, "all").iter().filter(|t| made(t)).count(), 1);
}

#[test]
fn mobile_task_and_schedule_files_use_separate_parents_and_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path().join("yg2d5")).unwrap();
    let source = dir.path().join("g3k4v.txt");
    std::fs::write(&source, "吾輩は猫である。").unwrap();
    for kind in ["schedule", "task"] {
        let schedule = kind == "schedule";
        let parent = if schedule {
            make(&mut client, kind, None, json!({"name":"名前はまだ無い。"}))
        } else {
            save(&mut client, kind, None, json!({"title":"名前はまだ無い。"}))
        };
        let files = |client: &mut Client| -> Vec<(String, String)> {
            let (rows, name) = if schedule {
                let shown = view(client, json!({"view":"auto","kind":"schedule"}));
                let fields = shown["rows"][0]["fields"].as_array().unwrap().clone();
                let kept = fields.into_iter().find(|field| field["id"] == "files");
                (kept.unwrap()["rows"].clone(), "text")
            } else {
                let sheet = view(client, json!({"view":"task","id":parent}));
                (sheet["files"].clone(), "name")
            };
            let text = |row: &Value, key: &str| row[key].as_str().unwrap().to_owned();
            rows.as_array()
                .unwrap()
                .iter()
                .map(|row| (text(row, "id"), text(row, name)))
                .collect()
        };
        let file = send(
            &mut client,
            json!({"action":"attach","id":parent,"path":source,"schedule":schedule}),
        );
        let kept = files(&mut client);
        assert_eq!(
            (&json!(kept[0].0), &json!(kept[0].1)),
            (&file["id"], &file["name"])
        );
        assert_eq!(
            file["text"]
                .as_str()
                .map(|text| text.split('(').next().unwrap()),
            (!schedule).then_some("[g3k4v.txt]")
        );
        let out = dir.path().join(file["id"].as_str().unwrap());
        send(
            &mut client,
            json!({"action":"copy_file","id":file["id"],"schedule":schedule,"path":out}),
        );
        assert_eq!(std::fs::read(out).unwrap(), std::fs::read(&source).unwrap());
        let mut detach = json!({"op":"native","action":"detach","parent":"p6txr","id":file["id"],"schedule":schedule});
        assert!(client.call(&detach.to_string()).contains("error"));
        detach["parent"] = json!(parent);
        send(&mut client, detach);
        assert!(files(&mut client).is_empty());
    }
}

#[test]
fn mobile_completion_ticket_checks_task_and_writes_the_report_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a3n76d");
    let mut client = Client::open(&path).unwrap();
    let task = save(
        &mut client,
        "task",
        None,
        json!({"title":"吾輩は猫である。"}),
    );
    let mut db = Store::open(&path).unwrap();
    let secret = db.issue_ticket(&task, None).unwrap().secret;
    let lookup = json!({"action":"ticket","secret":secret});
    let preview = send(&mut client, lookup.clone());
    assert!(!preview.to_string().contains(&secret));
    assert_eq!(preview["title"], "吾輩は猫である。");
    save(
        &mut client,
        "task",
        Some(&task),
        json!({"title":"名前はまだ無い。"}),
    );
    let mut request = json!({"op":"native","action":"ticket","secret":secret,"expected":preview["stamp"],"body":"吾輩は猫である。"});
    let err: Value = serde_json::from_str(&client.call(&request.to_string())).unwrap();
    assert!(err["error"].is_string());
    assert_eq!(db.active_ticket_count(&task).unwrap(), 1);
    request["expected"] = send(&mut client, lookup)["stamp"].clone();
    let confirmed = send(&mut client, request.clone());
    assert!(confirmed["id"].is_string());
    let used: Value = serde_json::from_str(&client.call(&request.to_string())).unwrap();
    assert!(used["error"].is_string());
    assert_eq!(db.active_ticket_count(&task).unwrap(), 0);
    assert_eq!(db.comments(&task).unwrap().len(), 1);
    assert_eq!(db.task(&task).unwrap().status, Status::Completed);
}

#[test]
fn saved_theme_edits_preserve_the_active_palette_and_require_the_original_list() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("g7kb3q");
    let mut m = Client::open(&path).unwrap();
    put(&mut m, "settings", "", json!({"Accent":"#3727AA"}));
    for name in ["kr5z8q", "t2mp7j"] {
        put(&mut m, "settings", "", json!({"presetName":name}));
    }
    let reject = |m: &mut Client, key: &str, value: &str| {
        let request =
            json!({"op":"act","act":"put","kind":"settings","id":"","key":key,"value":value});
        let answer: Value = serde_json::from_str(&m.call(&request.to_string())).unwrap();
        assert!(answer["error"].is_string(), "{key} {value}");
    };
    let first = setting(&mut m, "Themes")["choices"][0]["name"].clone();
    reject(&mut m, "rename.saved-0", " t2mp7j ");
    reject(&mut m, "rename.saved-0", "");
    reject(&mut m, "rename.saved-1", first.as_str().unwrap());
    reject(
        &mut m,
        "rename.saved-0",
        malakt_core::appearance::THEMES[0].name,
    );
    reject(&mut m, "remove.saved-0", "t2mp7j");
    reject(&mut m, "remove.saved-7", "kr5z8q");
    reject(&mut m, "Accent", "z8y7j3");
    let look = json!({"view":"look"});
    let before = view(&mut m, look.clone());
    put(&mut m, "settings", "", json!({"rename.saved-1":" m93vjk "}));
    put(&mut m, "settings", "", json!({"remove.saved-0":"kr5z8q"}));
    reject(&mut m, "remove.saved-0", "kr5z8q");
    drop(m);
    let mut m = Client::open(&path).unwrap();
    let saved = Store::open(&path).unwrap().setting("presets").unwrap();
    let list: Vec<Value> = serde_json::from_str(&saved.unwrap()).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["name"], "m93vjk");
    assert_eq!(list[0]["accent"], "#3727AA");
    put(&mut m, "settings", "", json!({"remove.saved-0":"m93vjk"}));
    assert_eq!(view(&mut m, look), before);
    assert!(Store::open(path)
        .unwrap()
        .setting("presets")
        .unwrap()
        .is_none());
}

fn acp_fixture(first: &str, second: &str) -> Vec<u8> {
    let result = |id: u8, result: Value| json!({"jsonrpc":"2.0","id":id,"result":result});
    let chunk = |text: &str| json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"x3b6rn","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}});
    let frames = [
        result(1, json!({"protocolVersion":1,"agentCapabilities":{}})),
        result(
            2,
            json!({"sessionId":"x3b6rn","models":{"currentModelId":"xn3v7k","availableModels":[{"modelId":"xn3v7k","name":"xn3v7k"}]}}),
        ),
        chunk(first),
        chunk(second),
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"x3b6rn","update":{"sessionUpdate":"usage_update","used":73,"size":8192}}}),
        result(4, json!({"stopReason":"end_turn"})),
    ];
    let mut data = String::new();
    let mut calls = String::new();
    for (i, msg) in frames.iter().enumerate() {
        let bytes = format!("{msg}\n");
        let start = 128 + i * 1024;
        let escaped: String = bytes.bytes().map(|b| format!("\\{b:02x}")).collect();
        data.push_str(&format!(r#"(data (i32.const {start}) "{escaped}")"#));
        if i < 3 {
            calls.push_str("(call $consume)(if (i32.eqz (i32.load (i32.const 16))) (then return))");
        }
        let cut = bytes.len() - 3;
        calls.push_str(&format!("(call $send (i32.const {start})(i32.const {cut}))(call $send (i32.const {})(i32.const 3))",start+cut));
    }
    wat::parse_str(format!(r#"(module
        (import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32)(result i32)))
        (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32)(result i32)))
        (memory (export "memory") 1)
        {data}
        (func $consume
            (loop $more
                (i32.store (i32.const 0) (i32.const 8192))
                (i32.store (i32.const 4) (i32.const 57344))
                (drop (call $read (i32.const 0)(i32.const 0)(i32.const 1)(i32.const 16)))
                (br_if $more (if (result i32) (i32.load (i32.const 16))
                    (then (i32.ne (i32.load8_u (i32.add (i32.const 8191) (i32.load (i32.const 16)))) (i32.const 10)))
                    (else (i32.const 0))))))
        (func $send (param i32 i32)
            (i32.store (i32.const 0) (local.get 0))
            (i32.store (i32.const 4) (local.get 1))
            (drop (call $write (i32.const 1)(i32.const 0)(i32.const 1)(i32.const 16))))
        (func (export "_start") {calls}))"#)).unwrap()
}

#[test]
fn the_screen_tests_have_an_agent_that_asks_for_a_command() {
    let bytes = acp_fixture(
        r#"{"tool":"run_shell","#,
        r#""args":{"command":"吾輩は猫である。"}}"#,
    );
    assert_eq!(
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes),
        include_str!("fixtures/shell.b64").trim()
    );
}

fn echo_fixture() -> Vec<u8> {
    let around = json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"x3b6rn","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"@"}}}}).to_string();
    let (before, after) = around.split_once('@').unwrap();
    let parts = [
        json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentCapabilities":{}}}).to_string() + "\n",
        json!({"jsonrpc":"2.0","id":2,"result":{"sessionId":"x3b6rn","models":{"currentModelId":"xn3v7k","availableModels":[{"modelId":"xn3v7k","name":"xn3v7k"}]}}}).to_string() + "\n",
        before.to_owned(),
        format!("{after}\n"),
        json!({"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}}).to_string() + "\n",
        "名前はまだ無い。\"".to_owned(),
        r#"{\"tool"#.to_owned(),
    ];
    let mut data = String::new();
    let mut say = vec![];
    for (i, part) in parts.iter().enumerate() {
        let start = 128 + i * 512;
        let escaped: String = part.bytes().map(|b| format!("\\{b:02x}")).collect();
        data.push_str(&format!(r#"(data (i32.const {start}) "{escaped}")"#));
        say.push(format!(
            "(call $send (i32.const {start})(i32.const {}))",
            part.len()
        ));
    }
    let mark = 128 + 6 * 512;
    let fallback = 128 + 5 * 512;
    let [hello, session, before, after, done, ..] = say.as_slice() else {
        unreachable!()
    };
    wat::parse_str(format!(r#"(module
        (import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32)(result i32)))
        (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32)(result i32)))
        (memory (export "memory") 32)
        {data}
        (func $consume (result i32) (local $end i32)
            (local.set $end (i32.const 8192))
            (loop $more
                (i32.store (i32.const 0) (local.get $end))
                (i32.store (i32.const 4) (i32.const 65536))
                (drop (call $read (i32.const 0)(i32.const 0)(i32.const 1)(i32.const 16)))
                (local.set $end (i32.add (local.get $end) (i32.load (i32.const 16))))
                (br_if $more (if (result i32) (i32.load (i32.const 16))
                    (then (i32.ne (i32.load8_u (i32.sub (local.get $end) (i32.const 1))) (i32.const 10)))
                    (else (i32.const 0)))))
            (local.get $end))
        (func $send (param i32 i32)
            (i32.store (i32.const 0) (local.get 0))
            (i32.store (i32.const 4) (local.get 1))
            (drop (call $write (i32.const 1)(i32.const 0)(i32.const 1)(i32.const 16))))
        (func (export "_start") (local $at i32) (local $end i32) (local $from i32)
            (if (i32.eq (call $consume) (i32.const 8192)) (then return))
            {hello}
            (if (i32.eq (call $consume) (i32.const 8192)) (then return))
            {session}
            (local.set $end (call $consume))
            (if (i32.eq (local.get $end) (i32.const 8192)) (then return))
            (local.set $from (i32.const {fallback}))
            (local.set $at (i32.const 8192))
            (loop $next
                (if (i64.eq (i64.and (i64.load (local.get $at)) (i64.const 0xffffffffffffff)) (i64.load (i32.const {mark})))
                    (then (local.set $from (local.get $at))))
                (local.set $at (i32.add (local.get $at) (i32.const 1)))
                (br_if $next (i32.lt_u (local.get $at) (local.get $end))))
            (local.set $at (local.get $from))
            (loop $next
                (local.set $at (i32.add (local.get $at) (i32.const 1)))
                (br_if $next (i32.or
                    (i32.ne (i32.load8_u (local.get $at)) (i32.const 34))
                    (i32.eq (i32.load8_u (i32.sub (local.get $at) (i32.const 1))) (i32.const 92)))))
            {before}
            (call $send (local.get $from) (i32.sub (local.get $at) (local.get $from)))
            {after}
            {done}))"#)).unwrap()
}

#[test]
fn the_screen_tests_have_an_agent_that_asks_for_the_change_it_was_told() {
    let bytes = echo_fixture();
    assert_eq!(
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes),
        include_str!("fixtures/echo.b64").trim()
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("w5nk8t.wasm");
    std::fs::write(&path, bytes).unwrap();
    let mut client = Client::open(dir.path().join("c7jx3p.sqlite3")).unwrap();
    let list = send(
        &mut client,
        json!({"action":"program","command":"install","name":"w5nk8t","path":path}),
    );
    let hash = list["items"][0]["hash"].as_str().unwrap();
    let task = act(
        &mut client,
        json!({"act":"add_task","title":"吾輩は猫である。"}),
    )["id"]
        .clone();
    let bot = make(&mut client, "bot", None, json!({"name":"q7xk2m"}));
    let chat = view(&mut client, json!({"view":"talk","bot":bot}));
    let asked = json!({"tool":"delete_task","args":{"id":task}}).to_string();
    let v = json!({"endpoint":format!("acp://local/w5nk8t/{hash}"),"model":"default","token":"","include":"true","expanded_write":"true","message":asked});
    let answer = send(
        &mut client,
        json!({"action":"ask","original":chat,"values":v}),
    );
    assert_eq!(answer["pending"]["name"], "delete_task");
    assert_eq!(answer["pending"]["confirm"], true);
    assert_eq!(answer["pending"]["target"], "吾輩は猫である。");
}

#[test]
fn a_removed_attachment_comes_back_with_undo() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("g3k4v.txt");
    std::fs::write(&source, "吾輩は猫である。").unwrap();
    let mut client = Client::open(dir.path().join("p8wd4z")).unwrap();
    let task = act(&mut client, json!({"act":"add_task","title":"q7xk2m"}))["id"].clone();
    let schedule = make(&mut client, "schedule", None, json!({"name":"t4hz9w"}));
    for (schedule, parent) in [(false, task), (true, json!(schedule))] {
        let file = send(
            &mut client,
            json!({"action":"attach","id":parent,"path":source,"schedule":schedule}),
        );
        let out = dir.path().join(file["id"].as_str().unwrap());
        let copy = json!({"op":"native","action":"copy_file","id":file["id"],"schedule":schedule,"path":out});
        let gone = send(
            &mut client,
            json!({"action":"detach","parent":parent,"id":file["id"],"schedule":schedule}),
        );
        assert_eq!(
            gone,
            json!({"notice":"「g3k4v.txt」を削除しました。","undo":true})
        );
        assert!(client.call(&copy.to_string()).contains("error"));
        assert_eq!(act(&mut client, json!({"act":"undo"}))["undone"], true);
        send(&mut client, copy);
        assert_eq!(std::fs::read(out).unwrap(), std::fs::read(&source).unwrap());
    }
}

#[test]
fn acp_stdio_checks_models_and_reopens_the_completed_bot_conversation() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("nj864v.sqlite3");
    let path = dir.path().join("dg2v5u.wasm");
    let bytes = acp_fixture("吾輩は", "猫である。");
    assert_eq!(
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes),
        include_str!("fixtures/acp.b64").trim()
    );
    std::fs::write(&path, bytes).unwrap();
    let mut client = Client::open(&profile).unwrap();
    let list = send(
        &mut client,
        json!({"action":"program","command":"install","name":"dg2v5u","path":path}),
    );
    let endpoint = format!(
        "acp://local/dg2v5u/{}",
        list["items"][0]["hash"].as_str().unwrap()
    );
    let mut v = json!({"endpoint":endpoint,"model":"default","token":""});
    let info = send(&mut client, json!({"action":"acp","values":v}));
    assert_eq!(
        info,
        json!({"models":["xn3v7k"],"current":"xn3v7k","efforts":[]})
    );
    let bot = make(
        &mut client,
        "bot",
        None,
        json!({"name":"c8j3yp","instructions":"n3gf7z"}),
    );
    let chat = view(&mut client, json!({"view":"talk","bot":bot}));
    v["message"] = json!("名前はまだ無い。");
    v["include"] = json!("true");
    let answer = send(
        &mut client,
        json!({"action":"ask","original":chat,"values":v}),
    );
    assert_eq!(answer["history"][1]["t"], "吾輩は猫である。");
    assert_eq!(answer["acpUsage"], "コンテキスト 73 / 8192 トークン");
    drop(client);
    let mut client = Client::open(&profile).unwrap();
    let reopened = view(
        &mut client,
        json!({"view":"talk","bot":bot,"id":answer["id"]}),
    );
    assert_eq!(reopened["history"], answer["history"]);
    assert!(reopened.get("acpUsage").is_none());
    let again = send(
        &mut client,
        json!({"action":"ask","original":reopened,"values":v}),
    );
    assert_eq!(again["history"][3]["t"], "吾輩は猫である。");
    let mut last = again;
    for length in [3000, 9, 1] {
        let open = view(
            &mut client,
            json!({"view":"talk","bot":bot,"id":last["id"]}),
        );
        v["message"] = json!("名前はまだ無い。".repeat(length));
        last = send(
            &mut client,
            json!({"action":"ask","original":open,"values":v}),
        );
        let told = last["history"].as_array().unwrap().last().unwrap();
        assert_eq!(told["t"], "吾輩は猫である。");
    }
}

#[test]
fn acp_arrangement_uses_the_main_bot_and_requires_the_selected_module() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("kj76rs.sqlite3");
    let path = dir.path().join("zv3q4f.wasm");
    std::fs::write(
        &path,
        acp_fixture(r#"{"priority":1,"#, r#""title":"吾輩は猫である。"}"#),
    )
    .unwrap();
    let mut client = Client::open(&profile).unwrap();
    let list = send(
        &mut client,
        json!({"action":"program","command":"install","name":"zv3q4f","path":path}),
    );
    let hash = list["items"][0]["hash"].as_str().unwrap();
    let endpoint = format!("acp://local/zv3q4f/{hash}");
    let v = json!({"endpoint":endpoint,"model":"default","token":""});
    let bot = make(
        &mut client,
        "bot",
        None,
        json!({"name":"u4wh7m","instructions":"ry652d"}),
    );
    put(&mut client, "settings", "", json!({"AiArrange":"true"}));
    act(&mut client, json!({"act":"main_bot","id":bot}));
    let id = save(
        &mut client,
        "task",
        None,
        json!({"title":"名前はまだ無い。"}),
    );
    let request = json!({"action":"arrange","values":v,"id":id});
    let applied = send(&mut client, request.clone());
    assert_eq!(applied["bot"], "u4wh7m");
    assert_eq!(applied["changed"], true);
    let task = Store::open(&profile).unwrap().task(&id).unwrap();
    assert_eq!(task.title, "吾輩は猫である。");
    assert_eq!(task.priority, 1);
    send(
        &mut client,
        json!({"action":"program","command":"remove","name":"zv3q4f","path":hash}),
    );
    std::fs::write(&path, acp_fixture("{}", " ")).unwrap();
    send(
        &mut client,
        json!({"action":"program","command":"install","name":"zv3q4f","path":path}),
    );
    let mut retry = request;
    retry["op"] = json!("native");
    let reply = client.call(&retry.to_string());
    assert!(
        reply.contains("内容が変わりました。エージェントを選び直してください"),
        "{reply}"
    );
}

#[test]
fn bot_photo_round_trips_and_clearing_it_keeps_the_other_bot_and_source() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q3m7pf.sqlite3");
    let photo = dir.path().join("h2k8vd.jpg");
    std::fs::write(
        &photo,
        include_bytes!("../../app/assets/scenes/dusk-dark.jpg"),
    )
    .unwrap();
    let mut client = Client::open(&path).unwrap();
    let first = make(
        &mut client,
        "bot",
        None,
        json!({"name":"zf7k59","instructions":"j4gs8p"}),
    );
    let other = make(
        &mut client,
        "bot",
        None,
        json!({"name":"ft63ut","instructions":"p68jn3"}),
    );
    let faces = |client: &mut Client| {
        let rows = view(client, json!({"view":"bots"}))["rows"].clone();
        let icon = |id: &str| {
            let mut rows = rows.as_array().unwrap().iter();
            rows.find(|bot| bot["id"] == id).unwrap()["icon"].clone()
        };
        [icon(&first), icon(&other)]
    };
    let before = faces(&mut client);
    let made = act(&mut client, json!({"act":"add_icon","path":photo}));
    let icon = made["name"].as_str().unwrap().to_owned();
    assert!(malakt_core::icon::is_custom(&icon));
    act(
        &mut client,
        json!({"act":"bot_icon","id":first,"icon":icon,"color":null}),
    );
    drop(client);
    let mut client = Client::open(&path).unwrap();
    assert_eq!(faces(&mut client), [json!(icon), before[1].clone()]);
    let kept = Store::open(&path).unwrap().custom_icon(&icon).unwrap();
    let drawn = view(&mut client, json!({"view":"draw","names":[icon]}));
    assert!(drawn[&icon]["image"].is_string());
    act(
        &mut client,
        json!({"act":"bot_icon","id":first,"icon":null,"color":null}),
    );
    assert_eq!(faces(&mut client), before);
    let source = Store::open(&path).unwrap().custom_icon(&icon).unwrap();
    assert!(source.is_some());
    assert_eq!(source, kept);
}

#[test]
fn acp_bot_routine_and_conversation_choose_independent_pinned_agents() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("z7gs4p");
    let path = dir.path().join("ge4z7y.wasm");
    let mut client = Client::open(&profile).unwrap();
    let install = |client: &mut Client, name: &str, text: &str| {
        std::fs::write(&path, acp_fixture(text, "。")).unwrap();
        let list = send(
            client,
            json!({"action":"program","command":"install","name":name,"path":path}),
        );
        let item = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == name)
            .unwrap();
        format!("acp://local/{name}/{}", item["hash"].as_str().unwrap())
    };
    let first = install(&mut client, "jf8tz3", "吾輩は猫である");
    let other = install(&mut client, "w3g7cx", "名前はまだ無い");
    let bot = make(
        &mut client,
        "bot",
        None,
        json!({"name":"v53tcp","acpAgent":other}),
    );
    let routine = make(
        &mut client,
        "routine",
        None,
        json!({"bot":bot,"name":"7bpg9z","prompt":"v3p8tf","acpAgent":first}),
    );
    let chat = view(&mut client, json!({"view":"talk","bot":bot}));
    let mut v =
        json!({"endpoint":first,"token":"","model":"default","message":"h7uq4x","include":"true"});
    let answer = send(
        &mut client,
        json!({"action":"ask","original":chat,"values":v}),
    );
    assert_eq!(answer["history"][1]["t"], "名前はまだ無い。");
    let draft = view(
        &mut client,
        json!({"view":"talk","bot":bot,"routine":routine}),
    );
    assert_eq!(draft["values"]["acpAgent"], first);
    let run = send(
        &mut client,
        json!({"action":"ask","original":draft,"values":v}),
    );
    assert_eq!(run["history"][1]["t"], "吾輩は猫である。");
    v["acpAgent"] = json!("profile");
    let switched = send(
        &mut client,
        json!({"action":"ask","original":answer,"values":v}),
    );
    assert_eq!(switched["history"][3]["t"], "吾輩は猫である。");
    drop(client);
    let mut client = Client::open(&profile).unwrap();
    let reopened = view(
        &mut client,
        json!({"view":"talk","bot":bot,"id":switched["id"]}),
    );
    assert_eq!(reopened["values"]["acpAgent"], "profile");
    v["acpAgent"] = json!(other);
    let pinned = send(
        &mut client,
        json!({"action":"ask","original":reopened,"values":v}),
    );
    assert_eq!(pinned["history"][5]["t"], "名前はまだ無い。");
    assert_eq!(pinned["values"]["acpAgent"], other);
    let hash = other.rsplit('/').next().unwrap();
    send(
        &mut client,
        json!({"action":"program","command":"remove","name":"w3g7cx","path":hash}),
    );
    let replacement = install(&mut client, "w3g7cx", "吾輩は猫である");
    let request = json!({"op":"native","action":"ask","original":pinned,"values":v});
    let failed: Value = serde_json::from_str(&client.call(&request.to_string())).unwrap();
    assert!(failed["error"].is_string());
    let stale = view(
        &mut client,
        json!({"view":"talk","bot":bot,"id":pinned["id"]}),
    );
    assert_eq!(stale["history"], pinned["history"]);
    assert_eq!(stale["values"]["acpAgent"], other);
    v["acpAgent"] = json!(replacement);
    let next = send(
        &mut client,
        json!({"action":"ask","original":stale,"values":v}),
    );
    assert_eq!(next["history"][7]["t"], "吾輩は猫である。");
}

#[test]
fn a_first_start_that_reads_and_writes_at_once_makes_one_self() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t8w2kp.sqlite3");
    let file = path.to_str().unwrap();
    std::thread::scope(|scope| {
        for request in [
            json!({"op":"screen","view":"shell"}),
            json!({"op":"act","act":"sweep"}),
            json!({"op":"native","action":"job","command":"tick"}),
        ] {
            scope.spawn(move || {
                let answer = malakt_mobile::request(file, &request.to_string());
                assert!(!answer.contains("\"error\""), "{answer}");
            });
        }
    });
    let people = Store::open(&path).unwrap().people().unwrap();
    assert_eq!(people.iter().filter(|p| p.is_self).count(), 1);
}

#[test]
fn the_shared_entry_point_saves_a_task_description_into_the_profile_it_is_given() {
    let dir = tempfile::tempdir().unwrap();
    for (name, title) in [("q7xk2mvp", "吾輩は"), ("k3vn8rtc", "猫である")] {
        let path = dir.path().join(name);
        let ask = |request: Value| -> Value {
            let reply = malakt_mobile::request(path.to_str().unwrap(), &request.to_string());
            serde_json::from_str(&reply).unwrap()
        };
        let made = ask(json!({"op":"act","act":"add_task","title":title}));
        let id = made["id"].as_str().unwrap();
        ask(json!({"op":"act","act":"description","id":id,"text":"名前はまだ無い。"}));
        let list = ask(json!({"op":"screen","view":"list","scope":"all"}));
        assert_eq!(list["rows"].as_array().unwrap().len(), 1, "{list}");
        assert_eq!(list["rows"][0]["title"], title);
        let sheet = ask(json!({"op":"screen","view":"task","id":id}));
        assert_eq!(sheet["description"], "名前はまだ無い。", "{sheet}");
    }
}

#[test]
fn home_filters_orders_and_searches_tasks_and_announces_what_is_past_due() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("h3nd8wzr")).unwrap();
    let day = |n| malakt_core::view::add_days(&malakt_core::view::today(), n);
    for (title, due, status) in [
        ("吾輩は", day(20), "needs_action"),
        ("猫である", format!("{} 00:00", day(0)), "needs_action"),
        ("名前は", day(60), "needs_action"),
        ("まだ無い", day(2), "completed"),
        ("どこで", String::new(), "needs_action"),
    ] {
        save(
            &mut m,
            "task",
            None,
            json!({"title":title,"due":due,"status":status}),
        );
    }
    let titles = |shown: &Value| -> Vec<String> {
        let rows = shown.as_array().unwrap().iter();
        rows.map(|t| t["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let home = view(&mut m, json!({"view":"home"}));
    assert_eq!(titles(&home["due"]), ["猫である", "吾輩は"]);
    let found = view(&mut m, json!({"view":"list","scope":"all","q":"名前"}));
    assert_eq!(titles(&found["rows"]), ["名前は"]);
    act(&mut m, json!({"act":"sweep"}));
    let notices = view(&mut m, json!({"view":"notices"})).to_string();
    assert!(
        notices.contains("猫である") && !notices.contains("名前は"),
        "{notices}"
    );
    let alerts = send(&mut m, json!({"action":"alerts"}))["alerts"].to_string();
    assert!(
        alerts.contains("吾輩は") && !alerts.contains("猫である"),
        "{alerts}"
    );
}

#[test]
fn a_ticket_for_one_assignee_names_that_person_and_roles_are_listed_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("y9fz3wqd");
    let mut m = Client::open(&path).unwrap();
    let other = make(&mut m, "person", None, json!({"name":"p2wd7ksn"}));
    let person = make(&mut m, "person", None, json!({"name":"z3r8wq"}));
    let task = save(
        &mut m,
        "task",
        None,
        json!({"title":"吾輩は猫である。","people":person}),
    );
    let mut db = Store::open(&path).unwrap();
    let secret = db.issue_ticket(&task, Some(&person)).unwrap().secret;
    let preview = send(&mut m, json!({"action":"ticket","secret":secret}));
    assert_eq!(preview["scope"], "担当者　z3r8wq");
    let sheet = view(&mut m, json!({"view":"task","id":task}));
    let mut props = sheet["props"].as_array().unwrap().iter();
    let people = props.find(|prop| prop["id"] == "people").unwrap();
    assert_eq!(people["people"][0]["name"], "z3r8wq");
    assert_eq!(people["people"][0]["roles"], "R");
    let mut choices = people["choices"].as_array().unwrap().iter();
    let choice = choices.find(|choice| choice["id"] == person).unwrap();
    assert_eq!(choice["roles"][0]["label"], "実行責任者");
    assert_eq!(choice["roles"][0]["on"], true);
    assert_ne!(other, person);
}

#[test]
fn tasks_bots_and_catch_rules_are_deleted_and_a_workspace_is_renamed() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("k4pz7wq")).unwrap();
    let ws = space(&mut m, "q7xk2mvp", None);
    act(
        &mut m,
        json!({"act":"rename_workspace","id":ws,"text":"k3vn8rtc"}),
    );
    let spaces = view(&mut m, json!({"view":"home"}))["spaces"].clone();
    assert_eq!(spaces[0]["name"], "k3vn8rtc");
    let task = save(&mut m, "task", None, json!({"title":"吾輩は"}));
    let bot = make(&mut m, "bot", None, json!({"name":"h3nd8wzr"}));
    let rule = make(
        &mut m,
        "catch",
        None,
        json!({"name":"y9fz3wqd","text":"猫"}),
    );
    for (id, shown, delete) in [
        (
            &task,
            json!({"view":"list","scope":"all"}),
            json!({"act":"delete_tasks","ids":[task]}),
        ),
        (
            &bot,
            json!({"view":"bots"}),
            json!({"act":"delete_bot","id":bot}),
        ),
        (
            &rule,
            json!({"view":"auto","kind":"catch"}),
            json!({"act":"drop","kind":"catch","id":rule}),
        ),
    ] {
        let before = view(&mut m, shown.clone()).to_string();
        assert!(before.contains(id), "{before}");
        act(&mut m, delete);
        assert!(!view(&mut m, shown).to_string().contains(id));
    }
}

#[test]
fn access_keys_and_keyless_rules_are_listed_and_added() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("p2wd7ksn")).unwrap();
    let mut access = |command: &str| send(&mut m, json!({"action":"access","command":command}));
    let count = |reply: &Value, of: &str| reply[of].as_array().unwrap().len();
    let before = access("list");
    access("add_rule");
    let made = access("issue");
    assert!(made["secret"].is_string());
    let after = access("list");
    assert_eq!(count(&after, "rules"), count(&before, "rules") + 1);
    assert_eq!(count(&after, "keys"), count(&before, "keys") + 1);
    assert!(after["secret"].is_null());
    let last = after["rules"].as_array().unwrap().last().unwrap();
    assert_eq!(last["facts"], json!(["読み書き・ロック中アクセス不可"]));
}

#[test]
fn the_clock_skips_resets_counts_and_shows_elapsed_time_in_words() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("z3r8wq")).unwrap();
    put(&mut m, "focus", "", json!({"rounds":6}));
    assert_eq!(
        send(&mut m, json!({"action":"edit","kind":"focus"}))["values"]["rounds"],
        "6"
    );
    let mut clock = |command: &str, task: &str| {
        send(
            &mut m,
            json!({"action":"clock","command":command,"task":task}),
        )
    };
    let working = clock("work", "");
    let skipped = clock("skip", "");
    assert_ne!(skipped["phase"], working["phase"], "{skipped}");
    let set = clock("duration", "1:02:03");
    assert_eq!(set["timer"], "1:02:03", "{set}");
    assert_eq!(set["kanji"], json!(["一時", "二分", "三秒"]), "{set}");
    assert_eq!(set["focusKanji"], json!(["五分", "〇秒"]), "{set}");
    assert_eq!(clock("add", "")["timer"], "1:03:03");
    assert_eq!(clock("start", "")["run"], "running");
    assert_eq!(clock("reset", "")["run"], "ready");
    clock("duration", "0:01");
    clock("start", "");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(clock("", "")["status"], "終わりました");
    let watch = clock("stopwatch", "");
    assert_eq!(watch["mode"], "stopwatch", "{watch}");
}

#[test]
fn ai_settings_save_what_was_typed_and_show_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("h3nd8wzr");
    let mut m = Client::open(&path).unwrap();
    let person = make(&mut m, "person", None, json!({"name":"q7xk2mvp"}));
    let other = make(&mut m, "person", None, json!({"name":"k3vn8rtc"}));
    let shown = |m: &mut Client, id: &str| setting(m, id)["value"].clone();
    assert_eq!(shown(&mut m, "WorkspaceAiIcon"), "false");
    put(
        &mut m,
        "settings",
        "",
        json!({"WorkspaceAiIcon":true,"AiWatch":true,"AiWatchMinutes":"180","AiWatchInstruction":"吾輩は猫である。","DoneOn":true,"DonePeople":person,"Layouts":"cards"}),
    );
    drop(m);
    let mut m = Client::open(&path).unwrap();
    assert_eq!(shown(&mut m, "WorkspaceAiIcon"), "true");
    assert_eq!(shown(&mut m, "AiWatchMinutes"), "180");
    assert_eq!(shown(&mut m, "AiWatchInstruction"), "吾輩は猫である。");
    assert_eq!(shown(&mut m, "DonePeople"), person);
    assert_ne!(person, other);
    assert_eq!(shown(&mut m, "Layouts"), "cards");
}

#[test]
fn a_saved_repeat_opens_with_the_day_it_counts_from() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("y9fz3wqd")).unwrap();
    let id = save(
        &mut m,
        "task",
        None,
        json!({"title":"吾輩は猫である。","due":"2030-01-07"}),
    );
    save(
        &mut m,
        "task",
        Some(&id),
        json!({"repeat":"week","from":"2030-01-07","every":"1"}),
    );
    let form = send(&mut m, json!({"action":"edit","kind":"task","id":id}));
    assert_eq!(form["values"]["from"], "2030-01-07");
    assert_eq!(form["values"]["repeat"], "week");
}

#[test]
fn a_redmine_account_shows_its_server_and_adding_asks_for_the_missing_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p2wd7ksn");
    let mut m = Client::open(&path).unwrap();
    let url = format!("{}https://z3r8wq.example", malakt_caldav::redmine::PREFIX);
    Store::open(&path)
        .unwrap()
        .add_caldav_account(&url, "k4pz", "q7xk2mvp", &[], &[])
        .unwrap();
    let catalog = send(&mut m, json!({"action":"caldav","command":"list"}));
    assert_eq!(catalog["accounts"][0]["server"], "https://z3r8wq.example");
    let find = json!({"op":"native","action":"caldav","command":"discover","values":{"provider":"caldav","endpoint":"https://k3vn8rtc.example","model":"h3nd8wzr"}});
    let reply = m.call(&find.to_string());
    assert!(
        reply.contains("接続に必要な項目を入力してください"),
        "{reply}"
    );
}

#[test]
fn the_terminal_quotes_a_pipe_lists_files_and_commands_and_counts_replies() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("k3vn8rtc");
    let mut m = Client::open(&path).unwrap();
    let mut run = |line: &str| {
        send(&mut m, json!({"action":"console","line":line}))["output"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(run("echo '吾輩は | 猫である'"), "吾輩は | 猫である");
    assert!(run("help").contains("stdin"));
    assert_eq!(run(""), run("help"));
    let mut db = Store::open(&path).unwrap();
    db.create_artifact(
        None,
        "q7xk2mvp",
        malakt_core::artifact::Kind::Markdown,
        "猫",
    )
    .unwrap();
    assert!(run("files").ends_with("  q7xk2mvp"));
    let bot = db.create_ai_bot("h3nd8wzr", "").unwrap();
    let id = "01J00000000000000000000000";
    let items = json!([{"k":"user","t":"吾輩は"},{"k":"assistant","t":"猫である"},
        {"k":"user","t":"名前は"},{"k":"assistant","t":"まだ無い"}]);
    db.set_setting(
        &format!("ai.chat.{id}"),
        Some(&json!({"id":id,"bot":bot.id,"mobile":true,"items":items}).to_string()),
    )
    .unwrap();
    db.set_setting(
        "ai.chats",
        Some(&json!({"chats":[{"id":id,"bot":bot.id,"mobile":true}]}).to_string()),
    )
    .unwrap();
    assert_eq!(run("usage"), "この端末の会話 1 件　返信 2 件");
}

#[test]
fn a_workspace_icon_is_chosen_with_the_coordinator_model() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("q7xk2mvp");
    let path = dir.path().join("k3vn8rtc.wasm");
    std::fs::write(&path, acp_fixture("bo", "ok")).unwrap();
    let mut client = Client::open(&profile).unwrap();
    let list = send(
        &mut client,
        json!({"action":"program","command":"install","name":"k3vn8rtc","path":path}),
    );
    let endpoint = format!(
        "acp://local/k3vn8rtc/{}",
        list["items"][0]["hash"].as_str().unwrap()
    );
    let ws = space(&mut client, "h3nd8wzr", None);
    put(
        &mut client,
        "settings",
        "",
        json!({"WorkspaceAiIcon":true,"AiCoordinator":"xn3v7k"}),
    );
    send(
        &mut client,
        json!({"action":"job","command":"icon","values":{"id":ws,"endpoint":endpoint,"model":"y9fz3wqd","token":""}}),
    );
    assert_eq!(
        Store::open(&profile)
            .unwrap()
            .workspace(&ws)
            .unwrap()
            .icon
            .as_deref(),
        Some("book")
    );
}

#[test]
fn what_was_being_written_in_an_earlier_version_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path().join("w6p2xt.sqlite3")).unwrap();
    let ws = space(&mut client, "q7xk2mvp", None);
    let blank = json!({"title":"","workspace":"","description":"","labels":"","people":""});
    let task = json!({
        "source":{"kind":"task","id":null,"title":"タスクを追加","values":blank,"fields":[
            {"id":"title","name":"タイトル","input":"text","choices":[]},
            {"id":"workspace","name":"ワークスペース","input":"choice","choices":[{"id":ws,"name":"q7xk2mvp"}]}
        ]},
        "values":{"title":"t4hz9w","workspace":ws,"description":"吾輩は猫である。","labels":"k3vn8rtc","people":""}
    });
    let shown = send(&mut client, json!({"action":"earlier","drafts":[task]}));
    assert_eq!(
        shown["drafts"][0],
        json!({"title":"タスクを追加","rows":[
            {"name":"タイトル","text":"t4hz9w"},{"name":"ワークスペース","text":"q7xk2mvp"}
        ]})
    );
    let made = send(&mut client, json!({"action":"resume","draft":task}));
    let store = Store::open(dir.path().join("w6p2xt.sqlite3")).unwrap();
    let kept = store.task(made["id"].as_str().unwrap()).unwrap();
    assert_eq!(
        (kept.title.as_str(), kept.description.as_str()),
        ("t4hz9w", "吾輩は猫である。")
    );
    assert_eq!(kept.workspace_id.as_deref(), Some(ws.as_str()));
    assert_eq!(kept.categories, ["k3vn8rtc"]);

    let mut resume = |kind: &str, id: Option<&str>, before: Value, values: Value| -> String {
        let source = json!({"kind":kind,"id":id,"title":"","values":before,"fields":[]});
        let draft = json!({"source":source,"values":values});
        let made = send(&mut client, json!({"action":"resume","draft":draft}));
        made["id"].as_str().unwrap().to_owned()
    };
    let chosen = resume(
        "task",
        None,
        json!({"title":"","workspace":ws}),
        json!({"title":"c9w5fk","workspace":ws}),
    );
    let chosen = store.task(&chosen).unwrap();
    assert_eq!(chosen.workspace_id.as_deref(), Some(ws.as_str()));
    let made = resume(
        "task",
        Some(&kept.id),
        json!({"title":"b7jr0r","description":""}),
        json!({"title":"b7jr0r","description":"名前はまだ無い。"}),
    );
    let kept = store.task(&made).unwrap();
    assert_eq!(
        (kept.title.as_str(), kept.description.as_str()),
        ("t4hz9w", "名前はまだ無い。")
    );
    let bot = resume(
        "bot",
        None,
        json!({"name":"","instructions":""}),
        json!({"name":"m2v8cz","instructions":"吾輩は猫である。"}),
    );
    let bot = store.ai_bot(&bot).unwrap();
    assert_eq!(
        (bot.name.as_str(), bot.instructions.as_str()),
        ("m2v8cz", "吾輩は猫である。")
    );
    let bot = resume(
        "bot",
        Some(&bot.id),
        json!({"memory":"","checkIn":"","daily":"false","botModel":""}),
        json!({"memory":"名前はまだ無い。","checkIn":"09:00","daily":"true","botModel":"f7w2gj"}),
    );
    let kept = store.ai_bot(&bot).unwrap();
    assert_eq!(
        (kept.memory.as_str(), kept.check_in.as_deref()),
        ("名前はまだ無い。", Some("09:00"))
    );
    assert_eq!(kept.name, "m2v8cz");
    let model = store.setting(&format!("mobile.model.{bot}")).unwrap();
    assert_eq!(model.as_deref(), Some("f7w2gj"));
    let inner = resume(
        "workspace",
        None,
        json!({"name":"","parent":""}),
        json!({"name":"h3nd8wzr","parent":ws}),
    );
    assert_eq!(
        store.workspace(&inner).unwrap().parent_id.as_deref(),
        Some(ws.as_str())
    );
    resume(
        "workspace",
        Some(&inner),
        json!({"name":"h3nd8wzr","due":"","time":"","priority":"","labels":"","description":""}),
        json!({"name":"d5g1qk","due":"3","time":"18:00","priority":"1","labels":"r8n4sj","description":"吾輩は猫である。"}),
    );
    let defaults = store.task_defaults(&inner).unwrap();
    assert_eq!(store.workspace(&inner).unwrap().name, "d5g1qk");
    assert_eq!(defaults.priority, Some(1));
    assert_eq!(defaults.categories, ["r8n4sj"]);
    assert_eq!(
        (defaults.due_time.as_str(), defaults.description.as_str()),
        ("18:00", "吾輩は猫である。")
    );
    let person = resume(
        "person",
        None,
        json!({"name":"","note":""}),
        json!({"name":"y9c3lf","note":"x1b7tp"}),
    );
    let people = store.people().unwrap();
    let person = people.iter().find(|p| p.id == person).unwrap();
    assert_eq!(
        (person.name.as_str(), person.note.as_str()),
        ("y9c3lf", "x1b7tp")
    );
    let page = resume(
        "artifact",
        None,
        json!({"title":"","body":""}),
        json!({"title":"p6s2vn","body":"吾輩は猫である。"}),
    );
    assert_eq!(store.artifact(&page).unwrap().title, "p6s2vn");
    let rhythm = json!({"repeat":"day","every":"1","from":"2026-07-11","at":"09:00","weekdays":""});
    let mut before = rhythm.clone();
    before["at"] = json!("08:00");
    let with = |mut base: Value, more: Value| {
        for (key, value) in more.as_object().unwrap() {
            base[key] = value.clone();
        }
        base
    };
    let rule = resume(
        "rule",
        None,
        json!({"name":"","body":""}),
        json!({"name":"z4k8rm","body":"名前はまだ無い。"}),
    );
    assert_eq!(store.ai_rule(&rule).unwrap().body, "名前はまだ無い。");
    let routine = resume(
        "routine",
        None,
        with(before.clone(), json!({"name":"","prompt":""})),
        with(
            rhythm.clone(),
            json!({"name":"e1j6wq","prompt":"吾輩は猫である。"}),
        ),
    );
    let routine = store.routine(&routine).unwrap();
    assert_eq!(routine.prompt, "吾輩は猫である。");
    assert_eq!(routine.rule.time.as_deref(), Some("09:00"));
    let mut elsewhere = routine.rule.clone();
    elsewhere.time = Some("18:00".into());
    let patch = malakt_core::routine::RoutinePatch {
        rule: Some(elsewhere),
        ..Default::default()
    };
    let mut other = Store::open(dir.path().join("w6p2xt.sqlite3")).unwrap();
    other
        .update_routine(&routine.id, &patch, "2026-07-11 09:00")
        .unwrap();
    resume(
        "routine",
        Some(&routine.id),
        rhythm.clone(),
        with(rhythm.clone(), json!({"every":"3"})),
    );
    let rule = store.routine(&routine.id).unwrap().rule;
    assert_eq!((rule.every, rule.time.as_deref()), (3, Some("18:00")));
    let schedule = resume(
        "schedule",
        None,
        with(
            before,
            json!({"title":"","description":"","subtasks":"","due_days":""}),
        ),
        with(
            rhythm,
            json!({"title":"a8v5hd","description":"吾輩は猫である。","subtasks":"u3n7yb\no2f9kx","due_days":"2"}),
        ),
    );
    let schedule = store.schedule(&schedule).unwrap();
    assert_eq!(
        (schedule.title.as_str(), schedule.due_days),
        ("a8v5hd", Some(2))
    );
    assert_eq!(schedule.task.subtasks, ["u3n7yb", "o2f9kx"]);
    let catch = resume(
        "catch",
        None,
        json!({"name":"","text":""}),
        json!({"name":"i7m4zc","text":"l5r1gt"}),
    );
    assert_eq!(store.catch_rule(&catch).unwrap().text, "l5r1gt");
    resume(
        "settings",
        None,
        json!({"theme":"system"}),
        json!({"theme":"dark"}),
    );
    assert_eq!(store.setting("theme").unwrap().as_deref(), Some("dark"));
    resume("focus", None, json!({"work":"25"}), json!({"work":"40"}));
    assert_eq!(store.pomodoro_settings().unwrap().work, 40);
}
