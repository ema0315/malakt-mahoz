use malakt_core::{prefs::NewDue, Status, Store, TaskDraft};
use malakt_mobile::Client;
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard, PoisonError};

static ENTRY: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ENTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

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
        t["worked"],
        format!("今日 0 回・{}", malakt_core::pomodoro::duration_label(0))
    );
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
        json!({"body":"pt9y5c","name":"r8ktg3"}),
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
    let policy = pc.ai_skill(&rule).unwrap();
    assert!(policy.enabled);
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
fn a_preview_keeps_its_mark_until_the_page_or_a_file_changes() {
    let root = tempfile::tempdir().unwrap();
    let mut m = Client::open(root.path().join("w4k8zt")).unwrap();
    let id = save(
        &mut m,
        "artifact",
        None,
        json!({"title":"q7xk2mvp","body":"吾輩は猫である。"}),
    );
    let file = root.path().join("r3v9dh.txt");
    let mut turn = 0;
    let mut mark = |m: &mut Client| {
        turn += 1;
        let cache = root.path().join(format!("c{turn}"));
        let v = send(m, json!({"action":"edit","kind":"artifact","id":id}))["values"].clone();
        let page = send(
            m,
            json!({"action":"preview","id":id,"values":v,"cache":cache}),
        );
        (
            page["mark"].as_str().unwrap().to_owned(),
            v["stamp"].clone(),
        )
    };
    let (first, stamp) = mark(&mut m);
    act(&mut m, json!({"act":"theme","value":"dark"}));
    assert_eq!(mark(&mut m).0, first);
    std::fs::write(&file, "h8p5vj").unwrap();
    send(
        &mut m,
        json!({"action":"add_asset","id":id,"path":file,"stamp":stamp}),
    );
    let with_file = mark(&mut m).0;
    assert_ne!(with_file, first);
    save(
        &mut m,
        "artifact",
        Some(&id),
        json!({"body":"名前はまだ無い。"}),
    );
    assert_ne!(mark(&mut m).0, with_file);
}

#[test]
fn a_page_reads_its_parts_saves_them_and_is_edited_on_the_view_itself() {
    let root = tempfile::tempdir().unwrap();
    let mut m = Client::open(root.path().join("k3vd8q")).unwrap();
    let part = save(
        &mut m,
        "artifact",
        None,
        json!({"title":"p6wn2r","format":"html","body":"<!doctype html><html><head></head><body><p>吾輩は猫である。</p></body></html>"}),
    );
    let frame = save(
        &mut m,
        "artifact",
        None,
        json!({"title":"y7md2k","format":"html","body":"<malakt-slot as=\"page\"></malakt-slot>"}),
    );
    let wired = json!({"frame":frame,"parts":[{"slot":"main","id":part}]});
    let page = save(
        &mut m,
        "artifact",
        None,
        json!({"title":"t9cz4h","format":"composed","body":wired.to_string()}),
    );
    let open = |m: &mut Client, id: &str| send(m, json!({"action":"page_open","id":id}));
    let body = |m: &mut Client, host: &Value, at: &str| {
        let out = root.path().join(malakt_core::new_id());
        let said = send(
            m,
            json!({"action":"page_body","host":host,"at":at,"path":out}),
        );
        (said, std::fs::read_to_string(out).unwrap())
    };
    let say = |m: &mut Client, host: &Value, at: &str, text: Value| {
        let ask = json!({"action":"page_say","host":host,"at":at,"text":text.to_string()});
        send(m, ask)
    };
    let shown = open(&mut m, &page);
    let host = &shown["host"];
    let (said, html) = body(&mut m, host, "/");
    assert_eq!(
        (&said["status"], &said["mime"]),
        (&json!(200), &json!("text/html"))
    );
    assert!(html.contains("name=\"viewport\""), "{html}");
    assert!(html.contains("data-malakt-part"), "{html}");
    let (_, inside) = body(
        &mut m,
        host,
        &format!("/.part/{}/", part.to_ascii_lowercase()),
    );
    assert!(inside.contains("吾輩は猫である。"));

    let read = say(&mut m, host, "/", json!({"id":1,"name":"parts"}));
    assert_eq!(read["wrote"], false);
    let script = read["script"].as_str().unwrap();
    assert!(script.contains("吾輩は猫である。"));
    let at = send(&mut m, json!({"action":"edit","kind":"artifact","id":part}))["values"]["stamp"]
        .as_str()
        .unwrap()
        .parse::<i64>()
        .unwrap();
    let wrote = say(
        &mut m,
        host,
        "/",
        json!({"id":2,"name":"save_part","args":{"id":part,"content":"<p>名前はまだ無い。</p>","at":at}}),
    );
    assert_eq!(
        (&wrote["wrote"], &wrote["quiet"]),
        (&json!(true), &json!(false))
    );
    assert_ne!(open(&mut m, &page)["mark"], shown["mark"]);
    let copied = say(
        &mut m,
        host,
        "/",
        json!({"id":3,"name":"copy_text","args":{"text":"w5hd8n"}}),
    );
    assert_eq!(copied["copy"], "w5hd8n");

    let alone = open(&mut m, &part);
    let edit = alone["edit"].as_str().unwrap();
    let (_, frame) = body(&mut m, &alone["host"], edit);
    assert!(frame.contains("id=\"save\""));
    let (said, direct) = body(&mut m, &alone["host"], "/.direct/");
    assert!(said["policy"]
        .as_str()
        .unwrap()
        .contains("script-src 'none'"));
    assert!(direct.contains("名前はまだ無い。"));
    let link = |m: &mut Client, url: String| send(m, json!({"action":"page_link","url":url}));
    let to = link(&mut m, format!("malakt-mahoz://artifact/{part}"));
    assert_eq!(to, json!({"go":"artifact","id":part}));
    let web = link(&mut m, "https://q7xk2mvp.example/a".into());
    assert_eq!(web["go"], "url");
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
    let fields = form["fields"].as_array().unwrap();
    let versions = fields.iter().find(|f| f["id"] == "version").unwrap()["choices"]
        .as_array()
        .unwrap();
    let old = versions
        .iter()
        .find(|v| v["id"] == format!("{id}:1"))
        .unwrap();
    let name = old["name"].as_str().unwrap();
    assert!(name.contains("バージョン 1") && name.contains("自分") && name.contains("4mf9ba"));
    let shown = send(
        &mut m,
        json!({"action":"page_open","id":parent,"n":old["id"]}),
    );
    let now = send(&mut m, json!({"action":"page_open","id":parent}));
    assert_ne!(shown["host"], now["host"]);
    let stamp = |m: &mut Client| {
        send(m, json!({"action":"edit","kind":"artifact","id":parent}))["values"]["stamp"].clone()
    };
    for (n, body) in [(3, "<b>名前はまだ無い。</b>"), (2, "# 吾輩は猫である。")] {
        let seen = stamp(&mut m);
        let back = json!({
            "action":"restore","id":parent,"n":format!("{id}:{n}"),"stamp":seen
        });
        send(&mut m, back.clone());
        assert_eq!(edit(&mut m)["body"], body);
        let between = json!({"format":"markdown","body":"どこで生れたか"});
        save(&mut m, "artifact", Some(&id), between);
        let mut late = back.clone();
        late["op"] = json!("native");
        assert!(m
            .call(&late.to_string())
            .contains("バージョンが変わりました"));
        assert_eq!(edit(&mut m)["body"], "どこで生れたか");
        let mut again = back;
        again["stamp"] = stamp(&mut m);
        send(&mut m, again);
    }
    let zip = root.path().join("rpa4w7.zip");
    let last = stamp(&mut m);
    send(
        &mut m,
        json!({"action":"bundle","id":parent,"path":zip,"stamp":last}),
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
        .contains(malakt_words::tell(
            malakt_screens::native::LINKS_WITHOUT_HOME
        )));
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
fn saving_several_fields_of_a_task_is_one_step_to_undo() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("k5eb7r");
    let mut m = Client::open(&path).unwrap();
    let id = save(&mut m, "task", None, json!({"title":"7hjf4s"}));
    save(
        &mut m,
        "task",
        Some(&id),
        json!({"title":"w8jv94","percent":"30","status":"in_process","labels":"5f4dk3"}),
    );
    let task = Store::open(&path).unwrap().task(&id).unwrap();
    assert_eq!((task.title.as_str(), task.percent), ("w8jv94", 30));
    assert_eq!(task.status, Status::InProcess);
    act(&mut m, json!({"act":"undo"}));
    let task = Store::open(&path).unwrap().task(&id).unwrap();
    assert_eq!((task.title.as_str(), task.percent), ("7hjf4s", 0));
    assert_eq!(task.status, Status::NeedsAction);
    assert!(task.categories.is_empty());
}

