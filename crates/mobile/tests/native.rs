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
    save(
        &mut m,
        "bot",
        Some(&id),
        json!({"memory":"bs6v9m","color":"teal"}),
    );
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
    send(&mut m, json!({"action":"read_notices"}));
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

#[test]
fn new_profiles_assign_the_same_self_after_reopening() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("mx5v89");
    let mut m = Client::open(&path).unwrap();
    let form = send(&mut m, json!({"action":"edit","kind":"task"}));
    let id = save(&mut m, "task", None, json!({"title":"4yfh2k"}));
    drop(m);
    let mut m = Client::open(&path).unwrap();
    send(&mut m, json!({"action":"home"}));
    let s = Store::open(path).unwrap();
    let me = s
        .people()
        .unwrap()
        .into_iter()
        .filter(|p| p.is_self)
        .collect::<Vec<_>>();
    assert_eq!(me.len(), 1);
    assert_eq!(form["values"]["people"], me[0].id);
    assert_eq!(s.task(&id).unwrap().assignee_ids, [me[0].id.clone()]);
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
    let home = send(&mut m, json!({"action":"home"}));
    assert_eq!(home["artifact"].as_array().unwrap().len(), 2);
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
    let primary = save(&mut m, "workspace", None, json!({"name":"c86bf2"}));
    let link = save(&mut m, "workspace", None, json!({"name":"b3td7n"}));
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
        assert_eq!(
            send(&mut m, json!({"action":"home","workspace":ws}))["tasks"],
            json!([])
        );
    }
    assert_eq!(
        send(&mut m, json!({"action":"home","workspace":"unfiled"}))["tasks"][0]["id"],
        id
    );
}

#[test]
fn settings_pages_themes_and_bot_styles_follow_the_open_profile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("w96h4c");
    let mut client = Client::open(&path).unwrap();
    let request = json!({"action":"edit","kind":"settings"});
    let first = send(&mut client, request.clone());
    assert_eq!(first["pages"].as_array().unwrap().len(), 11);
    assert_eq!(send(&mut client, request.clone()), first);
    let fields = first["fields"].as_array().unwrap();
    let field = |id: &str| fields.iter().find(|f| f["id"] == id).unwrap();
    for (index, id) in ["Accent", "Light", "Dark"].into_iter().enumerate() {
        assert_eq!(field(id)["input"], "color");
        for scene in field("Scene")["choices"].as_array().unwrap().iter().skip(1) {
            let name = scene["id"].as_str().unwrap();
            let color = malakt_core::appearance::scene_colors(name).unwrap()[index];
            assert!(field(id)["choices"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["id"] == name && v["name"] == color));
        }
    }
    for (id, kind) in [
        ("Font", "font"),
        ("MonoFont", "font"),
        ("AiCoordinator", "model"),
        ("AiWatchMinutes", "number"),
    ] {
        assert_eq!(field(id)["input"], kind);
    }
    let themes = first["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "preset")
        .unwrap()["choices"]
        .as_array()
        .unwrap();
    for preset in themes {
        let mut updates = preset["values"].clone();
        updates.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        updates["preset"] = preset["id"].clone();
        save(&mut client, "settings", None, updates);
        let view = send(&mut client, json!({"action":"home"}));
        assert_eq!(view["appearance"]["id"], preset["id"]);
    }
    let bot = save(
        &mut client,
        "bot",
        None,
        json!({"name":"d3gt4f","instructions":"q6h8fa"}),
    );
    save(
        &mut client,
        "bot",
        Some(&bot),
        json!({"background":"fade:#112233,#abcdef sparkle","bubbles":"bot:#123456,#ffffff me:#eef1fe,#334455","motion":"bounce","checkIn":"9:5","daily":"true","botModel":"j4gq1i"}),
    );
    save(
        &mut client,
        "settings",
        None,
        json!({"main":bot,"AiArrange":"true","AiTrack":"true","TextZoom":"125","TaskRemember":"false","WorkspaceAiIcon":"false","DoneOn":"true","AutoLock":"5","LockedNotices":"hidden"}),
    );
    let old = send(&mut client, request.clone());
    drop(client);
    let mut pc = Store::open(&path).unwrap();
    assert_eq!(pc.main_ai_bot().unwrap().id, bot);
    assert_eq!(pc.setting("text.zoom").unwrap().as_deref(), Some("125"));
    assert!(!pc.task_prefs().unwrap().remember_quick);
    assert!(pc.done_notices().unwrap().enabled);
    let mut reopened = Client::open(&path).unwrap();
    assert_eq!(send(&mut reopened, request.clone()), old);
    let chat = send(&mut reopened, json!({"action":"conversation","bot":bot}));
    assert_eq!(chat["look"]["colors"][0], "#112233");
    assert_eq!(chat["look"]["effects"], json!(["sparkle"]));
    let edited = send(
        &mut reopened,
        json!({"action":"edit","kind":"bot","id":bot}),
    );
    assert_eq!(edited["values"]["checkIn"], "09:05");
    assert_eq!(edited["values"]["daily"], "true");
    assert_eq!(edited["values"]["botModel"], "j4gq1i");
    save(&mut reopened, "bot", Some(&bot), json!({"checkIn":""}));
    let stopped = send(
        &mut reopened,
        json!({"action":"edit","kind":"bot","id":bot}),
    );
    assert_eq!(stopped["values"]["daily"], "false");
    assert_eq!(chat["look"]["botLight"]["fill"], "#123456");
    pc.set_setting("color.accent", Some("#356781")).unwrap();
    let stale=reopened.call(&json!({"op":"native","action":"save","kind":"settings","original":old["values"],"values":old["values"]}).to_string());
    assert!(stale.contains("別の場所で変更されました"));
    assert_eq!(
        pc.setting("color.accent").unwrap().as_deref(),
        Some("#356781")
    );
    let mut second = Client::open(dir.path().join("p4k1vm")).unwrap();
    let home = send(&mut second, json!({"action":"home"}));
    assert_eq!(home["appearance"]["id"], "standard");
    assert_eq!(home["arrange"], false);
}

#[test]
fn device_notifications_follow_the_profile_and_respect_title_privacy() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("z3un9v")).unwrap();
    save(
        &mut m,
        "settings",
        None,
        json!({"days":"0,1","hour":"11","LockedNotices":"hidden"}),
    );
    let due = malakt_core::view::add_days(&malakt_core::view::today(), 4);
    let id = save(&mut m, "task", None, json!({"title":"ov2n7j","due":due}));
    let plan = send(&mut m, json!({"action":"alerts"}));
    assert_eq!(plan["alerts"].as_array().unwrap().len(), 2);
    assert!(!plan.to_string().contains("ov2n7j"));
    save(&mut m, "settings", None, json!({"LockedNotices":"title"}));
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
    save(
        &mut m,
        "settings",
        None,
        json!({"presetName":"mb2wn8","Accent":"#127369","theme":"dark","AiEffort":"xhigh"}),
    );
    save(
        &mut m,
        "settings",
        None,
        json!({"Accent":"#997799","theme":"light"}),
    );
    drop(m);
    let mut m = Client::open(&path).unwrap();
    let settings = send(&mut m, json!({"action":"edit","kind":"settings"}));
    assert_eq!(settings["values"]["AiEffort"], "xhigh");
    let options = &settings["pages"][0]["sections"][0]["rows"][0]["choices"];
    let preset = options.as_array().unwrap().last().unwrap();
    assert_eq!(preset["name"], "mb2wn8");
    let mut changes = preset["values"].clone();
    changes["preset"] = preset["id"].clone();
    save(&mut m, "settings", None, changes);
    let result = send(&mut m, json!({"action":"home"}));
    assert_eq!(result["theme"], "dark");
    assert_eq!(result["appearance"]["accent"], "#127369");
}

#[test]
fn caldav_accounts_link_workspaces_without_exporting_credentials() {
    use malakt_caldav::http::Found;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("y4g5wq");
    let mut m = Client::open(&path).unwrap();
    let ws = save(&mut m, "workspace", None, json!({"name":"6g84t4"}));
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
    for url in [
        "http://w4m65p.example",
        "https://v4a8nm.example",
        "https://u9ks5t@w4m65p.example",
    ] {
        let reply=m.call(&json!({"op":"native","action":"caldav","command":"sync","values":{"id":a.id,"endpoint":url,"model":a.username,"token":"k7c3ow"}}).to_string());
        assert!(reply.contains("error") && !reply.contains("k7c3ow"));
    }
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
    let ws = save(&mut m, "workspace", None, json!({"name":"g5v42w"}));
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
    let id = save(
        &mut m,
        "catch",
        None,
        json!({"name":"cm58rr","app":"c77xj9","text":"d4v4w5","skip":"s8qk4r","enabled":"true","prompt":"g6k2he"}),
    );
    let capture = json!({"action":"incoming","command":"capture","values":{"source":"browser","app":"c77xj9","title":"d4v4w5","body":"p34p7s"}});
    assert_eq!(send(&mut m, capture.clone())["changed"], false);
    save(&mut m, "settings", None, json!({"AiCatchBrowser":"true"}));
    let mut excluded = capture.clone();
    excluded["values"]["body"] = json!("s8qk4r");
    assert_eq!(send(&mut m, excluded)["changed"], false);
    assert_eq!(send(&mut m, capture.clone())["changed"], true);
    let again = send(&mut m, capture);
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
    send(
        &mut m,
        json!({"action":"incoming","command":"remove","values":{"id":id}}),
    );
}