#[test]
fn settings_pages_themes_and_bot_styles_follow_the_open_profile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("w96h4c");
    let mut client = Client::open(&path).unwrap();
    let request = json!({"view":"settings"});
    let first = view(&mut client, request.clone());
    assert_eq!(first["pages"].as_array().unwrap().len(), 12);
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
        json!({"AiArrange":"true","AiTrack":"true","TextZoom":"125","TaskRemember":"false","WorkspaceAiIcon":"false","DoneOn":"true","AutoLock":"5","LockedNotices":"hidden","LockBot":"false"}),
    );
    let old = view(&mut client, request.clone());
    drop(client);
    let mut pc = Store::open(&path).unwrap();
    assert_eq!(pc.main_ai_bot().unwrap().id, bot);
    assert_eq!(pc.setting("text.zoom").unwrap().as_deref(), Some("125"));
    assert!(!pc.task_prefs().unwrap().remember_quick);
    assert!(pc.done_notices().unwrap().enabled);
    assert!(!malakt_core::lock::shows_bot(&pc).unwrap());
    let mut reopened = Client::open(&path).unwrap();
    assert_eq!(view(&mut reopened, request), old);
    let talk = view(&mut reopened, json!({"view":"talk","bot":bot}));
    let layers = talk["look"]["layers"].as_array().unwrap();
    assert_eq!(layers[0]["colors"][0], "#112233");
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[1]["kind"], "sparkle");
    assert_eq!(talk["bubbles"]["light"]["bot"]["fill"], "#123456ff");
    let base = view(&mut reopened, json!({"view":"base"}));
    assert_eq!(base["seats"]["bots"][&bot]["model"], "j4gq1i");
    let check_in = |pc: &Store| pc.ai_bot(&bot).unwrap().check_in;
    assert_eq!(check_in(&pc).as_deref(), Some("09:05"));
    put(&mut reopened, "bot", &bot, json!({"checkIn":null}));
    assert_eq!(check_in(&pc), None);
    pc.set_setting("color.accent", Some("#356781")).unwrap();
    malakt_core::lock::set_shows_bot(&mut pc, true).unwrap();
    put(&mut reopened, "settings", "", json!({"TextZoom":"110"}));
    assert!(malakt_core::lock::shows_bot(&pc).unwrap());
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
fn a_new_notice_is_told_once_unless_it_is_open_or_rings_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("h4kq2z");
    let mut m = Client::open(&path).unwrap();
    let mut s = Store::open(&path).unwrap();
    let task = save(&mut m, "task", None, json!({"title":"ov2n7j"}));
    let news = |m: &mut Client, more: Value| {
        let mut ask = json!({"action":"news"});
        ask.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let said = send(m, ask);
        said["news"].as_array().unwrap().clone()
    };
    let mut comment = |chat: &str, text: &str| {
        s.add_bot_comment_notice(text, "f4tm8y", chat, text, &task)
            .unwrap();
    };
    comment("c7hx", "w1rb");
    assert!(news(&mut m, json!({})).is_empty());
    comment("c7hx", "w2rb");
    let told = news(&mut m, json!({"open":["q5zn"]}));
    assert_eq!(told.len(), 1);
    assert_eq!(
        (&told[0]["title"], &told[0]["body"]),
        (&json!("w2rb"), &json!("f4tm8y"))
    );
    assert!(news(&mut m, json!({})).is_empty());
    for (n, open) in [&task, "c7hx"].into_iter().enumerate() {
        comment("c7hx", &format!("w3rb{n}"));
        assert!(news(&mut m, json!({"open":[open]})).is_empty());
    }
    comment("c7hx", "w4rb");
    assert!(news(&mut m, json!({"quiet":true})).is_empty());
    let due = malakt_core::view::now();
    save(&mut m, "task", None, json!({"title":"z6qp3n","due":due}));
    let sweep = json!({"op":"act","act":"sweep"}).to_string();
    assert!(!m.call(&sweep).contains("error"));
    assert!(news(&mut m, json!({})).is_empty());
    put(&mut m, "settings", "", json!({"LockedNotices":"hidden"}));
    comment("c7hx", "w5rb");
    let told = news(&mut m, json!({}));
    assert_eq!(told[0]["title"], "新しい通知があります");
    assert!(!json!(told).to_string().contains("f4tm8y"));
}

#[test]
fn a_ticket_used_by_someone_else_is_told_on_the_phone() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("n8dv5w")).unwrap();
    send(&mut m, json!({"action":"news"}));
    let task = save(&mut m, "task", None, json!({"title":"ov2n7j"}));
    let mut act =
        |ask: Value| -> Value { serde_json::from_str(&m.call(&ask.to_string())).unwrap() };
    let person = act(json!({"op":"act","act":"new_person","id":task}));
    let made = act(json!({"op":"act","act":"issue_ticket","id":task,"person":person["id"]}));
    let line = format!("redeem {} --message k3vp", made["secret"].as_str().unwrap());
    send(&mut m, json!({"action":"console","line":line}));
    let told = send(&mut m, json!({"action":"news"}));
    assert!(told["news"][0]["title"]
        .as_str()
        .unwrap()
        .contains("ov2n7j"));
}

#[test]
fn the_lock_forgets_the_undo_history_and_keeps_the_tasks() {
    let _one = alone();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v7mk3d");
    let path = path.to_str().unwrap();
    let ask = |request: Value| -> Value {
        serde_json::from_str(&malakt_mobile::request(path, &request.to_string())).unwrap()
    };
    let add =
        |title: &str| ask(json!({"op":"act","act":"add_task","scope":"unfiled","title":title}));
    let undo = json!({"op":"act","act":"undo"});
    add("ov2n7j");
    add("z6qp3n");
    assert_eq!(ask(undo.clone())["undone"], true);
    assert_eq!(ask(json!({"forget":path})), json!({}));
    assert_eq!(ask(undo)["undone"], false);
    let left = ask(json!({"op":"native","action":"home"}));
    assert_eq!(left["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(left["tasks"][0]["title"], "ov2n7j");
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
        ("presetName", "mb2wn8"),
        ("Accent", "#997799"),
        ("theme", "light"),
    ] {
        put(&mut m, "settings", "", json!({key:value}));
    }
    drop(m);
    let mut m = Client::open(&path).unwrap();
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
    send(
        &mut m,
        json!({"action":"plugin","command":"enable","values":{"id":p["id"]}}),
    );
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
    let missed = send(&mut m, excluded.clone());
    assert_eq!(
        (&missed["changed"], &missed["missed"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(send(&mut m, excluded)["missed"], false);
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
fn a_list_and_a_task_open_beside_a_plugin_that_fails() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("q7xk2mvp");
    std::fs::create_dir(&folder).unwrap();
    let about = r#"
id = "q7xk2mvp"
name = "t4hz9w"
version = "1.0.0"
api = 1
description = "名前はまだ無い。"
permissions = ["read"]
[[fields]]
id = "x9d3"
title = "k7vq2m"
[[columns]]
id = "p4yn"
title = "w8dk3r"
"#;
    std::fs::write(folder.join("plugin.toml"), about).unwrap();
    let wasm = r#"(module
        (func (export "column") (result i32) unreachable)
        (func (export "field") (result i32) unreachable))"#;
    std::fs::write(folder.join("plugin.wasm"), wat::parse_str(wasm).unwrap()).unwrap();
    let mut m = Client::open(dir.path().join("k3vn8rtc")).unwrap();
    let ws = space(&mut m, "m5zx82", None);
    let id = save(
        &mut m,
        "task",
        None,
        json!({"title":"吾輩は猫である。","workspace":ws}),
    );
    let mut plugin = |command: &str, values: Value| {
        send(
            &mut m,
            json!({"action":"plugin","command":command,"values":values}),
        )
    };
    let kept = plugin("install", json!({"path":folder}));
    let packages = kept["packages"].as_array().unwrap();
    let made = packages.iter().find(|p| p["name"] == "t4hz9w").unwrap();
    plugin("enable", json!({"id":made["id"]}));
    let list = view(&mut m, json!({"view":"list","scope":ws}));
    assert!(list["faults"][0].as_str().unwrap().contains("w8dk3r"));
    assert_eq!(list["rows"][0]["id"], id);
    let sheet = view(&mut m, json!({"view":"task","id":id}));
    let field = &sheet["plugins"][0]["fields"][0];
    assert!(field["fault"].as_str().unwrap().contains("t4hz9w"));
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
    reject(&mut m, "rename.saved-0", " t2mp7j ");
    reject(&mut m, "rename.saved-0", "");
    reject(&mut m, "remove.saved-0", "t2mp7j");
    reject(&mut m, "remove.saved-7", "kr5z8q");
    reject(&mut m, "Accent", "z8y7j3");
    let look = json!({"view":"look"});
    let before = view(&mut m, look.clone());
    let stock = malakt_core::appearance::THEMES[0].name;
    put(&mut m, "settings", "", json!({"rename.saved-1":stock}));
    put(&mut m, "settings", "", json!({"rename.saved-1":" m93vjk "}));
    put(&mut m, "settings", "", json!({"remove.saved-0":"kr5z8q"}));
    reject(&mut m, "remove.saved-0", "kr5z8q");
    drop(m);
    let mut m = Client::open(&path).unwrap();
    let saved = Store::open(&path).unwrap().setting("presets").unwrap();
    let list: Vec<Value> = serde_json::from_str(&saved.unwrap()).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["name"], "m93vjk");
    assert_eq!(list[0]["accent"], "#3727aa");
    put(&mut m, "settings", "", json!({"remove.saved-0":"m93vjk"}));
    assert_eq!(view(&mut m, look), before);
    assert!(Store::open(path)
        .unwrap()
        .setting("presets")
        .unwrap()
        .is_none());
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
fn a_first_start_that_reads_and_writes_at_once_makes_one_self() {
    let _one = alone();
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
    let _one = alone();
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
fn roles_are_listed_by_name() {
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
    assert!(run("help").contains("redeem"));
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
        json!({"memory":"","checkIn":"","botModel":""}),
        json!({"memory":"名前はまだ無い。","checkIn":"09:00","botModel":"f7w2gj"}),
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
    assert_eq!(store.ai_skill(&rule).unwrap().body, "名前はまだ無い。");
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

#[test]
fn an_event_of_the_phone_and_a_task_are_synced_with_one_request() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("r5h2kw")).unwrap();
    let ws = space(&mut m, "m5zx82", None);
    let places = send(&mut m, json!({"action":"agenda_places"}));
    assert_eq!(
        places["places"][0],
        json!({"id":ws,"name":"m5zx82","within":[]})
    );
    let day = malakt_core::view::add_days(&malakt_core::view::today(), 4);
    let (start, due) = (format!("{day} 14:00"), format!("{day} 15:00"));
    let item = json!({"id":"p6u4l1","title":"ov2n7j","description":"","start":start,"due":due});
    let made = send(
        &mut m,
        json!({"action":"agenda","kind":"event","workspaces":[ws],"into":ws,"writable":true,"items":[item]}),
    );
    assert_eq!((&made["added"], &made["writes"]), (&json!(1), &json!([])));
    let rows = listed(&mut m, &ws);
    assert_eq!(rows.len(), 1);
    let form = send(
        &mut m,
        json!({"action":"edit","kind":"task","id":rows[0]["id"]}),
    );
    assert_eq!(form["values"]["start"], start);
    let again = send(
        &mut m,
        json!({"action":"agenda","kind":"event","workspaces":[ws],"into":ws,"writable":true,"items":[item],"links":made["links"]}),
    );
    assert_eq!((&again["added"], &again["updated"]), (&json!(0), &json!(0)));
}

#[test]
fn a_clock_that_ends_is_told_ahead_and_rings_the_chosen_sound() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("q7xk2m.db")).unwrap();
    let chosen = json!({"sound":"plugin:studio/bell"});
    let styled = act(
        &mut m,
        json!({"act":"clock_style","owner":"timer","set":chosen}),
    );
    assert_eq!(styled["ring"], json!({"owner":"timer","field":"sound"}));
    send(
        &mut m,
        json!({"action":"clock","command":"duration","task":"0:01"}),
    );
    let started = send(&mut m, json!({"action":"clock","command":"start"}));
    assert_eq!(started["chimes"], json!([]));
    let base = view(&mut m, json!({"view":"base"}));
    let end = base["clockAt"].as_i64().unwrap();
    let told = send(&mut m, json!({"action":"alerts"}));
    assert_eq!(told["alerts"][0]["title"], "タイマーが終わりました");
    assert_eq!(told["alerts"][0]["id"], json!(format!("clock-{end}")));
    assert_eq!(
        told["alerts"][0]["chime"],
        json!(format!("timer.face:{end}"))
    );
    assert!(!told["alerts"][0]["sound"].as_str().unwrap().is_empty());
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let ended = send(&mut m, json!({"action":"clock"}));
    assert_eq!(ended["run"], "done");
    assert_eq!(ended["chimes"][0]["id"], json!(format!("timer.face:{end}")));
    assert_eq!(
        (&ended["chimes"][0]["owner"], &ended["chimes"][0]["field"]),
        (&json!("timer"), &json!("sound"))
    );
    let file = dir.path().join("w5c8hz.wav");
    send(
        &mut m,
        json!({"action":"clock_sound","owner":"timer","field":"sound","path":file}),
    );
    assert!(std::fs::read(file).unwrap().starts_with(b"RIFF"));
}

#[test]
fn a_page_sends_only_where_it_is_allowed_and_keeps_its_certificates() {
    let root = tempfile::tempdir().unwrap();
    let mut m = Client::open(root.path().join("n4rj9w.sqlite")).unwrap();
    let page = save(
        &mut m,
        "artifact",
        None,
        json!({"title":"k92cvb","format":"html","body":"<p>吾輩は猫である。</p>"}),
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut lines = std::io::BufReader::new(&stream);
        let mut asked = String::new();
        while !asked.ends_with("\r\n\r\n") {
            std::io::BufRead::read_line(&mut lines, &mut asked).unwrap();
        }
        std::io::Write::write_all(
            &mut &stream,
            b"HTTP/1.1 200 OK\r\ncontent-length: 6\r\nconnection: close\r\n\r\nt8mz4q",
        )
        .unwrap();
        asked
    });
    let text = json!({"id":4,"name":"fetch","args":{
        "url":format!("{origin}/a"),"headers":[["x-w5hk8d","n4rj9w"]]
    }})
    .to_string();
    let net = |m: &mut Client, command: &str, more: Value| {
        let mut ask = json!({"action":"page_net","command":command,"artifact":page});
        for (key, value) in more.as_object().unwrap() {
            ask[key] = value.clone();
        }
        send(m, ask)
    };
    let decide = |m: &mut Client, allowed: bool, cert: Value| {
        let choice = json!({"origin":origin,"allowed":allowed,"cert":cert});
        net(m, "decide", choice)
    };

    let first = net(&mut m, "ask", json!({"text":text}));
    assert_eq!(first["origin"], json!(origin));
    assert_eq!(first["row"]["state"], "許可待ち");
    assert_eq!(first["row"]["heads"], json!(["x-w5hk8d: n4rj9w"]));
    assert!(first["script"].is_null());

    let shut = decide(&mut m, false, Value::Null);
    assert_eq!(shut["hosts"][0]["allowed"], false);
    let no = net(&mut m, "ask", json!({"text":text}));
    assert_eq!(no["row"]["state"], "拒否");
    assert!(no["script"]
        .as_str()
        .unwrap()
        .contains(&malakt_screens::native::page_net::not_allowed(&origin)));

    decide(&mut m, true, Value::Null);
    let ready = net(&mut m, "ask", json!({"text":text}));
    assert_eq!(ready["row"]["state"], "送信中");
    let got = net(&mut m, "fetch", json!({"text":text}));
    assert_eq!(got["row"]["state"], "200　6 B");
    assert!(got["script"].as_str().unwrap().contains("\"status\":200"));
    assert!(served.join().unwrap().contains("x-w5hk8d: n4rj9w"));

    let p12 = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../app/tests/fixtures/legacy.p12"
    );
    let chosen = root.path().join("w5hk8d.p12");
    std::fs::copy(p12, &chosen).unwrap();
    let added = net(
        &mut m,
        "add_cert",
        json!({"path":chosen,"password":"w8dz3nq7"}),
    );
    std::fs::remove_file(&chosen).unwrap();
    let cert = added["id"].as_str().unwrap();
    let kept = root.path().join("certs").join(cert).join("w5hk8d.p12");
    assert!(kept.exists());
    let seen = json!({"origin":origin,"allowed":true,"cert":null});
    decide(&mut m, false, Value::Null);
    let mut late = seen.clone();
    late["cert"] = json!(cert);
    late["only"] = json!("cert");
    let told = net(&mut m, "decide", late);
    assert_eq!(told["hosts"][0]["allowed"], false);
    assert_eq!(told["hosts"][0]["cert"], json!(cert));
    let mut late = seen;
    late["only"] = json!("allowed");
    let told = net(&mut m, "decide", late);
    assert_eq!(told["hosts"][0]["allowed"], true);
    assert_eq!(told["hosts"][0]["cert"], json!(cert));
    let with = decide(&mut m, true, json!(cert));
    assert_eq!(with["certs"], json!([{"id":cert,"name":"w5hk8d.p12"}]));
    assert_eq!(with["hosts"][0]["cert"], cert);
    let ready = net(&mut m, "ask", json!({"text":text}));
    assert_eq!(ready["cert"], cert);
    assert_eq!(ready["row"]["cert"], "w5hk8d.p12");

    net(&mut m, "remove_cert", json!({"cert":cert}));
    assert!(!kept.exists());
    let left = net(&mut m, "forget", json!({"origin":origin}));
    assert_eq!(left, json!({"hosts":[],"certs":[]}));
}