#[test]
fn removal_checks_the_shown_version_before_deleting_a_person() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("vm2duz")).unwrap();
    let id = save(&mut m, "person", None, json!({"name":"vp9d2x"}));
    let edit = json!({"action":"edit","kind":"person","id":id});
    let first = send(&mut m, edit.clone());
    save(&mut m, "person", Some(&id), json!({"note":"d7uc7h"}));
    let mut delete =
        json!({"op":"native","action":"delete","kind":"person","id":id,"original":first["values"]});
    assert!(m.call(&delete.to_string()).contains("error"));
    delete["original"] = send(&mut m, edit)["values"].clone();
    assert_eq!(send(&mut m, delete)["removed"], id);
    assert!(send(&mut m, json!({"action":"home"}))["people"]
        .as_array()
        .unwrap()
        .iter()
        .all(|v| v["id"] != id));
}

#[test]
fn settings_actions_have_a_destination_in_both_clients() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("mp85qm")).unwrap();
    let edit = send(&mut m, json!({"action":"edit","kind":"settings"}));
    let clients = [
        include_str!("../ios/Settings.swift"),
        include_str!("../android/src/main/kotlin/app/malakt/mobile/Settings.kt"),
    ];
    for category in edit["pages"].as_array().unwrap() {
        for section in category["sections"].as_array().unwrap() {
            for row in section["rows"].as_array().unwrap() {
                let id = row["id"].as_str().unwrap();
                if row["input"] == "action" {
                    for client in clients {
                        assert!(client.contains(&format!("\"{id}\"")), "{id}");
                    }
                } else {
                    assert!(edit["values"].get(id).is_some(), "{id}");
                }
            }
        }
    }
}

#[test]
fn removing_a_workspace_and_its_local_tasks_is_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path().join("en3tk6")).unwrap();
    let ws = save(&mut client, "workspace", None, json!({"name":"pf76qy"}));
    save(
        &mut client,
        "task",
        None,
        json!({"title":"ky88r2","workspace":ws}),
    );
    let shown = send(
        &mut client,
        json!({"action":"edit","kind":"workspace","id":ws}),
    );
    send(
        &mut client,
        json!({"action":"delete","kind":"workspace","id":ws,"original":shown["values"]}),
    );
    let home = send(&mut client, json!({"action":"home"}));
    assert_eq!(home["workspaces"], json!([]));
    assert_eq!(home["tasks"], json!([]));
}