#[test]
fn clocks_that_end_together_both_ring_and_a_silent_one_is_told_as_silent() {
    use malakt_core::{pomodoro, timer};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2m.db");
    let mut m = Client::open(path.clone()).unwrap();
    for (owner, set) in [
        ("timer", json!({"sound":"plugin:studio/bell"})),
        ("pomodoro", json!({"sound":"plugin:studio/bell"})),
    ] {
        act(&mut m, json!({"act":"clock_style","owner":owner,"set":set}));
    }
    let mut s = malakt_core::Store::open(&path).unwrap();
    let work = i64::from(s.pomodoro_settings().unwrap().work) * 60_000;
    let ended = malakt_core::now_ms() - 1_000;
    s.timer(timer::Op::SetLength(60), ended - 60_000).unwrap();
    s.timer(timer::Op::Start, ended - 60_000).unwrap();
    s.pomodoro(pomodoro::Op::Start { task: None }, ended - work)
        .unwrap();
    let clock = send(&mut m, json!({"action":"clock"}));
    let owners: Vec<_> = clock["chimes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|chime| chime["owner"].as_str().unwrap())
        .collect();
    assert_eq!(owners, ["timer", "pomodoro"]);
    act(
        &mut m,
        json!({"act":"clock_style","owner":"timer","set":{"sound":""}}),
    );
    send(&mut m, json!({"action":"clock","command":"reset"}));
    send(&mut m, json!({"action":"clock","command":"start"}));
    let told = send(&mut m, json!({"action":"alerts"}));
    let rows = told["alerts"].as_array().unwrap();
    let timer = rows.iter().find(|row| row["owner"] == "timer").unwrap();
    assert_eq!(timer["sound"], "");
}

#[test]
fn a_folder_of_a_resource_pack_tells_the_files_to_copy() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = Client::open(dir.path().join("q7xk2m.db")).unwrap();
    let pack = dir.path().join("w5c8hz");
    std::fs::create_dir(&pack).unwrap();
    std::fs::write(
        pack.join("plugin.toml"),
        "id = \"w5c8hz\"\nname = \"t4hz9w\"\nversion = \"1.0.0\"\napi = 1\n[[sounds]]\nid = \"n4rj9w\"\ntitle = \"k92cvb\"\nfile = \"n4rj9w.wav\"\n",
    )
    .unwrap();
    let ask = json!({"action":"plugin","command":"module_path","values":{"path":pack}});
    assert_eq!(send(&mut m, ask), json!({"files":["n4rj9w.wav"]}));
}

#[test]
fn romaji_after_an_at_sign_suggests_a_bot_with_a_kana_name() {
    let _one = alone();
    let mut m = Client::open(":memory:").unwrap();
    let bot = act(&mut m, json!({"act":"new_bot"}))["id"].clone();
    act(&mut m, json!({"act":"rename_bot","id":bot,"text":"えて"}));
    let made = json!({"act":"add_task","scope":"unfiled","title":"吾輩は猫である。"});
    let task = act(&mut m, made)["id"].clone();
    let faces = view(&mut m, json!({"view":"task","id":task}))["mentions"].clone();
    let suggest = |before: &str| {
        let ask = json!({"suggest":"mentions","before":before,"faces":faces});
        let said: Value =
            serde_json::from_str(&malakt_mobile::request("", &ask.to_string())).unwrap();
        said["found"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| {
                let name = faces[hit["at"].as_u64().unwrap() as usize]["name"].clone();
                (name, hit["before"].clone())
            })
            .collect::<Vec<_>>()
    };
    for typed in ["@e", "＠e", "@え", "@エ"] {
        assert_eq!(
            suggest(typed),
            [(json!("えて"), json!("@えて "))],
            "{typed}"
        );
    }
    let all: Vec<Value> = suggest("名前は @")
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(all, ["自分", "AI bot", "えて"]);
    assert!(suggest("えて").is_empty());
}

#[test]
fn a_stopped_talk_does_not_wait_for_the_reply_of_the_service() {
    let _one = alone();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("k7vh9p");
    let mut m = Client::open(&path).unwrap();
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", service.local_addr().unwrap());
    let bot = view(&mut m, json!({"view":"base"}))["mainBotId"].clone();
    let original = view(&mut m, json!({"view":"talk","bot":bot}));
    let id = original["id"].clone();
    let served = serde_json::Map::from_iter([
        ("message".to_owned(), json!("吾輩は猫である。")),
        ("provider".to_owned(), json!("local")),
        ("endpoint".to_owned(), json!(url)),
        ("model".to_owned(), json!("n3v8qd")),
    ]);
    let user = std::thread::spawn(move || {
        let (asked, _) = service.accept().unwrap();
        let mut m = Client::open(&path).unwrap();
        send(&mut m, json!({"action":"stop","id":id}));
        (service, asked)
    });
    let mut values = original["values"].clone();
    values.as_object_mut().unwrap().extend(served);
    let ask = json!({"op":"native","action":"ask","original":original,"values":values});
    let ended = m.call(&ask.to_string());
    drop(user.join().unwrap());
    assert!(ended.contains("中止しました"), "{ended}");
}

#[test]
fn an_artifact_made_from_its_task_is_restored_to_its_first_version_and_still_opened_from_the_task()
{
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a7rq2d");
    let mut m = Client::open(&path).unwrap();
    let task = save(&mut m, "task", None, json!({"title":"t3hn6w"}));
    let id = save(
        &mut m,
        "artifact",
        None,
        json!({"title":"p9xk4c","task":task,"body":"# 吾輩は猫である。"}),
    );
    let shown = view(&mut m, json!({"view":"task","id":task}));
    assert!(shown.to_string().contains("p9xk4c"), "{shown}");
    let first = send(&mut m, json!({"action":"edit","kind":"artifact","id":id}))["values"].clone();
    save(
        &mut m,
        "artifact",
        Some(&id),
        json!({"format":"html","body":"<b>名前はまだ無い。</b>"}),
    );
    let edited = send(&mut m, json!({"action":"edit","kind":"artifact","id":id}))["values"].clone();
    let page = send(&mut m, json!({"action":"preview","id":id,"values":edited}));
    assert!(page["html"]
        .as_str()
        .unwrap()
        .contains("<b>名前はまだ無い。</b>"));
    send(
        &mut m,
        json!({"action":"restore","id":id,"n":1,"stamp":edited["stamp"]}),
    );
    let back = send(&mut m, json!({"action":"preview","id":id,"values":first}));
    assert!(back["html"]
        .as_str()
        .unwrap()
        .contains("<h1>吾輩は猫である。</h1>"));
    drop(m);

    let mut m = Client::open(&path).unwrap();
    let opened = view(&mut m, json!({"view":"task","id":task}));
    assert!(opened.to_string().contains("p9xk4c"), "{opened}");
    let kept = send(&mut m, json!({"action":"edit","kind":"artifact","id":id}))["values"].clone();
    let again = send(&mut m, json!({"action":"preview","id":id,"values":kept}));
    assert!(again["html"]
        .as_str()
        .unwrap()
        .contains("<h1>吾輩は猫である。</h1>"));
}