#[test]
fn desktop_services_are_selectable_and_file_intake_reuses_existing_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("w5p6zy");
    let mut m = Client::open(&db).unwrap();
    let ws = save(&mut m, "workspace", None, json!({"name":"bxza5w"}));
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
    let edit = json!({"action":"edit","kind":"task","id":task.id});
    assert_eq!(send(&mut client, edit.clone())["plugins"], json!([]));
    let v = json!({"id":"bundled"});
    send(
        &mut client,
        json!({"action":"plugin","command":"enable","values":v}),
    );
    drop(client);
    let mut client = Client::open(&path).unwrap();
    let detail = send(&mut client, edit.clone());
    assert_eq!(detail["plugins"][0]["actions"].as_array().unwrap().len(), 1);
    assert_eq!(detail["plugins"][0]["actions"][0]["id"], "copy");
    assert!(detail["plugins"][0]["fields"][0]["markdown"]
        .as_str()
        .unwrap()
        .contains("0 / 1"));
    let home = send(&mut client, json!({"action":"home"}));
    assert!(home["tasks"].to_string().contains("0/1"));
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
    assert_eq!(send(&mut client, edit)["plugins"], json!([]));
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
    let list = send(&mut m, json!({"action":"home"}));
    assert!(list["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["title"] == "qv5k2r"));
}

#[test]
fn mobile_task_and_schedule_files_use_separate_parents_and_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path().join("yg2d5")).unwrap();
    let source = dir.path().join("g3k4v.txt");
    std::fs::write(&source, "吾輩は猫である。").unwrap();
    for kind in ["schedule", "task"] {
        let schedule = kind == "schedule";
        let parent = save(&mut client, kind, None, json!({"title":"名前はまだ無い。"}));
        let file = send(
            &mut client,
            json!({"action":"attach","id":parent,"path":source,"schedule":schedule}),
        );
        let edit = json!({"action":"edit","id":parent,"kind":kind});
        assert_eq!(send(&mut client, edit.clone())["files"][0], file);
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
        assert!(send(&mut client, edit)["files"]
            .as_array()
            .unwrap()
            .is_empty());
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
    for name in ["kr5z8q", "t2mp7j"] {
        save(
            &mut m,
            "settings",
            None,
            json!({"presetName":name,"Accent":"#3727AA"}),
        );
    }
    let previous = send(&mut m, json!({"action":"edit","kind":"settings"}));
    let reject = |m: &mut Client, change: Value| {
        let mut v = previous["values"].clone();
        for (k, x) in change.as_object().unwrap() {
            v[k] = x.clone();
        }
        let req = json!({"op":"native","action":"save","kind":"settings","original":previous["values"],"values":v});
        let answer: Value = serde_json::from_str(&m.call(&req.to_string())).unwrap();
        assert!(answer["error"].is_string(), "{change}");
    };
    reject(&mut m, json!({"rename.saved-0":" t2mp7j "}));
    reject(&mut m, json!({"rename.saved-0":""}));
    reject(
        &mut m,
        json!({"rename.saved-1":previous["pages"][0]["sections"][0]["rows"][0]["choices"][0]["name"]}),
    );
    reject(
        &mut m,
        json!({"rename.saved-0":malakt_core::appearance::THEMES[0].name}),
    );
    reject(&mut m, json!({"remove.saved-0":"t2mp7j"}));
    reject(&mut m, json!({"remove.saved-7":"kr5z8q"}));
    reject(&mut m, json!({"remove.saved-0":"kr5z8q","Accent":"z8y7j3"}));
    let before = send(&mut m, json!({"action":"home"}))["appearance"].clone();
    save(
        &mut m,
        "settings",
        None,
        json!({"remove.saved-0":"kr5z8q","rename.saved-1":" m93vjk "}),
    );
    reject(&mut m, json!({"remove.saved-0":"kr5z8q"}));
    drop(m);
    let mut m = Client::open(&path).unwrap();
    let updated = send(&mut m, json!({"action":"edit","kind":"settings"}));
    let list: Vec<Value> =
        serde_json::from_str(updated["values"]["savedThemes"].as_str().unwrap()).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["name"], "m93vjk");
    assert_eq!(list[0]["accent"], "#3727AA");
    save(&mut m, "settings", None, json!({"remove.saved-0":"m93vjk"}));
    assert_eq!(send(&mut m, json!({"action":"home"}))["appearance"], before);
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
            (i32.store (i32.const 0) (i32.const 8192))
            (i32.store (i32.const 4) (i32.const 57344))
            (drop (call $read (i32.const 0)(i32.const 0)(i32.const 1)(i32.const 16))))
        (func $send (param i32 i32)
            (i32.store (i32.const 0) (local.get 0))
            (i32.store (i32.const 4) (local.get 1))
            (drop (call $write (i32.const 1)(i32.const 0)(i32.const 1)(i32.const 16))))
        (func (export "_start") {calls}))"#)).unwrap()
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
    let bot = save(
        &mut client,
        "bot",
        None,
        json!({"name":"c8j3yp","instructions":"n3gf7z"}),
    );
    let chat = send(&mut client, json!({"action":"conversation","bot":bot}));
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
    let reopened = send(
        &mut client,
        json!({"action":"conversation","bot":bot,"id":answer["id"]}),
    );
    assert_eq!(reopened["history"], answer["history"]);
    assert!(reopened.get("acpUsage").is_none());
    let again = send(
        &mut client,
        json!({"action":"ask","original":reopened,"values":v}),
    );
    assert_eq!(again["history"][3]["t"], "吾輩は猫である。");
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
    let bot = save(
        &mut client,
        "bot",
        None,
        json!({"name":"u4wh7m","instructions":"ry652d"}),
    );
    save(
        &mut client,
        "settings",
        None,
        json!({"main":bot,"AiArrange":"true"}),
    );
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
    use base64::{engine::general_purpose::STANDARD, Engine};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q3m7pf.sqlite3");
    let png =
        malakt_ai::picture::shrink_to(include_bytes!("../../app/assets/scenes/dusk-dark.jpg"), 96)
            .unwrap();
    let mut client = Client::open(&path).unwrap();
    let first = save(
        &mut client,
        "bot",
        None,
        json!({"name":"zf7k59","instructions":"j4gs8p"}),
    );
    let other = save(
        &mut client,
        "bot",
        None,
        json!({"name":"ft63ut","instructions":"p68jn3"}),
    );
    save(
        &mut client,
        "bot",
        Some(&first),
        json!({"icon":format!("data:image/png;base64,{}",STANDARD.encode(&png)),"motion":"spin"}),
    );
    drop(client);
    let mut client = Client::open(&path).unwrap();
    let form = send(
        &mut client,
        json!({"action":"edit","kind":"bot","id":first}),
    );
    let id = form["values"]["icon"].as_str().unwrap();
    assert!(malakt_core::icon::is_custom(id));
    let home = send(&mut client, json!({"action":"home"}));
    let rows = home["bots"].as_array().unwrap();
    let selected = rows.iter().find(|b| b["id"] == first).unwrap();
    assert_eq!(selected["motion"], "spin");
    assert_eq!(
        selected["badgeImage"],
        STANDARD.encode(malakt_ai::picture::badge_png(&png).unwrap())
    );
    assert!(rows
        .iter()
        .find(|b| b["id"] == other)
        .unwrap()
        .get("badgeImage")
        .is_none());
    save(&mut client, "bot", Some(&first), json!({"icon":""}));
    let home = send(&mut client, json!({"action":"home"}));
    assert!(home["bots"]
        .as_array()
        .unwrap()
        .iter()
        .all(|b| b.get("badgeImage").is_none()));
    assert_eq!(
        Store::open(&path).unwrap().custom_icon(id).unwrap(),
        Some(png)
    );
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
    let bot = save(
        &mut client,
        "bot",
        None,
        json!({"name":"v53tcp","acpAgent":other}),
    );
    let routine = save(
        &mut client,
        "routine",
        None,
        json!({"bot":bot,"name":"7bpg9z","prompt":"v3p8tf","acpAgent":first}),
    );
    let chat = send(&mut client, json!({"action":"conversation","bot":bot}));
    let mut v =
        json!({"endpoint":first,"token":"","model":"default","message":"h7uq4x","include":"true"});
    let answer = send(
        &mut client,
        json!({"action":"ask","original":chat,"values":v}),
    );
    assert_eq!(answer["history"][1]["t"], "名前はまだ無い。");
    let draft = send(
        &mut client,
        json!({"action":"conversation","bot":bot,"routine":routine}),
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
    let reopened = send(
        &mut client,
        json!({"action":"conversation","bot":bot,"id":switched["id"]}),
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
    let stale = send(
        &mut client,
        json!({"action":"conversation","bot":bot,"id":pinned["id"]}),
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
fn the_shared_entry_point_saves_a_task_description_into_the_profile_it_is_given() {
    let dir = tempfile::tempdir().unwrap();
    for (name, title) in [("q7xk2mvp", "吾輩は"), ("k3vn8rtc", "猫である")] {
        let path = dir.path().join(name);
        let made = json!({"op":"task","title":title,"description":"名前はまだ無い。","status":"needs_action","due":null});
        let reply: Value = serde_json::from_str(&malakt_mobile::request(
            path.to_str().unwrap(),
            &made.to_string(),
        ))
        .unwrap();
        assert_eq!(reply["tasks"].as_array().unwrap().len(), 1, "{reply}");
        assert_eq!(reply["tasks"][0]["title"], title);
        assert_eq!(reply["tasks"][0]["description"], "名前はまだ無い。");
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
    let titles = |m: &mut Client, request: Value| -> Vec<String> {
        send(m, request)["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["title"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        titles(
            &mut m,
            json!({"action":"home","filter":"home","order":"due"})
        ),
        ["猫である", "吾輩は"]
    );
    assert_eq!(
        titles(&mut m, json!({"action":"home","query":"名前"})),
        ["名前は"]
    );
    let home = send(&mut m, json!({"action":"home"}));
    let notices = home["notices"].to_string();
    assert!(notices.contains("猫である"), "{notices}");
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
    let other = save(&mut m, "person", None, json!({"name":"p2wd7ksn"}));
    let person = save(&mut m, "person", None, json!({"name":"z3r8wq"}));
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
    let form = send(&mut m, json!({"action":"edit","kind":"task","id":task}));
    let fields = form["fields"].as_array().unwrap();
    let roles = fields
        .iter()
        .find(|f| f["id"] == format!("roles_{person}"))
        .unwrap();
    assert_eq!(roles["name"], "z3r8wq の役割");
    assert_ne!(other, person);
}

#[test]
fn tasks_bots_and_catch_rules_are_deleted_and_a_workspace_is_renamed() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("k4pz7wq")).unwrap();
    let ws = save(&mut m, "workspace", None, json!({"name":"q7xk2mvp"}));
    save(&mut m, "workspace", Some(&ws), json!({"name":"k3vn8rtc"}));
    assert_eq!(
        send(&mut m, json!({"action":"home"}))["workspaces"][0]["name"],
        "k3vn8rtc"
    );
    let made = [
        ("task", json!({"title":"吾輩は"}), "tasks"),
        ("bot", json!({"name":"h3nd8wzr"}), "bots"),
        ("catch", json!({"name":"y9fz3wqd","text":"猫"}), "catch"),
    ];
    for (kind, values, list) in made {
        let id = save(&mut m, kind, None, values);
        let shown = send(&mut m, json!({"action":"edit","kind":kind,"id":id}));
        send(
            &mut m,
            json!({"action":"delete","kind":kind,"id":id,"original":shown["values"]}),
        );
        let home = send(&mut m, json!({"action":"home"}));
        assert!(!home[list].to_string().contains(&id), "{kind}");
    }
}

#[test]
fn access_keys_and_keyless_rules_are_listed_and_added() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("p2wd7ksn")).unwrap();
    let list = json!({"action":"access","command":"list"});
    let rules = |reply: Value| reply["rules"].as_array().unwrap().len();
    let before = rules(send(&mut m, list.clone()));
    send(&mut m, json!({"action":"access","command":"add_rule"}));
    let added = send(&mut m, list)["rules"].clone();
    assert_eq!(rules(json!({"rules":added.clone()})), before + 1);
    assert!(added
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["read_only"] == true));
}