#[test]
fn a_schedule_made_on_the_phone_makes_a_task_each_round_and_stops_when_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("w4np8c");
    let mut m = Client::open(&path).unwrap();
    let rule = make(
        &mut m,
        "schedule",
        None,
        json!({"name":"k4bd7w","enabled":true}),
    );
    let mut store = Store::open(&path).unwrap();
    let first = store.schedule(&rule).unwrap().next_at;
    assert!(store
        .sweep_schedules("1970-01-01 00:00")
        .unwrap()
        .is_empty());
    let made = store.sweep_schedules(&first).unwrap();
    assert_eq!(made.len(), 1);
    assert!(listed(&mut m, "all").iter().any(|row| row["id"] == made[0]));
    act(
        &mut m,
        json!({"act":"status","id":made[0],"status":"completed"}),
    );
    let all = store.all_tasks().unwrap();
    let done = all.iter().find(|t| t.id == made[0]).unwrap();
    assert_eq!(done.status, Status::Completed);

    let second = store.schedule(&rule).unwrap().next_at;
    assert_ne!(second, first);
    let next = store.sweep_schedules(&second).unwrap();
    assert_eq!(next.len(), 1);
    assert!(listed(&mut m, "all").iter().any(|row| row["id"] == next[0]));

    put(&mut m, "schedule", &rule, json!({"enabled":false}));
    assert!(store
        .sweep_schedules("2099-12-31 23:59")
        .unwrap()
        .is_empty());
    let titled = store
        .all_tasks()
        .unwrap()
        .iter()
        .filter(|t| t.title == "k4bd7w")
        .count();
    assert_eq!(titled, 2);
}

#[test]
fn a_csv_imported_on_the_phone_keeps_titles_dues_and_status_through_an_archive() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("k8vd2e");
    let mut m = Client::open(&source).unwrap();
    let ws = space(&mut m, "t3hu6g", None);
    let file = dir.path().join("y4pz7n.csv");
    std::fs::write(
        &file,
        "Task ID,Task Name,Task Content,Status,Priority,Assignees,Due Date,Start Date,Parent ID,Tags,Comments\n\
         a1k7m2,p3vx8d,,complete,,,1714521600000,,,,\n\
         b9q4t6,w6zr1c,,to do,,,1717200000000,,,,\n\
         c2h8y5,m7fn3s,,in progress,,,,,,,\n",
    )
    .unwrap();
    send(
        &mut m,
        json!({"action":"caldav","command":"import","values":{"path":file,"workspace":ws,"provider":"clickup"}}),
    );
    let before = Store::open(&source).unwrap();
    let imported = before
        .tasks(malakt_core::Scope::All, &Default::default())
        .unwrap();
    assert_eq!(imported.len(), 3);
    let middle = imported
        .iter()
        .find(|t| t.title == "w6zr1c")
        .unwrap()
        .id
        .clone();
    act(
        &mut m,
        json!({"act":"status","id":middle,"status":"in_process"}),
    );
    drop(before);
    let archive = dir.path().join("g2sw9t.zip");
    send(&mut m, json!({"action":"export","path":archive}));
    let mut other = Client::open(dir.path().join("r5ng0u")).unwrap();
    send(&mut other, json!({"action":"import","path":archive}));

    let kept = |path: &std::path::Path| {
        let store = Store::open(path).unwrap();
        let mut rows: Vec<(String, Option<String>, Status)> = store
            .tasks(malakt_core::Scope::All, &Default::default())
            .unwrap()
            .into_iter()
            .map(|t| (t.title, t.due, t.status))
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        rows
    };
    let here = kept(&source);
    assert_eq!(here.len(), 3);
    assert_eq!(here.iter().filter(|row| row.1.is_some()).count(), 2);
    assert_eq!(kept(&dir.path().join("r5ng0u")), here);
    assert!(here
        .iter()
        .any(|row| row.0 == "w6zr1c" && row.2 == Status::InProcess));
}

#[test]
fn a_task_with_a_file_moved_to_another_workspace_keeps_the_file_and_undo_brings_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path().join("n6sx0r")).unwrap();
    let home = space(&mut client, "w5gd1p", None);
    let other = space(&mut client, "k3yb8t", None);
    let task = act(
        &mut client,
        json!({"act":"add_task","scope":home,"title":"c8rf4m"}),
    )["id"]
        .clone();
    let source = dir.path().join("j2nq7v.txt");
    std::fs::write(&source, "吾輩は猫である。").unwrap();
    send(
        &mut client,
        json!({"action":"attach","id":task,"path":source}),
    );
    let sheet = view(&mut client, json!({"view":"task","id":task}));
    assert_eq!(sheet["files"].as_array().unwrap().len(), 1);
    assert!(listed(&mut client, &home)
        .iter()
        .any(|row| row["id"] == task));

    act(
        &mut client,
        json!({"act":"move","ids":[task],"workspace":other}),
    );
    assert!(listed(&mut client, &home)
        .iter()
        .all(|row| row["id"] != task));
    assert!(listed(&mut client, &other)
        .iter()
        .any(|row| row["id"] == task));
    let moved = view(&mut client, json!({"view":"task","id":task}));
    assert_eq!(moved["files"].as_array().unwrap().len(), 1);
    let copy = dir.path().join("r9wp3e");
    send(
        &mut client,
        json!({"action":"copy_file","id":moved["files"][0]["id"],"path":copy}),
    );
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        std::fs::read(&source).unwrap()
    );

    assert_eq!(act(&mut client, json!({"act":"undo"}))["undone"], true);
    assert!(listed(&mut client, &home)
        .iter()
        .any(|row| row["id"] == task));
    assert!(listed(&mut client, &other)
        .iter()
        .all(|row| row["id"] != task));
    let back = view(&mut client, json!({"view":"task","id":task}));
    assert_eq!(back["files"].as_array().unwrap().len(), 1);
}

#[test]
fn two_edits_of_a_task_undo_one_at_a_time_and_the_priority_order_follows_each_step() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m4vj1x");
    let mut m = Client::open(&path).unwrap();
    let ws = space(&mut m, "t6rn2c", None);
    let first = save(
        &mut m,
        "task",
        None,
        json!({"title":"q7xk2m","workspace":ws,"priority":"5"}),
    );
    let second = save(
        &mut m,
        "task",
        None,
        json!({"title":"w8jv94","workspace":ws,"priority":"9"}),
    );
    let order = |m: &mut Client| -> Vec<String> {
        let list = view(
            m,
            json!({"view":"list","scope":ws,"sort":1,"descending":false}),
        );
        list["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(order(&mut m), [first.clone(), second.clone()]);

    save(
        &mut m,
        "task",
        Some(&second),
        json!({"title":"e5nd7b","priority":"1","description":"吾輩は猫である。","urls":"https://q7xk2m.example","estimate":"2h"}),
    );
    assert_eq!(order(&mut m), [second.clone(), first.clone()]);

    save(&mut m, "task", Some(&second), json!({"priority":"9"}));
    assert_eq!(order(&mut m), [first.clone(), second.clone()]);

    assert_eq!(act(&mut m, json!({"act":"undo"}))["undone"], true);
    assert_eq!(order(&mut m), [second.clone(), first.clone()]);
    assert_eq!(act(&mut m, json!({"act":"undo"}))["undone"], true);
    assert_eq!(order(&mut m), [first.clone(), second.clone()]);

    drop(m);
    let task = Store::open(&path).unwrap().task(&second).unwrap();
    assert_eq!(task.title, "w8jv94");
    assert_eq!(task.priority, 9);
    assert!(task.urls.is_empty());
}

#[test]
fn copies_made_on_the_phone_take_a_new_due_and_go_away_step_by_step_with_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("k7bw2n");
    let mut m = Client::open(&path).unwrap();
    let ws = space(&mut m, "c5vq8h", None);
    let mut add = |title: &str| {
        save(
            &mut m,
            "task",
            None,
            json!({"title":title,"workspace":ws,"due":"2099-03-01"}),
        )
    };
    let originals = [add("j4mt9x"), add("z6rd3p")];
    act(&mut m, json!({"act":"duplicate","ids":originals}));

    let store = Store::open(&path).unwrap();
    let dues = || -> Vec<(bool, Option<String>)> {
        store
            .all_tasks()
            .unwrap()
            .iter()
            .map(|t| (originals.contains(&t.id), t.due.clone()))
            .collect()
    };
    let old = Some("2099-03-01".to_owned());
    let new = Some("2099-04-15".to_owned());
    let count = |of_original: bool, due: &Option<String>| {
        dues()
            .iter()
            .filter(|(original, at)| *original == of_original && at == due)
            .count()
    };
    assert_eq!((count(true, &old), count(false, &old)), (2, 2));

    let copies: Vec<String> = store
        .all_tasks()
        .unwrap()
        .iter()
        .map(|t| t.id.clone())
        .filter(|id| !originals.contains(id))
        .collect();
    act(
        &mut m,
        json!({"act":"bulk","ids":copies,"to":{"due":"2099-04-15"}}),
    );
    assert_eq!((count(true, &old), count(false, &new)), (2, 2));

    assert_eq!(act(&mut m, json!({"act":"undo"}))["undone"], true);
    assert_eq!((count(true, &old), count(false, &old)), (2, 2));
    assert_eq!(act(&mut m, json!({"act":"undo"}))["undone"], true);
    assert_eq!((count(true, &old), dues().len()), (2, 2));
}

#[test]
fn an_enabled_plugin_runs_once_for_an_added_task_and_once_for_its_completion() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("q7xk2mvp");
    std::fs::create_dir(&folder).unwrap();
    let request = json!({"name": "create_task", "args": {"title": "名前はまだ無い"}}).to_string();
    let stores: String = request
        .bytes()
        .enumerate()
        .map(|(i, b)| {
            format!("(call $store (i64.add (local.get $p) (i64.const {i})) (i32.const {b}))")
        })
        .collect();
    let wasm = format!(
        r#"(module
            (import "extism:host/env" "alloc" (func $alloc (param i64) (result i64)))
            (import "extism:host/env" "store_u8" (func $store (param i64 i32)))
            (import "extism:host/user" "call_tool" (func $call (param i64) (result i64)))
            (func (export "event") (result i32) (local $p i64)
              (local.set $p (call $alloc (i64.const {})))
              {stores}
              (drop (call $call (local.get $p)))
              (i32.const 0)))"#,
        request.len()
    );
    std::fs::write(folder.join("plugin.wasm"), wat::parse_str(wasm).unwrap()).unwrap();
    let about = "id = \"q7xk2mvp\"\nname = \"h3nd8wzr\"\nversion = \"1\"\napi = 1\n\
                 permissions = [\"write\"]\nevents = [\"added\", \"completed\"]\n";
    std::fs::write(folder.join("plugin.toml"), about).unwrap();
    let mut m = Client::open(dir.path().join("k3vn8rtc")).unwrap();
    let mut plugin = |command: &str, values: Value| {
        send(
            &mut m,
            json!({"action":"plugin","command":command,"values":values}),
        )
    };
    let kept = plugin("install", json!({"path":folder}));
    let packages = kept["packages"].as_array().unwrap();
    let package = packages.iter().find(|p| p["name"] == "h3nd8wzr").unwrap();
    plugin("enable", json!({"id":package["id"]}));
    let hand = |m: &mut Client| {
        send(m, json!({"action":"job","command":"routine"}));
        listed(m, "all")
            .iter()
            .filter(|t| t["title"] == "名前はまだ無い")
            .count()
    };
    assert_eq!(hand(&mut m), 0);
    let id = save(&mut m, "task", None, json!({"title":"吾輩は猫である"}));
    assert_eq!(hand(&mut m), 1);
    assert_eq!(hand(&mut m), 1);
    save(&mut m, "task", Some(&id), json!({"status":"completed"}));
    assert_eq!(hand(&mut m), 2);
    assert_eq!(hand(&mut m), 2);
}