#[test]
fn the_clock_skips_resets_counts_and_shows_elapsed_time_in_words() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("z3r8wq")).unwrap();
    save(&mut m, "focus", None, json!({"rounds":"6"}));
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
    let mut m = Client::open(dir.path().join("h3nd8wzr")).unwrap();
    let person = save(&mut m, "person", None, json!({"name":"q7xk2mvp"}));
    let other = save(&mut m, "person", None, json!({"name":"k3vn8rtc"}));
    let edit = json!({"action":"edit","kind":"settings"});
    let shown = |m: &mut Client, id: &str| send(m, edit.clone())["values"][id].clone();
    assert_eq!(shown(&mut m, "WorkspaceAiIcon"), "false");
    save(
        &mut m,
        "settings",
        None,
        json!({"WorkspaceAiIcon":"true","AiWatchMinutes":"30","AiWatchInstruction":"吾輩は猫である。"}),
    );
    assert_eq!(shown(&mut m, "WorkspaceAiIcon"), "true");
    assert_eq!(shown(&mut m, "AiWatchMinutes"), "30");
    assert_eq!(shown(&mut m, "AiWatchInstruction"), "吾輩は猫である。");
    save(&mut m, "settings", None, json!({"AiWatchMinutes":""}));
    assert_eq!(shown(&mut m, "AiWatchMinutes"), "");
    save(&mut m, "settings", None, json!({"DonePeople":person}));
    assert_eq!(shown(&mut m, "DonePeople"), person);
    assert_ne!(person, other);
    assert_eq!(shown(&mut m, "Layouts"), "overlay");
    save(&mut m, "settings", None, json!({"Layouts":"cards"}));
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
    let add = json!({"op":"native","action":"caldav","command":"add","values":{"provider":"caldav","endpoint":"https://k3vn8rtc.example","model":"h3nd8wzr"}});
    let reply = m.call(&add.to_string());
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
    let ws = save(&mut client, "workspace", None, json!({"name":"h3nd8wzr"}));
    save(
        &mut client,
        "settings",
        None,
        json!({"WorkspaceAiIcon":"true","AiCoordinator":"xn3v7k"}),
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