#[test]
fn the_lock_screen_gets_the_main_bot_while_locked_unless_it_is_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2mvp");
    let path = path.to_str().unwrap();
    let mut s = malakt_core::Store::open(path).unwrap();
    s.create_ai_bot("m4z8rt2q", "").unwrap();
    let main = s.create_ai_bot("v9hd3kpw", "").unwrap();
    let main = s
        .update_ai_bot(
            &main.id,
            &malakt_core::bots::BotPatch {
                icon: Some(Some("squirrel".into())),
                ..Default::default()
            },
        )
        .unwrap();
    s.set_main_ai_bot(&main.id).unwrap();
    malakt_core::lock::enable(&mut s).unwrap();
    let ask = || -> Value {
        serde_json::from_str(&malakt_mobile::request(
            path,
            &json!({"greeter":path}).to_string(),
        ))
        .unwrap()
    };
    let shown = ask();
    assert_eq!(shown["face"]["icon"], "squirrel");
    assert!(shown["art"]["squirrel"]["outlines"].is_array());
    malakt_core::lock::set_shows_bot(&mut s, false).unwrap();
    assert_eq!(ask(), json!({"shows":false}));
}

#[test]
fn a_pc_profile_takes_the_bot_setting_of_the_lock_screen_from_the_phone() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("pc-q7xk2mvp");
    let mut home = malakt_core::Store::open(dir.path().join("data.sqlite3")).unwrap();
    malakt_core::Store::open(&copy)
        .unwrap()
        .create_ai_bot("m4z8rt2q", "")
        .unwrap();
    std::fs::write(dir.path().join("pc-q7xk2mvp.pc"), "{}").unwrap();
    let path = copy.to_str().unwrap();
    let ask = || -> Value {
        serde_json::from_str(&malakt_mobile::request(
            path,
            &json!({"greeter":path}).to_string(),
        ))
        .unwrap()
    };
    assert_eq!(ask()["shows"], true);
    malakt_core::lock::set_shows_bot(&mut home, false).unwrap();
    assert_eq!(ask(), json!({"shows":false}));
}

#[test]
fn a_task_open_on_the_phone_and_deleted_on_the_pc_refuses_the_comment_and_does_not_bring_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("k6ds0e");
    let mut phone = Client::open(&path).unwrap();
    let id = act(&mut phone, json!({"act":"add_task","title":"q7xk2m"}))["id"].clone();
    let opened = view(&mut phone, json!({"view":"task","id":id}));
    assert_eq!(opened["title"], "q7xk2m");
    let form = send(&mut phone, json!({"action":"edit","kind":"task","id":id}));
    let mut pc = Store::open(&path).unwrap();
    pc.delete_task(id.as_str().unwrap()).unwrap();
    drop(pc);
    let mut values = form["values"].clone();
    values["comment"] = json!("3yh5xt");
    let sent = json!({"op":"native","action":"save","kind":"task","id":id,"original":form["values"],"values":values});
    let refused: Value = serde_json::from_str(&phone.call(&sent.to_string())).unwrap();
    assert!(refused.get("error").is_some(), "{refused}");
    let pc = Store::open(&path).unwrap();
    assert!(pc.task(id.as_str().unwrap()).is_err());
    assert!(pc.all_tasks().unwrap().iter().all(|t| t.title != "q7xk2m"));
}

#[test]
fn a_task_copied_and_moved_on_the_phone_keeps_each_file_when_the_other_task_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::open(dir.path().join("v3fk7s")).unwrap();
    let home = space(&mut client, "n8qe2r", None);
    let other = space(&mut client, "d5ym1w", None);
    let task = act(
        &mut client,
        json!({"act":"add_task","scope":home,"title":"j2nq7v"}),
    )["id"]
        .clone();
    let first = dir.path().join("b7tc4p.txt");
    std::fs::write(&first, "吾輩は猫である。").unwrap();
    send(
        &mut client,
        json!({"action":"attach","id":task,"path":first}),
    );
    let copy = act(&mut client, json!({"act":"duplicate","ids":[task]}))["id"].clone();
    let second = dir.path().join("x9ek3d.txt");
    std::fs::write(&second, "名前はまだ無い。").unwrap();
    send(
        &mut client,
        json!({"action":"attach","id":copy,"path":second}),
    );
    act(
        &mut client,
        json!({"act":"move","ids":[copy],"workspace":other}),
    );
    let copy_file = |client: &mut Client, task: &Value| -> Value {
        let view = view(client, json!({"view":"task","id":task}));
        view["files"][0]["id"].clone()
    };
    assert!(listed(&mut client, &other)
        .iter()
        .any(|row| row["id"] == copy));

    act(&mut client, json!({"act":"delete_tasks","ids":[task]}));
    assert!(listed(&mut client, &home)
        .iter()
        .all(|row| row["id"] != task));
    let left = dir.path().join("m4ab9q");
    let file = copy_file(&mut client, &copy);
    send(
        &mut client,
        json!({"action":"copy_file","id":file,"path":left}),
    );
    assert_eq!(
        std::fs::read(&left).unwrap(),
        std::fs::read(&second).unwrap()
    );
    assert_eq!(act(&mut client, json!({"act":"undo"}))["undone"], true);
    assert!(listed(&mut client, &home)
        .iter()
        .any(|row| row["id"] == task));
    let back = view(&mut client, json!({"view":"task","id":task}));
    assert_eq!(back["files"].as_array().unwrap().len(), 1);
    let kept = dir.path().join("f2tz6w");
    let first_file = back["files"][0]["id"].clone();
    send(
        &mut client,
        json!({"action":"copy_file","id":first_file,"path":kept}),
    );
    assert_eq!(
        std::fs::read(&kept).unwrap(),
        std::fs::read(&first).unwrap()
    );
}

#[test]
fn a_workspace_deleted_on_the_pc_while_the_phone_has_it_open_leaves_its_list_and_refuses_a_task_added_to_it_after(
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t5gh8e");
    let mut phone = Client::open(&path).unwrap();
    let ws = space(&mut phone, "y2kc7r", None);
    let kept = space(&mut phone, "p9vn3b", None);
    let before = act(
        &mut phone,
        json!({"act":"add_task","scope":ws,"title":"吾輩は猫である。"}),
    )["id"]
        .clone();
    assert!(listed(&mut phone, &ws)
        .iter()
        .any(|row| row["id"] == before));
    let mut pc = Store::open(&path).unwrap();
    pc.delete_workspace(ws.as_str()).unwrap();
    drop(pc);
    assert!(listed(&mut phone, &kept).is_empty());
    let shell = view(&mut phone, json!({"view":"shell"}));
    assert!(shell["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .all(|w| w["id"] != ws));
    let after: Value = serde_json::from_str(
        &phone.call(&json!({"op":"act","act":"add_task","scope":ws,"title":"q7xk2m"}).to_string()),
    )
    .unwrap();
    assert!(after.get("error").is_some(), "{after}");
    let pc = Store::open(&path).unwrap();
    assert!(pc.task(before.as_str().unwrap()).is_err());
    assert!(pc.all_tasks().unwrap().iter().all(|t| t.title != "q7xk2m"));
}
