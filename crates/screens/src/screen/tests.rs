use malakt_core::{chats, timing, NewComment, Role, Status, Store, TaskDraft};
use serde_json::{json, Value};

use super::View;
use crate::{act::Act, native};

fn store() -> Store {
    let mut s = Store::open_in_memory().unwrap();
    s.ensure_self().unwrap();
    s
}

fn see(s: &mut Store, view: Value) -> Value {
    serde_json::from_value::<View>(view)
        .unwrap()
        .read(s)
        .unwrap()
}

fn act(s: &mut Store, act: Value) -> Value {
    serde_json::from_value::<Act>(act).unwrap().run(s).unwrap()
}

fn texts(rows: &Value, key: &str) -> Vec<String> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|row| row[key].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn the_shell_lists_workspaces_under_their_parents_with_the_bots() {
    let mut s = store();
    let top = s.create_workspace(None, "q7xk2m").unwrap();
    let below = s.create_workspace(Some(&top.id), "t4hz9w").unwrap();
    let bot = s.create_ai_bot("b8nq3v", "").unwrap();
    let shell = see(&mut s, json!({"view":"shell"}));
    assert_eq!(texts(&shell["workspaces"], "name"), ["q7xk2m", "t4hz9w"]);
    assert_eq!(shell["workspaces"][0]["children"], true);
    assert_eq!(shell["workspaces"][1]["depth"], 1);
    assert_eq!(shell["workspaces"][1]["parent"], json!(top.id));
    assert_eq!(shell["workspaces"][1]["id"], json!(below.id));
    assert!(texts(&shell["bots"], "id").contains(&bot.id));
    assert_eq!(shell["main"], json!(s.main_ai_bot().unwrap().id));
}

#[test]
fn the_ai_promo_is_hidden_and_shown_again() {
    let mut s = store();
    let hidden = |s: &mut Store| see(s, json!({"view":"base"}))["aiPromoHidden"].clone();
    assert_eq!(hidden(&mut s), false);
    for on in [true, false] {
        act(&mut s, json!({"act":"hide_ai_promo","on":on}));
        assert_eq!(hidden(&mut s), on);
    }
}

#[test]
fn home_shows_the_near_due_dates_and_the_top_workspaces() {
    let mut s = store();
    let space = s.create_workspace(None, "q7xk2m").unwrap();
    s.create_workspace(Some(&space.id), "t4hz9w").unwrap();
    let today = malakt_core::view::now()[..10].to_owned();
    let mut draft = TaskDraft::titled("吾輩は猫である。");
    draft.due = Some(today);
    let near = s.create_task(Some(&space.id), &draft).unwrap();
    s.add_task_in(None, "名前はまだ無い。").unwrap();
    let home = see(&mut s, json!({"view":"home"}));
    assert_eq!(texts(&home["due"], "id"), [near.id]);
    assert_eq!(home["due"][0]["due"]["tone"], "primary");
    assert_eq!(home["due"][0]["status"]["icon"], "circle");
    assert_eq!(texts(&home["spaces"], "name"), ["q7xk2m"]);
}

#[test]
fn a_task_added_from_the_list_opens_in_its_tab() {
    let mut s = store();
    let space = s.create_workspace(None, "q7xk2m").unwrap();
    let made = act(
        &mut s,
        json!({"act":"add_task","scope":space.id,"title":"吾輩は猫である。"}),
    );
    let list = see(
        &mut s,
        json!({"view":"list","scope":space.id,"tab":made["tab"]}),
    );
    assert_eq!(texts(&list["rows"], "title"), ["吾輩は猫である。"]);
    assert_eq!(list["rows"][0]["id"], made["id"]);
    let found = see(
        &mut s,
        json!({"view":"list","scope":space.id,"tab":made["tab"],"q":"猫"}),
    );
    assert_eq!(found["rows"].as_array().unwrap().len(), 1);
}

#[test]
fn every_field_of_a_task_is_saved_from_its_page() {
    let mut s = store();
    let space = s.create_workspace(None, "q7xk2m").unwrap();
    let id = s
        .add_task_in(Some(&space.id), "吾輩は猫である。")
        .unwrap()
        .id;
    let person = s.create_person("t4hz9w", false).unwrap().id;
    for change in [
        json!({"act":"title","id":id,"text":"名前はまだ無い。"}),
        json!({"act":"description","id":id,"text":"書生という人間"}),
        json!({"act":"priority","id":id,"value":1}),
        json!({"act":"percent","id":id,"value":40}),
        json!({"act":"date","id":id,"field":"start","value":"2031-04-02"}),
        json!({"act":"date","id":id,"field":"due","value":"2031-04-05 18:00"}),
        json!({"act":"estimate","id":id,"text":"2 時間"}),
        json!({"act":"add_label","id":id,"text":"b8nq3v"}),
        json!({"act":"add_label","id":id,"text":"c5drx9"}),
        json!({"act":"remove_label","id":id,"text":"c5drx9"}),
        json!({"act":"add_url","id":id,"text":"https://q7xk2m.example/t4hz9w"}),
        json!({"act":"person","id":id,"person":person}),
    ] {
        act(&mut s, change);
    }
    let task = s.task(&id).unwrap();
    assert_eq!(task.title, "名前はまだ無い。");
    assert_eq!(task.description, "書生という人間");
    assert_eq!((task.priority, task.percent), (1, 40));
    assert_eq!(task.start.as_deref(), Some("2031-04-02"));
    assert_eq!(task.due.as_deref(), Some("2031-04-05 18:00"));
    assert_eq!(task.estimate.unwrap().total_ms(), 2 * 60 * 60 * 1000);
    assert_eq!(task.categories, ["b8nq3v"]);
    assert_eq!(task.urls, ["https://q7xk2m.example/t4hz9w"]);
    assert_eq!(task.assignee_ids, [person]);
    let sheet = see(&mut s, json!({"view":"task","id":id}));
    assert_eq!(sheet["title"], "名前はまだ無い。");
    assert_eq!(sheet["description"], "書生という人間");
}

#[test]
fn a_status_change_tells_what_happened_and_can_be_taken_back() {
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let done = act(&mut s, json!({"act":"status","id":id,"status":"completed"}));
    assert_eq!(done["notice"], "状態を「完了」にしました。");
    assert_eq!(done["undo"], true);
    assert_eq!(s.task(&id).unwrap().status, Status::Completed);
    assert_eq!(act(&mut s, json!({"act":"undo"}))["undone"], true);
    assert_eq!(s.task(&id).unwrap().status, Status::NeedsAction);
}

#[test]
fn a_list_shows_the_chosen_columns_and_opens_the_newest_comment() {
    let mut s = store();
    let task = s.add_task_in(None, "吾輩は猫である。").unwrap();
    let cells = |s: &mut Store| see(s, json!({"view":"list"}))["rows"][0]["cells"].clone();
    let first = ["status", "priority", "assignee", "due", "updated"];
    assert_eq!(texts(&cells(&mut s), "id"), first);
    act(
        &mut s,
        json!({"act":"comment","id":task.id,"body":"名前は\nまだ無い。"}),
    );
    let newest = s.comments(&task.id).unwrap()[0].id.clone();
    let shown = cells(&mut s);
    assert_eq!(shown[5]["id"], "comments");
    assert_eq!(shown[5]["text"], "1");
    assert_eq!(shown[5]["comment"], json!(newest));
    let list = see(&mut s, json!({"view":"list"}));
    let menu = list["columnMenus"]["due"].as_array().unwrap().clone();
    let pick = |name: &str| menu.iter().find(|row| row["name"] == name).unwrap().clone();
    assert_eq!(pick("期限")["checked"], true);
    assert_eq!(pick("昇順で並べ替え")["set"]["descending"], false);
    act(&mut s, pick("相対で表示")["act"].clone());
    act(&mut s, pick("この列を隠す")["act"].clone());
    act(&mut s, pick("最後のコメント")["act"].clone());
    let shown = cells(&mut s);
    assert_eq!(
        texts(&shown, "id"),
        [
            "status",
            "priority",
            "assignee",
            "updated",
            "last_comment",
            "comments"
        ]
    );
    assert_eq!(shown[4]["text"], "名前は まだ無い。");
    let list = see(&mut s, json!({"view":"list"}));
    let sort = list["filters"].as_array().unwrap().last().unwrap().clone();
    let rows = sort["menu"].as_array().unwrap();
    let columns = rows.iter().find(|row| row["name"] == "列").unwrap();
    let due = columns["menu"].as_array().unwrap().iter();
    let due = due.clone().find(|row| row["name"] == "期限").unwrap();
    assert_eq!(due["checked"], false);
    act(&mut s, due["act"].clone());
    let list = see(&mut s, json!({"view":"list"}));
    assert_eq!(list["rows"][0]["cells"][3]["id"], "due");
    let formats = list["columnMenus"]["due"].as_array().unwrap();
    let relative = formats.iter().find(|row| row["name"] == "相対で表示");
    assert_eq!(relative.unwrap()["checked"], true);
}

#[test]
fn links_in_a_message_are_carried_with_their_names() {
    let mut s = store();
    let space = s.create_workspace(None, "q7xk2m").unwrap();
    let task = s.add_task_in(Some(&space.id), "吾輩は猫である。").unwrap();
    let comment = act(
        &mut s,
        json!({"act":"comment","id":task.id,"body":"名前はまだ無い。"}),
    );
    let menu = see(
        &mut s,
        json!({"view":"menu","of":"workspace","id":space.id}),
    );
    let rows = menu["items"].as_array().unwrap();
    let carry = rows.iter().find(|row| row["name"] == "AI bot に添える");
    let link = carry.unwrap()["go"]["text"].as_str().unwrap();
    let comment = malakt_core::commentlink::url(comment["id"].as_str().unwrap());
    let text = format!("どこで生れたか {link} {comment}");
    let said = see(&mut s, json!({"view":"carried","text":text}));
    assert_eq!(
        texts(&said["about"], "title"),
        ["q7xk2m", "名前はまだ無い。"]
    );
    assert_eq!(texts(&said["about"], "url"), [link, &comment]);
    assert_eq!(said["rest"], "どこで生れたか");
}

#[test]
fn a_list_is_turned_upside_down_from_its_sort_menu() {
    let mut s = store();
    for title in ["b8nq3v", "c5drx9"] {
        s.add_task_in(None, title).unwrap();
    }
    let by_title = |down: bool| json!({"view":"list","sort":4,"descending":down});
    let up = see(&mut s, by_title(false));
    assert_eq!(texts(&up["rows"], "title"), ["b8nq3v", "c5drx9"]);
    let filters = up["filters"].as_array().unwrap();
    let menu = filters.iter().find(|f| f["id"] == "sort").unwrap()["menu"]
        .as_array()
        .unwrap();
    let last = menu.last().unwrap();
    assert_eq!(
        (&last["name"], &last["set"]),
        (&json!("降順"), &json!({"descending":true}))
    );
    let down = see(&mut s, by_title(true));
    assert_eq!(texts(&down["rows"], "title"), ["c5drx9", "b8nq3v"]);
}

#[test]
fn the_music_of_the_pomodoro_of_the_pc_is_chosen() {
    let mut s = store();
    act(
        &mut s,
        json!({"act":"put","kind":"focus","id":"","key":"work_media","value":"play"}),
    );
    let ask = json!({"action":"edit","kind":"focus"});
    let form = |s: &mut Store| {
        serde_json::from_value::<native::Action>(ask.clone())
            .unwrap()
            .run(s)
            .unwrap()
    };
    assert_eq!(form(&mut s)["values"].get("work_media"), None);
    let shown = native::as_desktop(|| form(&mut s));
    assert_eq!(shown["values"]["work_media"], "play");
}

#[test]
fn what_was_undone_is_done_again() {
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    act(&mut s, json!({"act":"priority","id":id,"value":5}));
    act(&mut s, json!({"act":"undo"}));
    assert_eq!(s.task(&id).unwrap().priority, 0);
    let done = act(&mut s, json!({"act":"redo"}));
    assert_eq!(done, json!({"redone":true,"notice":"やり直しました。"}));
    assert_eq!(s.task(&id).unwrap().priority, 5);
}

#[test]
fn a_comment_of_an_agent_offers_to_continue_its_run() {
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let run = malakt_core::AgentRun {
        cli: "claude".into(),
        id: "q7xk2m".into(),
        shell: String::new(),
        dir: "/t4hz9w".into(),
        inner: None,
    };
    let comment = NewComment {
        body: "名前はまだ無い。".into(),
        agent_run: Some(run.clone()),
        ..Default::default()
    };
    s.add_comment_with(&id, None, &comment).unwrap();
    let shown = see(&mut s, json!({"view":"task","id":id}));
    let said = shown["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|row| row.get("agent").or_else(|| row["comment"].get("agent")))
        .unwrap();
    assert_eq!(
        said,
        &json!({"name":"Claude Code","run":run,"command":null})
    );
}

#[test]
fn a_task_timed_by_its_pull_request_can_read_the_times_again() {
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let names = |s: &mut Store| -> Vec<String> {
        see(s, json!({"view":"menu","of":"task_basis","id":id}))["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["name"].as_str().map(str::to_owned))
            .collect()
    };
    let again = "PR の時刻を読み直す".to_owned();
    assert!(!names(&mut s).contains(&again));
    let basis = timing::Basis::new(timing::StartBasis::PrOpened, timing::EndBasis::PrMerged);
    let chosen = act(
        &mut s,
        json!({"act":"task_basis","id":id,"value":basis.code()}),
    );
    assert_eq!(chosen["readPr"], json!(id));
    assert_eq!(names(&mut s).last(), Some(&again));
}

#[test]
fn the_terminal_folder_of_a_workspace_of_the_pc_is_set_from_its_settings() {
    let mut s = store();
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().to_string_lossy().into_owned();
    let id = s.create_workspace(None, "q7xk2m").unwrap().id;
    let show = |s: &mut Store| native::as_desktop(|| see(s, json!({"view":"space","id":id})));
    let shown = show(&mut s);
    assert_eq!(
        (&shown["terminal"], &shown["folder"]),
        (&json!(true), &json!(""))
    );
    act(
        &mut s,
        json!({"act":"save_space","before":shown["before"],"id":id,"date":"","people":[],"links":[],"due":"none","days":"","fixed":"","time":"","priority":null,"labels":"","description":"","folder":folder}),
    );
    assert_eq!(show(&mut s)["folder"], json!(folder));
}

#[test]
fn linked_tasks_are_told_past_the_shown_rows() {
    let mut s = store();
    let here = s.create_workspace(None, "q7xk2m").unwrap().id;
    let other = s.create_workspace(None, "t4hz9w").unwrap().id;
    for title in ["b8nq3v", "c5drx9"] {
        s.add_task_in(Some(&here), title).unwrap();
    }
    let ask = json!({"view":"list","scope":here,"sort":4,"limit":1});
    let last = see(&mut s, ask.clone())["visible"][1].clone();
    act(&mut s, json!({"act":"link","id":last,"workspace":other}));
    let shown = see(&mut s, ask);
    assert_eq!(shown["rows"].as_array().unwrap().len(), 1);
    assert_ne!(shown["rows"][0]["id"], last);
    assert_eq!(shown["linked"], json!([last]));
}

#[test]
fn the_terminal_folder_is_kept_for_its_workspace_and_not_put_back_by_an_old_form() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("h2m9xw");
    let folders = ["w5c8hz", "n4rj9w"].map(|name| {
        let folder = dir.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        folder.to_string_lossy().into_owned()
    });
    let mut s = Store::open(&path).unwrap();
    let id = s.create_workspace(None, "q7xk2m").unwrap().id;
    let other = s.create_workspace(None, "t4hz9w").unwrap().id;
    let show =
        |s: &mut Store, id: &str| native::as_desktop(|| see(s, json!({"view":"space","id":id})));
    let save = |s: &mut Store, before: &Value, folder: Option<&str>| {
        act(
            s,
            json!({"act":"save_space","before":before,"id":id,"date":"","people":[],"links":[],"due":"none","days":"","fixed":"","time":"","priority":null,"labels":"","description":"","folder":folder}),
        )
    };
    let first = show(&mut s, &id);
    save(&mut s, &first["before"], Some(&folders[0]));
    drop(s);
    let mut s = Store::open(&path).unwrap();
    let old = show(&mut s, &id);
    assert_eq!(old["folder"], json!(folders[0]));
    assert_eq!(show(&mut s, &other)["folder"], json!(""));
    let mut elsewhere = Store::open(&path).unwrap();
    save(&mut elsewhere, &old["before"], Some(&folders[1]));
    save(&mut s, &old["before"], None);
    assert_eq!(show(&mut s, &id)["folder"], json!(folders[1]));
}

#[test]
fn comments_are_written_pinned_and_resolved_on_the_task() {
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let review = act(
        &mut s,
        json!({"act":"comment","id":id,"body":"書生という人間","review":true}),
    )["id"]
        .clone();
    let reply = act(
        &mut s,
        json!({"act":"comment","id":id,"body":"獰悪な種族","reply":review}),
    )["id"]
        .clone();
    act(&mut s, json!({"act":"pin_comment","id":review,"on":true}));
    act(
        &mut s,
        json!({"act":"edit_comment","id":reply,"text":"名前はまだ無い。"}),
    );
    let comments = s.comments(&id).unwrap();
    let of = |id: &Value| comments.iter().find(|c| json!(c.id) == *id).unwrap();
    assert!(of(&review).review && of(&review).pinned);
    assert_eq!(of(&reply).body, "名前はまだ無い。");
    assert_eq!(of(&reply).reply_to.as_deref(), review.as_str());
    let sheet = see(&mut s, json!({"view":"task","id":id}));
    assert_eq!(sheet["commentsText"], "（未解決のレビュー 1 件）");
    act(
        &mut s,
        json!({"act":"resolve_comment","id":review,"on":true}),
    );
    act(&mut s, json!({"act":"delete_comment","id":reply}));
    assert_eq!(s.comments(&id).unwrap().len(), 1);
    act(
        &mut s,
        json!({"act":"comment","id":id,"body":"ニャーニャー","status":"in_process"}),
    );
    assert_eq!(s.task(&id).unwrap().status, Status::InProcess);
}

#[test]
fn a_comment_that_names_a_bot_calls_it_with_or_without_a_change_of_the_status() {
    let mut s = store();
    let bot = s.create_ai_bot("m2c7yd", "").unwrap().id;
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let body = "@m2c7yd 名前はまだ無い。";
    for ask in [
        json!({"act":"comment","id":id,"body":body}),
        json!({"act":"comment","id":id,"body":body,"status":"completed"}),
        json!({"act":"status","id":id,"body":body,"status":"needs_action"}),
    ] {
        let said = act(&mut s, ask);
        assert_eq!(said["calls"], json!([bot]));
        let made = s.comment(said["id"].as_str().unwrap()).unwrap();
        assert_eq!((made.body.as_str(), made.task_id), (body, id.clone()));
    }
}

#[test]
fn a_task_moves_between_workspaces_and_shows_in_the_linked_one() {
    let mut s = store();
    let from = s.create_workspace(None, "q7xk2m").unwrap().id;
    let to = s.create_workspace(None, "t4hz9w").unwrap().id;
    let id = s.add_task_in(Some(&from), "吾輩は猫である。").unwrap().id;
    let moved = act(&mut s, json!({"act":"move","ids":[id],"workspace":to}));
    assert_eq!(moved["notice"], "1 件を「t4hz9w」に移しました。");
    let linkable = see(&mut s, json!({"view":"linkable","id":id}));
    assert_eq!(texts(&linkable["rows"], "name"), ["q7xk2m"]);
    act(&mut s, json!({"act":"link","id":id,"workspace":from}));
    let task = s.task(&id).unwrap();
    assert_eq!(task.workspace_id.as_deref(), Some(to.as_str()));
    assert_eq!(task.linked_workspace_ids, std::slice::from_ref(&from));
    let list = see(&mut s, json!({"view":"list","scope":from,"tab":"all"}));
    assert_eq!(texts(&list["rows"], "id"), std::slice::from_ref(&id));
    act(&mut s, json!({"act":"unlink","id":id,"workspace":from}));
    assert!(s.task(&id).unwrap().linked_workspace_ids.is_empty());
}

#[test]
fn several_tasks_change_and_leave_together() {
    let mut s = store();
    let ids = ["吾輩は猫である。", "名前はまだ無い。"].map(|t| s.add_task_in(None, t).unwrap().id);
    for to in [
        json!({"status":"in_process"}),
        json!({"priority":5}),
        json!({"due":"2031-04-05"}),
        json!({"labels":{"add":true,"text":"q7xk2m、t4hz9w"}}),
    ] {
        let changed = act(&mut s, json!({"act":"bulk","ids":ids,"to":to}));
        assert_eq!(changed["notice"], "2 件のタスクを変更しました。");
    }
    for id in &ids {
        let task = s.task(id).unwrap();
        assert_eq!((task.status, task.priority), (Status::InProcess, 5));
        assert_eq!(task.due.as_deref(), Some("2031-04-05"));
        assert_eq!(task.categories, ["q7xk2m", "t4hz9w"]);
    }
    let gone = act(&mut s, json!({"act":"delete_tasks","ids":ids}));
    assert_eq!(gone["notice"], "2 件のタスクを削除しました。");
    assert_eq!(act(&mut s, json!({"act":"undo"}))["undone"], true);
    assert_eq!(s.task(&ids[1]).unwrap().title, "名前はまだ無い。");
}

#[test]
fn a_task_keeps_its_own_alerts_repeat_role_and_subtasks() {
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let person = act(&mut s, json!({"act":"new_person","id":id}))["id"].clone();
    act(
        &mut s,
        json!({"act":"rename_person","id":person,"text":"q7xk2m"}),
    );
    act(
        &mut s,
        json!({"act":"role","id":id,"person":person,"role":"A"}),
    );
    act(&mut s, json!({"act":"share","id":id,"person":person}));
    act(
        &mut s,
        json!({"act":"alert","id":id,"timed":true,"value":30}),
    );
    act(
        &mut s,
        json!({"act":"repeat","id":id,"rule":{"unit":"week","every":1,"weekdays":[1],"time":"09:00","from":"2031-04-01"}}),
    );
    let below = act(
        &mut s,
        json!({"act":"subtask","id":id,"text":"名前はまだ無い。"}),
    )["id"]
        .clone();
    let person = person.as_str().unwrap();
    let task = s.task(&id).unwrap();
    assert_eq!(task.assignee_ids, [person]);
    assert!(task.is_done_by(person));
    assert!(task.roles_of(person).unwrap().contains(Role::A));
    assert!(s.people().unwrap().iter().any(|p| p.name == "q7xk2m"));
    assert!(s.task_alerts(&id).unwrap().timed.unwrap().contains(&30));
    assert_eq!(s.repeat(&id).unwrap().unwrap().rule.every, 1);
    let child = s.task(below.as_str().unwrap()).unwrap();
    assert_eq!(child.parent_id.as_deref(), Some(id.as_str()));
}

#[test]
fn a_note_becomes_an_artifact_named_after_its_first_line() {
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let made = act(
        &mut s,
        json!({"act":"new_artifact","task":id,"kind":"markdown","body":"# どこで生れたか\nとんと見当がつかぬ"}),
    );
    let list = see(&mut s, json!({"view":"artifacts"}));
    assert_eq!(list["rows"][0]["id"], made["id"]);
    assert_eq!(list["rows"][0]["title"], "どこで生れたか");
    assert_eq!(list["rows"][0]["icon"], "file-text");
    assert_eq!(
        texts(&list["kinds"], "id"),
        ["html", "markdown", "composed"]
    );
    let sheet = see(&mut s, json!({"view":"task","id":id}));
    assert_eq!(texts(&sheet["artifacts"], "title"), ["どこで生れたか"]);
    for (q, found) in [("生れた", 1), ("猫である", 1), ("q7xk2mvp", 0)] {
        let list = see(&mut s, json!({"view":"artifacts","q":q}));
        assert_eq!(list["rows"].as_array().map(Vec::len), Some(found), "{q}");
        assert_eq!(list["empty"], "");
    }
    act(&mut s, json!({"act":"delete_artifact","id":made["id"]}));
    let list = see(&mut s, json!({"view":"artifacts"}));
    assert_eq!(list["rows"], json!([]));
}

#[test]
fn workspaces_are_made_named_placed_and_given_defaults() {
    let mut s = store();
    let top = act(&mut s, json!({"act":"new_workspace","parent":null}))["id"].clone();
    let below = act(&mut s, json!({"act":"new_workspace","parent":top}))["id"].clone();
    act(
        &mut s,
        json!({"act":"rename_workspace","id":top,"text":"q7xk2m"}),
    );
    act(
        &mut s,
        json!({"act":"workspace_icon","id":top,"icon":"rocket","color":"blue"}),
    );
    act(
        &mut s,
        json!({"act":"place_workspace","id":below,"parent":null,"at":0}),
    );
    let before = see(&mut s, json!({"view":"space","id":top}))["before"].clone();
    act(
        &mut s,
        json!({"act":"save_space","before":before,"id":top,"date":"2031-04-10","people":[],"links":[],"due":"relative","days":"-3","fixed":"","time":"18:00","priority":1,"labels":"t4hz9w、b8nq3v","description":"書生という人間"}),
    );
    let id = top.as_str().unwrap();
    let space = s.workspace(id).unwrap();
    assert_eq!(space.name, "q7xk2m");
    assert_eq!(
        (space.icon.as_deref(), space.color.as_deref()),
        (Some("rocket"), Some("blue"))
    );
    assert_eq!(
        s.workspace(below.as_str().unwrap()).unwrap().parent_id,
        None
    );
    let shown = see(&mut s, json!({"view":"space","id":id}));
    assert_eq!(shown["due"]["kind"], "relative");
    assert_eq!(shown["due"]["days"], "-3");
    assert_eq!(shown["labels"], "t4hz9w、b8nq3v");
    let made = act(
        &mut s,
        json!({"act":"add_task","scope":id,"title":"吾輩は猫である。"}),
    );
    let task = s.task(made["id"].as_str().unwrap()).unwrap();
    assert_eq!(task.due.as_deref(), Some("2031-04-07 18:00"));
    assert_eq!(task.categories, ["b8nq3v", "t4hz9w"]);
    act(&mut s, json!({"act":"delete_workspace","id":below}));
    assert!(s.workspace(below.as_str().unwrap()).is_err());
}

#[test]
fn saving_the_workspace_settings_keeps_what_was_changed_elsewhere_while_they_were_open() {
    let mut s = store();
    let id = s.create_workspace(None, "q7xk2m").unwrap().id;
    let shown = see(&mut s, json!({"view":"space","id":id}));
    s.set_workspace_date(&id, Some("2031-04-10")).unwrap();
    s.set_task_defaults(&malakt_core::TaskDefaults {
        workspace_id: id.clone(),
        priority: Some(2),
        description: "書生という人間".into(),
        ..Default::default()
    })
    .unwrap();
    act(
        &mut s,
        json!({"act":"save_space","before":shown["before"],"id":id,"date":"","people":[],"links":[],"due":"none","days":"","fixed":"","time":"","priority":null,"labels":"t4hz9w","description":""}),
    );
    let saved = s.task_defaults(&id).unwrap();
    assert_eq!(
        s.workspace(&id).unwrap().date.as_deref(),
        Some("2031-04-10")
    );
    assert_eq!(saved.priority, Some(2));
    assert_eq!(saved.description, "書生という人間");
    assert_eq!(saved.categories, ["t4hz9w"]);
}

#[test]
fn a_new_bot_can_be_named_colored_and_made_the_main_one() {
    let mut s = store();
    let first = s.main_ai_bot().unwrap().id;
    let id = act(&mut s, json!({"act":"new_bot"}))["id"].clone();
    act(&mut s, json!({"act":"rename_bot","id":id,"text":"q7xk2m"}));
    act(
        &mut s,
        json!({"act":"bot_icon","id":id,"icon":"cat","color":"green"}),
    );
    act(
        &mut s,
        json!({"act":"put","kind":"bot","id":id,"key":"background","value":"fade:#112233,#abcdef"}),
    );
    act(&mut s, json!({"act":"main_bot","id":id}));
    let bots = see(&mut s, json!({"view":"bots"}));
    let row = bots["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap();
    assert_eq!(
        (&row["name"], &row["icon"]),
        (&json!("q7xk2m"), &json!("cat"))
    );
    assert_eq!(row["main"], true);
    let page = see(&mut s, json!({"view":"bot","id":id}));
    let on = page["backdrops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|look| look["on"] == true)
        .unwrap();
    assert_eq!(on["look"]["layers"][0]["colors"][0], "#112233");
    act(&mut s, json!({"act":"main_bot","id":first}));
    act(&mut s, json!({"act":"delete_bot","id":id}));
    assert!(s.ai_bots().unwrap().iter().all(|bot| json!(bot.id) != id));
}

fn picked(name: &str, folder: &str, text: &[u8]) -> Value {
    use base64::prelude::{Engine, BASE64_STANDARD};
    json!({"name":name,"folder":folder,"data":BASE64_STANDARD.encode(text)})
}

#[test]
fn chosen_files_become_skills_named_as_on_the_desktop() {
    let mut s = store();
    let files = [
        picked("SKILL.md", "q7xk2mvp", "吾輩は猫である。".as_bytes()),
        picked("t4hz9wqm.md", "", "名前はまだ無い。".as_bytes()),
    ];
    act(
        &mut s,
        json!({"act":"import_rules","workspace":null,"files":files}),
    );
    let names: Vec<String> = s
        .ai_skills(None)
        .unwrap()
        .into_iter()
        .map(|one| one.name)
        .collect();
    assert!(names.contains(&"q7xk2mvp".to_owned()));
    assert!(names.contains(&"t4hz9wqm".to_owned()));
}

#[test]
fn a_file_chosen_for_a_workspace_becomes_its_skill() {
    let mut s = store();
    let space = act(&mut s, json!({"act":"new_workspace"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let before = s.ai_skills(None).unwrap().len();
    let files = [picked("q7xk2mvp.md", "", "吾輩は猫である。".as_bytes())];
    act(
        &mut s,
        json!({"act":"import_rules","workspace":space,"files":files}),
    );
    let names: Vec<String> = s
        .ai_skills(Some(&space))
        .unwrap()
        .into_iter()
        .map(|one| one.name)
        .collect();
    assert_eq!(names, ["q7xk2mvp"]);
    assert_eq!(s.ai_skills(None).unwrap().len(), before);
}

#[test]
fn a_skill_is_turned_on_or_off() {
    let mut s = store();
    let id = act(&mut s, json!({"act":"make","kind":"rule","workspace":null}))["id"].clone();
    let state = |s: &mut Store| {
        see(s, json!({"view":"auto","kind":"rule","workspace":null}))["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()["state"]
            .clone()
    };
    let choices = |state: &Value| -> Vec<Value> {
        let rows = state["menu"].as_array().unwrap();
        rows.iter().map(|row| row["name"].clone()).collect()
    };
    let shown = state(&mut s);
    assert_eq!(shown["text"], "有効");
    assert_eq!(choices(&shown), ["有効", "無効"]);
    act(&mut s, shown["menu"][1]["act"].clone());
    assert_eq!(state(&mut s)["text"], "無効");
}

#[test]
fn a_skill_in_a_folder_is_shown_as_it_is_and_only_turned_on_or_off() {
    use malakt_core::folders::{read, Home};
    let home = tempfile::tempdir().unwrap();
    let dir = [".claude", "skills", "q7xk2m"]
        .iter()
        .fold(home.path().to_owned(), |at, part| at.join(part));
    std::fs::create_dir_all(&dir).unwrap();
    let text = "---\nname: q7xk2m\ndescription: 名前はまだ無い。\n---\n吾輩は猫である。";
    std::fs::write(dir.join("SKILL.md"), text).unwrap();
    let mut s = store();
    s.put_folder_skills(read(&[Home::at(home.path())]));
    let row = |s: &mut Store| {
        let shown = see(s, json!({"view":"auto","kind":"rule","workspace":null}));
        shown["rows"].as_array().unwrap().last().unwrap().clone()
    };
    let shown = row(&mut s);
    assert_eq!(
        (&shown["name"], &shown["fixed"]),
        (&json!("q7xk2m"), &json!(true))
    );
    assert_eq!(texts(&shown["fields"], "look"), ["words", "words", "words"]);
    assert_eq!(
        texts(&shown["fields"], "value"),
        [
            &dir.display().to_string(),
            "名前はまだ無い。",
            "吾輩は猫である。"
        ]
    );
    assert_eq!(shown["state"]["text"], "有効");
    act(&mut s, shown["state"]["menu"][1]["act"].clone());
    assert_eq!(row(&mut s)["state"]["text"], "無効");
    let place = s.create_workspace(None, "h3nd8wzr").unwrap().id;
    let own = see(
        &mut s,
        json!({"view":"auto","kind":"rule","workspace":place}),
    );
    assert_eq!(own["rows"], json!([]));
}

#[test]
fn rules_routines_schedules_and_caught_notices_are_edited_in_their_lists() {
    let mut s = store();
    for (kind, key, value) in [
        ("rule", "description", "名前はまだ無い。"),
        ("rule", "body", "吾輩は猫である。"),
        ("routine", "prompt", "名前はまだ無い。"),
        ("schedule", "description", "書生という人間"),
        ("catch", "prompt", "獰悪な種族"),
    ] {
        let id = act(&mut s, json!({"act":"make","kind":kind,"workspace":null}))["id"].clone();
        for (key, value) in [
            ("name", json!("q7xk2m")),
            (key, json!(value)),
            ("enabled", json!(false)),
        ] {
            act(
                &mut s,
                json!({"act":"put","kind":kind,"id":id,"key":key,"value":value}),
            );
        }
        let find = |s: &mut Store| {
            see(s, json!({"view":"auto","kind":kind,"workspace":null}))["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == id)
                .cloned()
        };
        let row = find(&mut s).unwrap();
        assert_eq!(
            (&row["name"], &row["enabled"]),
            (&json!("q7xk2m"), &json!(false))
        );
        assert!(row["fields"].to_string().contains(value), "{kind}");
        act(&mut s, json!({"act":"drop","kind":kind,"id":id}));
        assert!(find(&mut s).is_none(), "{kind}");
    }
}

#[test]
fn a_ticket_for_a_task_can_be_issued_and_taken_back() {
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let person = s.people().unwrap()[0].id.clone();
    let made = act(
        &mut s,
        json!({"act":"issue_ticket","id":id,"person":person}),
    );
    assert!(!made["secret"].as_str().unwrap().is_empty());
    let tickets = see(&mut s, json!({"view":"tickets","id":id}));
    assert_eq!(tickets["active"], 1);
    let back = act(&mut s, json!({"act":"revoke_tickets","id":id}));
    assert_eq!(back["notice"], "1 枚の完了チケットを取り消しました。");
    assert_eq!(see(&mut s, json!({"view":"tickets","id":id}))["active"], 0);
}

#[test]
fn exported_tasks_come_back_in_another_profile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2m.zip");
    let mut s = Store::open(dir.path().join("t4hz9w")).unwrap();
    s.ensure_self().unwrap();
    s.add_task_in(None, "吾輩は猫である。").unwrap();
    let out = act(&mut s, json!({"act":"export","path":path}));
    assert_eq!(out["notice"], "1 件のタスクを書き出しました。");
    let mut other = Store::open(dir.path().join("b8nq3v")).unwrap();
    other.ensure_self().unwrap();
    let back = act(&mut other, json!({"act":"import","scope":"","path":path}));
    assert_eq!(back["notice"], "1 件のタスクを取り込みました。");
    let list = see(&mut other, json!({"view":"list","scope":"","tab":"all"}));
    assert_eq!(texts(&list["rows"], "title"), ["吾輩は猫である。"]);
}

#[test]
fn a_chat_tells_the_time_row_of_the_next_message_before_it_is_sent() {
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let blank = see(&mut s, json!({"view":"talk","bot":bot}));
    assert!(blank["stamp"].as_str().unwrap().starts_with("今日 "));
    let id = malakt_core::model::new_id();
    let mut stamp = |at: i64| {
        let chat = json!({"id":id,"bot":bot,"turns":[],"items":[{"k":"user","t":"吾輩は猫である。","at":at}]});
        s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
            .unwrap();
        see(&mut s, json!({"view":"talk","bot":bot,"id":id}))["stamp"].clone()
    };
    assert!(stamp(1).as_str().unwrap().starts_with("今日 "));
    assert_eq!(stamp(malakt_core::now_ms()), "");
}

#[test]
fn a_run_of_tools_is_one_row_between_the_messages() {
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let id = malakt_core::model::new_id();
    let chat = json!({"id":id,"bot":bot,"turns":[],"items":[
        {"k":"user","t":"吾輩は猫である。","at":1},
        {"k":"tool","t":"q7xk2m","s":"done","at":2},
        {"k":"tool","t":"t4hz9w","s":"done","at":3},
        {"k":"assistant","t":"名前はまだ無い。","at":4,"model":"b8nq3v"}
    ]});
    s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
        .unwrap();
    let talk = see(&mut s, json!({"view":"talk","bot":bot,"id":id}));
    assert_eq!(texts(&talk["rows"], "kind"), ["time", "me", "tools", "bot"]);
    assert_eq!(talk["rows"][2]["text"], "ツール 2 件");
    assert_eq!(
        texts(&talk["rows"][2]["rows"], "text"),
        ["q7xk2m", "t4hz9w"]
    );
    assert_eq!(talk["rows"][3]["model"], "b8nq3v");
}

#[test]
fn a_bot_draws_its_bubbles_in_the_chosen_colors() {
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let patch = malakt_core::bots::BotPatch {
        bubbles: Some(Some("bot:#123456,#ffffff me:#eef1fe,#334455".into())),
        ..Default::default()
    };
    s.update_ai_bot(&bot, &patch).unwrap();
    let talk = see(&mut s, json!({"view":"talk","bot":bot}));
    for side in ["light", "dark"] {
        let bubbles = &talk["bubbles"][side];
        assert_eq!(bubbles["bot"]["fill"], "#123456ff");
        assert_eq!(bubbles["bot"]["text"], "#ffffff");
        assert_eq!(bubbles["me"]["fill"], "#eef1feff");
        assert_eq!(bubbles["me"]["text"], "#334455");
    }
}

#[test]
fn written_text_becomes_headings_lists_and_code() {
    let mut s = store();
    let prose = see(
        &mut s,
        json!({"view":"prose","text":"# どこで\n- **生れたか** `q7xk2m`"}),
    );
    let blocks = &prose["blocks"];
    assert_eq!(texts(blocks, "k"), ["heading", "list"]);
    let spans = &blocks[1]["items"][0]["blocks"][0]["spans"];
    assert_eq!(spans[0], json!({"t":"生れたか","b":true}));
    assert_eq!(spans[2], json!({"t":"q7xk2m","c":true}));
}

#[test]
fn typed_times_and_dates_are_read_while_they_are_typed() {
    let mut s = store();
    let estimate = see(&mut s, json!({"view":"estimate","text":"1h"}));
    assert_eq!(estimate["hint"]["text"], "1時間");
    assert_eq!(estimate["readable"], true);
    let days = see(
        &mut s,
        json!({"view":"days","value":"2031-04-05","field":"due"}),
    );
    assert_eq!(
        (&days["before"], &days["after"]),
        (&json!("2031-03"), &json!("2031-05"))
    );
    let on: Vec<_> = days["days"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|day| day["on"] == true)
        .map(|day| day["value"].clone())
        .collect();
    assert_eq!(on, ["2031-04-05"]);
    let year = &malakt_core::view::now()[..4];
    let dated = see(&mut s, json!({"view":"dated","text":"yyyy"}));
    assert_eq!(
        (&dated["text"], &dated["fault"]),
        (&json!(year), &Value::Null)
    );
}

#[test]
fn history_shows_what_was_changed_before_and_after() {
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    act(&mut s, json!({"act":"priority","id":id,"value":1}));
    let history = see(&mut s, json!({"view":"history","id":id}));
    let last = &history["rows"][0];
    assert_eq!(last["name"], "更新");
    assert_eq!(last["who"]["name"], "自分");
    assert_eq!(last["fields"][0]["name"], "優先度");
    assert_eq!(last["fields"][0]["blocks"][0]["parts"][0]["text"], "高");
}

#[test]
fn settings_show_the_desktop_pages_and_keep_what_is_chosen() {
    let mut s = store();
    let all = see(&mut s, json!({"view":"settings"}));
    let catalog = crate::settings_catalog();
    assert_eq!(texts(&all["pages"], "name"), texts(&catalog, "name"));
    let row = |s: &mut Store, id: &str| {
        see(s, json!({"view":"settings"}))["pages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|page| page["sections"].as_array().unwrap())
            .flat_map(|section| section["rows"].as_array().unwrap())
            .find(|row| row["id"] == id)
            .cloned()
            .unwrap()
    };
    for (id, value) in [
        ("TextZoom", "125"),
        ("DueFormat", "relative"),
        ("Download2", "yyyy/mm"),
    ] {
        let key = row(&mut s, id)["field"].clone();
        act(
            &mut s,
            json!({"act":"put","kind":"settings","key":key,"value":value}),
        );
        assert_eq!(row(&mut s, id)["value"], value, "{id}");
    }
    assert_eq!(row(&mut s, "TextZoom")["changed"], true);
    let now = malakt_core::view::now();
    let base = see(&mut s, json!({"view":"base"}));
    assert_eq!(
        base["jobs"]["folder"],
        json!(format!("{}/{}", &now[..4], &now[5..7]))
    );
    let found = see(&mut s, json!({"view":"settings","q":"テーマ"}));
    assert_eq!(found["pages"][0]["sections"][0]["rows"][0]["id"], "Themes");
    let found = see(&mut s, json!({"view":"settings","q":"フォールバック"}));
    let fonts = &found["pages"][0]["sections"][0]["rows"];
    assert_eq!(texts(fonts, "id"), ["Font", "MonoFont"]);
    act(&mut s, json!({"act":"theme","value":"dark"}));
    assert_eq!(s.setting("theme").unwrap().as_deref(), Some("dark"));
}

#[test]
fn the_message_time_chosen_stays_after_reopening_and_after_a_save_from_an_older_screen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2mvp");
    let open = || Store::open(&path).unwrap();
    let chosen = |s: &mut Store| {
        let told = see(s, json!({"view":"settings","q":"発言の時間"}));
        let rows = told["pages"][0]["sections"][0]["rows"].as_array().unwrap();
        let row = rows.iter().find(|row| row["id"] == "ChatTime").unwrap();
        row["value"].clone()
    };
    let put = |s: &mut Store, key: &str, value: &str| {
        act(
            s,
            json!({"act":"put","kind":"settings","key":key,"value":value}),
        );
    };
    let kept = |s: &Store| s.setting(malakt_core::settings::CHAT_TIME).unwrap();
    let mut older = open();
    assert_eq!(chosen(&mut older), "relative");
    put(&mut older, "TextZoom", "125");
    assert_eq!(kept(&older), None);
    let mut other = open();
    put(&mut other, "ChatTime", "absolute");
    put(&mut older, "TextZoom", "110");
    assert_eq!(kept(&older).as_deref(), Some("absolute"));
    drop((older, other));
    assert_eq!(chosen(&mut open()), "absolute");
}

#[test]
fn the_arrangement_of_the_settings_is_kept() {
    let mut s = store();
    let chosen = |s: &mut Store| {
        let told = see(s, json!({"view":"settings","q":"設定の並べ方"}));
        told["pages"][0]["sections"][0]["rows"][0]["value"].clone()
    };
    for (value, kept) in [("fold", Some("fold")), ("columns", None)] {
        act(
            &mut s,
            json!({"act":"put","kind":"settings","key":"SettingsArrange","value":value}),
        );
        assert_eq!(chosen(&mut s), value);
        assert_eq!(s.setting("settings.arrange").unwrap().as_deref(), kept);
    }
}

#[test]
fn the_order_of_fonts_is_kept_and_drawn() {
    let mut s = store();
    let put = |s: &mut Store, id: &str, value: &str| {
        act(
            s,
            json!({"act":"put","kind":"settings","key":id,"value":value}),
        );
    };
    let row = |s: &mut Store, id: &str| {
        let told = see(s, json!({"view":"settings","q":"フォールバック"}));
        let rows = told["pages"][0]["sections"][0]["rows"].as_array().unwrap();
        rows.iter().find(|row| row["id"] == id).unwrap().clone()
    };
    for (id, key) in [("Font", "fonts"), ("MonoFont", "monos")] {
        let stock = row(&mut s, id)["stock"].as_str().unwrap().to_owned();
        assert_eq!(row(&mut s, id)["fonts"], json!([stock]));
        assert_eq!(see(&mut s, json!({"view":"look"}))[key], json!([]));
        let order = json!(["r7qk2m", stock, "v8nx4t"]);
        put(&mut s, id, &order.to_string());
        let shown = row(&mut s, id);
        assert_eq!((&shown["fonts"], &shown["changed"]), (&order, &json!(true)));
        assert_eq!(shown["text"], format!("r7qk2m, {stock}, v8nx4t"));
        assert_eq!(see(&mut s, json!({"view":"look"}))[key], order);
        put(&mut s, id, "");
        let shown = row(&mut s, id);
        assert_eq!(
            (&shown["fonts"], &shown["changed"]),
            (&json!([stock]), &json!(false))
        );
    }
}

#[test]
fn the_app_icon_and_the_people_left_out_of_done_notices_are_kept() {
    let mut s = store();
    let person = s.create_person("q7xk2m", false).unwrap().id;
    let space = s.create_workspace(None, "t4hz9w").unwrap().id;
    act(
        &mut s,
        json!({"act":"app_icon","icon":"cat","color":"teal"}),
    );
    act(&mut s, json!({"act":"except_person","id":person}));
    act(&mut s, json!({"act":"except_workspace","id":space}));
    let look = see(&mut s, json!({"view":"look"}));
    assert_eq!(look["appIcon"], "cat");
    assert_eq!(look["homeIcon"], Value::Null);
    act(
        &mut s,
        json!({"act":"app_icon","icon":"list-todo","color":"teal"}),
    );
    let look = see(&mut s, json!({"view":"look"}));
    assert_eq!(look["homeIcon"], "home_list_todo_teal");
    act(&mut s, json!({"act":"app_icon","icon":"star","color":null}));
    let look = see(&mut s, json!({"view":"look"}));
    assert_eq!(look["homeIcon"], "home_star_standard");
    let glyphs = see(&mut s, json!({"view":"glyphs","q":"","limit":320}));
    assert_eq!(glyphs["home"].as_array().unwrap().len(), 48);
    let notices = s.done_notices().unwrap();
    assert_eq!(notices.muted_people, std::slice::from_ref(&person));
    assert_eq!(notices.muted_workspaces, [space]);
    act(&mut s, json!({"act":"except_person","id":person}));
    assert!(s.done_notices().unwrap().muted_people.is_empty());
}

#[test]
fn an_answered_proposal_shows_what_was_done_or_refused() {
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let id = malakt_core::model::new_id();
    let chat = json!({"id":id,"bot":bot,"turns":[],"items":[
        {"k":"user","t":"吾輩は猫である。","at":1},
        {"k":"assistant","t":"名前はまだ無い。\n変更案を実行しました","said":"名前はまだ無い。","did":["q7xk2m"],"at":2},
        {"k":"user","t":"t4hz9w","said":"続ける","at":3},
        {"k":"assistant","t":"書生という人間\n変更案を取り消しました","said":"書生という人間","did":[],"at":4}
    ]});
    s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
        .unwrap();
    let talk = see(&mut s, json!({"view":"talk","bot":bot,"id":id}));
    let rows = &talk["rows"];
    assert_eq!(
        texts(rows, "kind"),
        ["time", "me", "bot", "tools", "note", "bot", "note"]
    );
    assert_eq!(rows[2]["text"], "名前はまだ無い。");
    assert_eq!(texts(&rows[3]["rows"], "text"), ["q7xk2m"]);
    assert_eq!(rows[4]["text"], "続ける");
    assert_eq!(rows[6]["text"], "拒否しました");
}

#[test]
fn an_answer_of_only_tools_is_the_tools_row_without_an_empty_bubble() {
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let id = malakt_core::model::new_id();
    let chat = json!({"id":id,"bot":bot,"turns":[],"items":[
        {"k":"user","t":"吾輩は猫である。","at":1},
        {"k":"assistant","t":"\n変更案を実行しました","said":"","did":["q7xk2m","t4hz9w"],"at":2},
        {"k":"user","t":"b8nq3v","said":"続ける","at":3},
        {"k":"assistant","t":"名前はまだ無い。","at":4}
    ]});
    s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
        .unwrap();
    let talk = see(&mut s, json!({"view":"talk","bot":bot,"id":id}));
    let rows = &talk["rows"];
    assert_eq!(texts(rows, "kind"), ["time", "me", "tools", "note", "bot"]);
    assert_eq!(rows[2]["text"], "ツール 2 件");
    assert_eq!(rows[4]["text"], "名前はまだ無い。");
}

#[test]
fn reactions_of_the_bot_and_the_user_are_under_what_was_said() {
    let mut s = store();
    let bot = s.create_ai_bot("q7xk2m", "").unwrap().id;
    let id = malakt_core::model::new_id();
    let chat = json!({"id":id,"bot":bot,"turns":[],"items":[
        {"k":"user","t":"吾輩は猫である。","r":[{"e":"👍","bot":true}]},
        {"k":"assistant","t":"名前はまだ無い。",
            "r":[{"e":"❤️","bot":false},{"e":"🎉","bot":false},{"e":"❤️","bot":true}]},
        {"k":"user","t":"t4hz9w"}
    ]});
    s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
        .unwrap();
    let rows = see(&mut s, json!({"view":"talk","bot":bot,"id":id}))["rows"].clone();
    assert_eq!(
        rows[0]["reactions"],
        json!([{"emoji":"👍","mine":false,"both":false,"who":"q7xk2m"}])
    );
    assert_eq!(
        rows[1]["reactions"],
        json!([
            {"emoji":"❤️","mine":true,"both":true,"who":"あなたと q7xk2m"},
            {"emoji":"🎉","mine":true,"both":false,"who":"あなた"}
        ])
    );
    assert_eq!(rows[2]["reactions"], json!([]));
}

#[test]
fn the_list_of_reactions_is_grouped_and_found_by_name() {
    let mut s = store();
    let all = see(&mut s, json!({"view":"reactions"}));
    assert_eq!(all["groups"][0]["name"], "よく使う");
    assert_eq!(all["groups"][0]["rows"][0], "👍");
    let found = see(&mut s, json!({"view":"reactions","q":"thumbs up"}));
    assert_eq!(found["groups"], json!([{"name":"","rows":["👍"]}]));
}

fn desktop_chat(s: &mut Store, items: Value) -> Value {
    let bot = s.main_ai_bot().unwrap().id;
    let id = malakt_core::model::new_id();
    let chat = json!({"id":id,"bot":bot,"turns":[],"items":items});
    s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
        .unwrap();
    see(s, json!({"view":"talk","bot":bot,"id":id}))["rows"].clone()
}

#[test]
fn everything_a_desktop_chat_holds_has_a_row() {
    let mut s = store();
    let task = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let space = s.create_workspace(None, "w4n9zt").unwrap().id;
    let run = json!({"cli":"claude","id":"fj48a6","shell":"","dir":""});
    let rows = desktop_chat(
        &mut s,
        json!([
            {"k":"refs","refs":[
                {"kind":"task","id":task,"name":"q7xk2m"},
                {"kind":"workspace","id":space,"name":"w4n9zt"},
                {"kind":"task","id":"m5zg7q","name":"k92cvb"}
            ]},
            {"k":"files","f":[
                {"name":"t4hz9w.png","path":"","image":true},
                {"name":"b8nq3v.txt","path":"","image":false}
            ]},
            {"k":"user","t":"吾輩は猫である。","from":"p3v8rk","ed":true},
            {"k":"tool","t":"q3w8rn","s":"done","d":null,"span":[1000,3000]},
            {"k":"tool","t":"c5drx9","s":"failed","d":"h8mk45","span":[3000,66000]},
            {"k":"tool","t":"z4w9tn","s":"denied","d":null},
            {"k":"agent","run":run},
            {"k":"talk","run":run,"p":"どこで生れたか","r":"とんと見当がつかぬ"},
            {"k":"agents","id":"u3tq94","jobs":[
                {"t":"xf84kn","task":task,"s":"done","d":null,"span":[0,5000]},
                {"t":"b2m6tc","task":"m5zg7q","s":"failed","d":"y9fz3w","span":[null,null]}
            ]},
            {"k":"thread","chat":"gz5shq","t":"9afhv7","reply":"薄暗いじめじめした所で","e":null,"ms":4000},
            {"k":"thread","chat":"gz5shq","t":"r26bg9","reply":"","e":"n4vk7s","ms":0},
            {"k":"notice","t":"f4tm8y"},
            {"k":"error","t":"mv83bz"}
        ]),
    );
    assert_eq!(
        texts(&rows, "kind"),
        [
            "refs", "files", "me", "tools", "agent", "talk", "agents", "thread", "thread", "note",
            "error"
        ]
    );
    let refs = &rows[0]["rows"];
    assert_eq!(texts(refs, "name"), ["q7xk2m", "w4n9zt", "k92cvb"]);
    assert_eq!(refs[0]["go"], json!({"go":"task","id":task}));
    assert_eq!(refs[1]["go"], json!({"go":"list","scope":space}));
    assert_eq!(refs[2]["gone"], "タスク「k92cvb」は削除されています");
    assert_eq!(texts(&rows[1]["rows"], "icon"), ["file-image", "file-text"]);
    assert_eq!(rows[1]["rows"][0]["image"], true);
    assert_eq!(
        (&rows[2]["from"], &rows[2]["edited"]),
        (&json!("p3v8rk"), &json!(true))
    );
    assert_eq!(rows[3]["text"], "ツール 3 件");
    assert_eq!(rows[3]["time"], "1分5秒");
    assert_eq!(rows[3]["failed"], true);
    assert_eq!(
        rows[3]["rows"],
        json!([
            {"text":"q3w8rn","state":"done","detail":null},
            {"text":"c5drx9","state":"failed","detail":"h8mk45"},
            {"text":"z4w9tn","state":"denied","detail":"拒否しました"}
        ])
    );
    assert_eq!(rows[4]["name"], "Claude Code");
    assert_eq!(rows[4]["run"]["id"], "fj48a6");
    assert_eq!(rows[5]["title"], "Claude Code の返事");
    assert_eq!(rows[5]["asked"], "どこで生れたか");
    assert_eq!(rows[5]["text"], "とんと見当がつかぬ");
    assert_eq!(rows[6]["text"], "エージェント 2 / 2");
    assert_eq!(rows[6]["note"], "失敗 1");
    assert_eq!(texts(&rows[6]["rows"], "state"), ["done", "failed"]);
    assert_eq!(rows[6]["rows"][0]["time"], "5秒");
    assert_eq!(rows[6]["rows"][1]["detail"], "y9fz3w");
    assert_eq!(rows[7]["title"], "並列: 9afhv7");
    assert_eq!(rows[7]["time"], "4秒");
    assert_eq!(rows[8]["text"], "n4vk7s");
    assert_eq!(rows[8]["failed"], true);
    assert_eq!(rows[9]["text"], "f4tm8y");
    assert_eq!(rows[10]["text"], "mv83bz");
}

#[test]
fn the_last_choices_of_the_bot_can_be_picked_until_they_are_answered() {
    let mut s = store();
    let rows = desktop_chat(
        &mut s,
        json!([
            {"k":"assistant","t":"吾輩は猫である。"},
            {"k":"choices","c":["y64ncr","rsv9ct"]},
            {"k":"user","t":"rsv9ct"},
            {"k":"assistant","t":"名前はまだ無い。"},
            {"k":"choices","c":["q7xk2m","t4hz9w"]}
        ]),
    );
    assert_eq!(
        texts(&rows, "kind"),
        ["bot", "choices", "me", "bot", "choices"]
    );
    assert_eq!(rows[1]["open"], false);
    assert_eq!(
        rows[1]["options"],
        json!([{"text":"y64ncr","on":false},{"text":"rsv9ct","on":true}])
    );
    assert_eq!(rows[4]["open"], true);
    assert_eq!(texts(&rows[4]["options"], "text"), ["q7xk2m", "t4hz9w"]);
}

#[test]
fn a_sweep_tells_once_about_the_task_whose_time_has_come() {
    use malakt_core::view;
    let mut s = store();
    let now = view::now();
    let later = view::add_days(malakt_core::date_of(&now), 3);
    for (title, due) in [("q7xk2m", now), ("t4hz9w", later)] {
        let draft = TaskDraft {
            due: Some(due),
            ..TaskDraft::titled(title)
        };
        s.create_task(None, &draft).unwrap();
    }
    for _ in 0..2 {
        act(&mut s, json!({"act":"sweep"}));
        let notices = see(&mut s, json!({"view":"notices"}));
        let texts = texts(&notices["rows"], "text");
        assert_eq!(texts.len(), 1, "{texts:?}");
        assert!(texts[0].contains("q7xk2m"), "{texts:?}");
    }
}

#[test]
fn a_notice_older_than_the_list_is_found_by_its_id() {
    let mut s = store();
    let mut told = Vec::new();
    for n in 0..201 {
        let text = format!("t4hz9w{n}");
        s.add_bot_check_in_notice(&text, "", "w9tz4bnc", &text)
            .unwrap();
        told.extend(s.take_notices().unwrap());
    }
    let listed = see(&mut s, json!({"view":"notices"}));
    let ids = texts(&listed["rows"], "id");
    let older = told.iter().find(|n| !ids.contains(&n.id)).unwrap();
    let shown = see(&mut s, json!({"view":"notices","id":older.id}));
    assert_eq!(texts(&shown["rows"], "id"), [older.id.as_str()]);
    assert_eq!(shown["rows"][0]["text"], older.headline());
    assert!(shown["rows"][0]["go"].is_object());
}

#[test]
fn reading_the_reports_leaves_a_due_notice_unread() {
    let mut s = store();
    let draft = TaskDraft {
        due: Some(malakt_core::view::now()),
        ..TaskDraft::titled("q7xk2m")
    };
    s.create_task(None, &draft).unwrap();
    act(&mut s, json!({"act":"sweep"}));
    s.add_bot_check_in_notice("t4hz9w", "", "w9tz4bnc", "h5pk7qse")
        .unwrap();
    let shown = see(&mut s, json!({"view":"notices"}));
    assert_eq!(shown["reports"], true);
    assert_eq!(shown["unread"], 2);
    act(&mut s, json!({"act":"read_reports"}));
    let shown = see(&mut s, json!({"view":"notices"}));
    assert_eq!(shown["reports"], false);
    assert_eq!(shown["unread"], 1);
    let rows = shown["rows"].as_array().unwrap();
    let unread: Vec<&Value> = rows.iter().filter(|n| n["unread"] == true).collect();
    assert_eq!(unread.len(), 1);
    assert!(unread[0]["text"].as_str().unwrap().contains("q7xk2m"));
}

#[test]
fn both_phones_read_every_notice_when_the_notices_open() {
    let android =
        include_str!("../../../mobile/android/src/main/kotlin/app/malakt/mobile/Pickers.kt");
    let ios = include_str!("../../../mobile/ios/Pickers.swift");
    assert!(android.contains(r#"if (notices.optInt("unread") > 0) m.act("read_notices")"#));
    assert!(ios.contains(r#"if shown.int("unread") > 0 { m.act("read_notices") }"#));
}

#[test]
fn a_comment_on_the_drawn_words_is_a_thread_on_that_part_of_the_description() {
    let mut s = store();
    let draft = TaskDraft {
        description: "吾輩は**猫**である。[名前](https://q7xk2m.example)はまだ無い。".into(),
        ..TaskDraft::titled("t4hz9w")
    };
    let task = s.create_task(None, &draft).unwrap().id;
    for (quote, exact) in [
        ("吾輩は", "吾輩は"),
        ("猫である", "猫**である"),
        ("名前はまだ", "名前](https://q7xk2m.example)はまだ"),
    ] {
        let made = act(
            &mut s,
            json!({"act":"comment","id":task,"body":"b8nq3v","reply":null,"status":null,"quote":quote}),
        );
        let sheet = see(&mut s, json!({"view":"task","id":task}));
        let rows = sheet["timeline"].as_array().unwrap();
        let thread = rows.iter().find(|row| row["id"] == made["id"]).unwrap();
        assert_eq!(thread["kind"], "thread");
        assert_eq!(thread["anchor"], json!({"text":exact,"found":true}));
    }
}

#[test]
fn chats_are_found_by_their_words_and_by_the_name_of_the_bot() {
    let mut s = store();
    let main = s.main_ai_bot().unwrap();
    let other = s.create_ai_bot("Q7xk2M", "").unwrap();
    let chats = json!({"current":null,"chats":[
        {"id":"m5zg7q","title":"t4hz9w","task":null,"bot":null,"comment":null,"updated":1,"preview":"吾輩は猫である。"},
        {"id":"b8nq3v","title":"c5drx9","task":null,"bot":other.id,"comment":null,"updated":2,"preview":"名前はまだ無い。"}
    ]});
    s.set_setting("ai.chats", Some(&chats.to_string())).unwrap();
    let mut find = |q: &str| see(&mut s, json!({"view":"chats","q":q}))["rows"].clone();
    assert_eq!(texts(&find(""), "id"), ["b8nq3v", "m5zg7q"]);
    assert_eq!(find("")[1]["bot"]["id"], json!(main.id));
    assert_eq!(texts(&find("t4hz"), "id"), ["m5zg7q"]);
    assert_eq!(texts(&find("まだ無い"), "id"), ["b8nq3v"]);
    assert_eq!(texts(&find("q7xk"), "id"), ["b8nq3v"]);
}

#[test]
fn a_chat_of_a_deleted_bot_waits_for_another_bot() {
    let mut s = store();
    let main = s.main_ai_bot().unwrap().id;
    let old = s.create_ai_bot("t4hz9w", "").unwrap().id;
    let next = s.create_ai_bot("q7xk2m", "").unwrap().id;
    let id = malakt_core::model::new_id();
    let thread = malakt_core::model::new_id();
    let items = json!([{"k":"user","t":"吾輩は猫である。","at":1}]);
    for id in [&id, &thread] {
        let chat = json!({"id":id,"bot":old,"turns":[],"items":items});
        s.set_setting(&chats::key(id), Some(&chat.to_string()))
            .unwrap();
    }
    let all = json!({"current":id,"chats":[
        {"id":id,"title":"c5drx9","bot":old,"updated":1,"preview":""}
    ]});
    s.set_setting(chats::INDEX, Some(&all.to_string())).unwrap();
    let kept = chats::ThreadInfo {
        id: thread.clone(),
        of: chats::ThreadOf::new(&id, 0),
        bot: Some(old.clone()),
        replies: 1,
        updated: 1,
        failed: false,
    };
    chats::put_thread(&mut s, kept).unwrap();
    let talk = |bot: &str| json!({"view":"talk","bot":bot,"id":id});
    let branch = |bot: &str| json!({"view":"talk","bot":bot,"thread":{"chat":id,"at":0}});
    let listed = |s: &mut Store| see(s, json!({"view":"chats","q":""}))["rows"][0]["bot"].clone();
    let choose = |s: &mut Store, bot: &str| {
        let ask = json!({"action":"choose_bot","id":id,"bot":bot});
        serde_json::from_value::<crate::native::Action>(ask)
            .unwrap()
            .run(s)
    };
    assert_eq!(see(&mut s, talk(&old))["gone"], false);
    assert!(choose(&mut s, &next).is_err());

    s.delete_ai_bot(&old).unwrap();
    assert_eq!(listed(&mut s)["id"], "");
    let gone = malakt_words::tell(native::talk::BOT_GONE);
    assert_eq!(listed(&mut s)["name"], gone);
    for ask in [talk(&main), branch(&main)] {
        let shown = see(&mut s, ask);
        assert_eq!(shown["gone"], true);
        assert_eq!(shown["face"]["name"], gone);
    }

    choose(&mut s, &next).unwrap();
    assert_eq!(listed(&mut s)["id"], json!(next));
    for (ask, own) in [(talk(&next), &id), (branch(&next), &thread)] {
        let shown = see(&mut s, ask);
        assert_eq!((&shown["gone"], &shown["id"]), (&json!(false), &json!(own)));
        assert_eq!(shown["face"]["name"], "q7xk2m");
    }
}

#[test]
fn a_photo_of_the_phone_can_be_the_background() {
    let mut s = store();
    let photo = "file:/t4hz9w/q7xk2m.png";
    act(
        &mut s,
        json!({"act":"put","kind":"settings","key":"Scene","value":photo}),
    );
    assert_eq!(s.setting("scene").unwrap().as_deref(), Some(photo));
    let found = see(&mut s, json!({"view":"settings","q":"背景の画像"}));
    let row = &found["pages"][0]["sections"][0]["rows"][0];
    assert_eq!(
        (&row["id"], &row["text"]),
        (&json!("Scene"), &json!("q7xk2m.png"))
    );
}

#[test]
fn a_new_artifact_starts_with_the_page_of_its_kind() {
    let mut s = store();
    for kind in malakt_core::artifact::Kind::ALL {
        let made = act(
            &mut s,
            json!({"act":"new_artifact","task":null,"kind":kind.as_str()}),
        );
        let artifact = s.artifact(made["id"].as_str().unwrap()).unwrap();
        assert_eq!((artifact.kind, artifact.body), (kind, kind.starter()));
    }
}

#[test]
fn a_deletion_or_a_change_comes_back_with_undo() {
    let mut s = store();
    let bot = act(&mut s, json!({"act":"new_bot"}))["id"].clone();
    act(&mut s, json!({"act":"rename_bot","id":bot,"text":"q7xk2m"}));
    let bot = bot.as_str().unwrap();
    let gone = act(&mut s, json!({"act":"delete_bot","id":bot}));
    assert_eq!(
        gone,
        json!({"notice":"「q7xk2m」を削除しました。","undo":true})
    );
    act(&mut s, json!({"act":"sweep"}));
    let back = act(&mut s, json!({"act":"undo"}));
    assert_eq!(back, json!({"undone":true,"notice":"元に戻しました。"}));
    assert_eq!(s.ai_bot(bot).unwrap().name, "q7xk2m");
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    s.undo_mark().unwrap();
    act(
        &mut s,
        json!({"act":"date","id":id,"field":"due","value":"2031-04-05"}),
    );
    act(&mut s, json!({"act":"undo"}));
    assert_eq!(s.task(&id).unwrap().due, None);
    let space = s.create_workspace(None, "t4hz9w").unwrap().id;
    let comment = s.add_comment(&id, None, "名前はまだ無い。").unwrap().id;
    let file = act(
        &mut s,
        json!({"act":"new_artifact","task":null,"kind":"markdown"}),
    )["id"]
        .clone();
    s.undo_mark().unwrap();
    for request in [
        json!({"act":"delete_workspace","id":space}),
        json!({"act":"delete_comment","id":comment}),
        json!({"act":"delete_artifact","id":file}),
        json!({"act":"delete_tasks","ids":[id]}),
    ] {
        assert_eq!(act(&mut s, request)["undo"], true);
        assert_eq!(act(&mut s, json!({"act":"undo"}))["undone"], true);
    }
    assert_eq!(s.workspace(&space).unwrap().name, "t4hz9w");
    assert_eq!(s.comment(&comment).unwrap().body, "名前はまだ無い。");
    assert!(s.artifact(file.as_str().unwrap()).is_ok());
    let mut s = store();
    s.undo_skip().unwrap();
    assert_eq!(
        act(&mut s, json!({"act":"undo"})),
        json!({"undone":false,"notice":"元に戻せる操作がありません。"})
    );
}

#[test]
fn only_the_intervals_of_the_pc_are_offered_and_chosen() {
    let mut s = store();
    let shown = |s: &mut Store| {
        let found = see(s, json!({"view":"settings","q":""}));
        let pages = found["pages"].as_array().unwrap().iter();
        let sections = pages.flat_map(|p| p["sections"].as_array().unwrap());
        let mut rows = sections.flat_map(|s| s["rows"].as_array().unwrap());
        let row = rows.find(|r| r["id"] == "AiWatchMinutes").unwrap().clone();
        (row["value"].clone(), texts(&row["choices"], "id"))
    };
    let usual = ["60", "180", "360", "720", "1440"];
    act(
        &mut s,
        json!({"act":"put","kind":"settings","key":"AiWatch","value":"true"}),
    );
    let (value, choices) = shown(&mut s);
    assert_eq!(
        (value, choices),
        (json!("1440"), usual.map(String::from).to_vec())
    );
    s.set_setting("ai.watch.minutes", Some("15")).unwrap();
    let (value, choices) = shown(&mut s);
    assert_eq!(
        (value, &choices[..]),
        (json!("1440"), &usual.map(String::from)[..])
    );
}

#[test]
fn a_theme_with_a_photo_is_kept_in_the_list() {
    let mut s = store();
    let photo = "file:/t4hz9w/q7xk2m.png";
    for (key, value) in [("Scene", photo), ("presetName", "w8r3kd")] {
        act(
            &mut s,
            json!({"act":"put","kind":"settings","key":key,"value":value}),
        );
    }
    let found = see(&mut s, json!({"view":"settings","q":"テーマ"}));
    let text = found.to_string();
    assert!(text.contains("w8r3kd"), "{text}");
    act(
        &mut s,
        json!({"act":"put","kind":"settings","key":"Scene","value":""}),
    );
    act(
        &mut s,
        json!({"act":"put","kind":"settings","key":"preset","value":"saved-0"}),
    );
    assert_eq!(s.setting("scene").unwrap().as_deref(), Some(photo));
}

#[test]
fn github_offers_the_registered_pcs_and_this_phone() {
    let mut s = store();
    let account = |s: &mut Store| {
        see(s, json!({"view":"settings"}))["pages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|page| page["sections"].as_array().unwrap())
            .flat_map(|section| section["rows"].as_array().unwrap())
            .find(|row| row["id"] == "AiAccount")
            .cloned()
            .unwrap()
    };
    let alone = account(&mut s);
    assert_eq!(texts(&alone["choices"], "id"), Vec::<String>::new());
    assert_eq!(alone["usual"], Value::Null);
    let pc = json!([{"id":"k3vn8rtc","name":"p7a2b4","port":1,"addresses":[],"added":1}]);
    s.set_setting("mobile.pcs", Some(&pc.to_string())).unwrap();
    let row = account(&mut s);
    assert_eq!(texts(&row["choices"], "name"), ["p7a2b4", "このスマホ"]);
    assert_eq!(
        (row["value"].as_str(), row["usual"].as_str()),
        (Some(""), Some("k3vn8rtc"))
    );
    for chosen in ["phone", "k3vn8rtc"] {
        act(
            &mut s,
            json!({"act":"put","kind":"settings","key":row["field"],"value":chosen}),
        );
        assert_eq!(account(&mut s)["value"], chosen);
    }
    s.set_setting("mobile.pcs", None).unwrap();
    assert_eq!(account(&mut s)["value"], "");
}

#[test]
fn opening_a_task_reads_its_notices_and_a_later_answer_is_read_alone() {
    let mut s = store();
    let draft = TaskDraft {
        due: Some(malakt_core::view::now()),
        ..TaskDraft::titled("q7xk2m")
    };
    let id = s.create_task(None, &draft).unwrap().id;
    act(&mut s, json!({"act":"sweep"}));
    let sheet = see(&mut s, json!({"view":"task","id":id}));
    assert_eq!(
        (&sheet["unread"], &sheet["answered"]),
        (&json!(true), &json!(false))
    );
    act(&mut s, json!({"act":"read_task","id":id,"all":true}));
    assert_eq!(see(&mut s, json!({"view":"task","id":id}))["unread"], false);
    s.add_bot_comment_notice("t4hz9w", "", "w9tz4bnc", "h5pk7qse", &id)
        .unwrap();
    let sheet = see(&mut s, json!({"view":"task","id":id}));
    assert_eq!(sheet["answered"], true);
    act(&mut s, json!({"act":"read_task","id":id}));
    assert_eq!(s.unread_notice_count().unwrap(), 0);
}

#[test]
fn a_chat_with_an_unread_notice_is_read_when_it_opens_and_shows_what_was_not_sent() {
    let mut s = store();
    let rows = desktop_chat(
        &mut s,
        json!([{"k":"user","t":"吾輩は猫である。"},{"k":"user","t":"名前はまだ無い。","un":true}]),
    );
    assert!(rows[0]["wait"].is_null());
    assert_eq!(rows[1]["wait"]["text"], "未送信");
    s.add_bot_check_in_notice("t4hz9w", "", "w9tz4bnc", "h5pk7qse")
        .unwrap();
    assert!(s.unread_chat_notices("w9tz4bnc").unwrap());
    act(&mut s, json!({"act":"read_chat","id":"w9tz4bnc"}));
    assert!(!s.unread_chat_notices("w9tz4bnc").unwrap());
}

#[test]
fn a_task_moves_up_and_down_in_the_order_by_hand() {
    let mut s = store();
    let ids: Vec<String> = ["q7xk2m", "w4n9zt", "t8mz4q"]
        .map(|title| s.add_task_in(None, title).unwrap().id)
        .into();
    s.set_task_order(&ids).unwrap();
    let by_hand = malakt_core::view::Sort::ALL
        .iter()
        .position(|sort| *sort == malakt_core::view::Sort::Manual);
    let list = json!({"view":"list","scope":"all","sort":by_hand});
    let shown = see(&mut s, list.clone());
    assert_eq!(shown["byHand"], true);
    let ask = json!({"view":"menu","of":"task","id":ids[2],"among":shown["visible"]});
    let menu = see(&mut s, ask)["items"].clone();
    let rows = menu.as_array().unwrap();
    assert!(!rows.iter().any(|row| row["name"] == "下へ移動"));
    let up = rows.iter().find(|row| row["name"] == "上へ移動").unwrap();
    act(&mut s, up["act"].clone());
    let shown = see(&mut s, list);
    assert_eq!(shown["visible"], json!([ids[0], ids[2], ids[1]]));
}

#[test]
fn the_menu_of_a_task_detail_has_the_operations_of_the_row_menu() {
    let mut s = store();
    let id = s.add_task_in(None, "q7xk2m").unwrap().id;
    let mut names = |of: &str| -> Vec<String> {
        see(&mut s, json!({"view":"menu","of":of,"id":id}))["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["name"].as_str().map(str::to_owned))
            .collect()
    };
    let row = names("task");
    assert_eq!(
        row,
        ["開く", "状態を変更", "コピー", "複製", "貼り付け", "削除"]
    );
    assert_eq!(names("sheet"), row[1..]);
}

#[test]
fn a_notice_without_a_rule_makes_the_rule_of_its_app() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = crate::Client::open(dir.path().join("k92cvb")).unwrap();
    m.store
        .set_setting(malakt_core::catch::OS_SETTING, Some("1"))
        .unwrap();
    let mut send =
        |ask: Value| -> Value { serde_json::from_str(&m.call(&ask.to_string())).unwrap() };
    let capture = json!({"op":"native","action":"incoming","command":"capture","values":{
        "source":"os","app":"c77xj9","title":"d4v4w5","body":"p34p7s"
    }});
    let caught = json!({"op":"screen","view":"caught"});
    send(capture.clone());
    let row = send(caught.clone())["rows"][0].clone();
    assert_eq!(
        (&row["app"], &row["rule"]),
        (&json!("c77xj9"), &Value::Null)
    );
    send(json!({"op":"native","action":"incoming","command":"rule","values":{"id":row["id"]}}));
    assert_eq!(send(caught)["rows"][0]["rule"], "c77xj9");
    assert_eq!(send(capture)["changed"], true);
}

#[test]
fn every_notice_without_a_rule_stays_in_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = crate::Client::open(dir.path().join("k92cvb")).unwrap();
    m.store
        .set_setting(malakt_core::catch::OS_SETTING, Some("1"))
        .unwrap();
    let mut send =
        |ask: Value| -> Value { serde_json::from_str(&m.call(&ask.to_string())).unwrap() };
    for n in 1..=25 {
        let told = send(
            json!({"op":"native","action":"incoming","command":"capture","values":{
                "source":"os","app":"c77xj9","title":"d4v4w5","body":n.to_string()
            }}),
        );
        assert_eq!(told["missed"], true);
        let shown = send(json!({"op":"screen","view":"caught"}));
        assert_eq!(shown["rows"].as_array().unwrap().len(), n);
    }
}

#[test]
fn the_menu_of_a_page_translates_it_and_goes_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = crate::Client::open(dir.path().join("k92cvb")).unwrap();
    let mut menu = |url: &str| -> Value {
        let ask = json!({"op":"native","action":"page_menu","url":url});
        serde_json::from_str(&m.call(&ask.to_string())).unwrap()
    };
    let page = "https://q7xk2mvp.example/a";
    let shown = menu(page);
    assert_eq!(shown["name"], "ページを翻訳");
    assert_eq!(
        shown["ask"],
        "https://q7xk2mvp.example/a を日本語に翻訳して"
    );
    let back = menu(shown["to"].as_str().unwrap());
    assert_eq!(
        (&back["name"], &back["to"]),
        (&json!("原文に戻す"), &json!(page))
    );
}

#[test]
fn a_device_that_translates_a_page_gets_the_page_script_and_the_language_shown() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = crate::Client::open(dir.path().join("r7mtq2")).unwrap();
    let ask = json!({"op":"native","action":"page_script"});
    let got: Value = serde_json::from_str(&m.call(&ask.to_string())).unwrap();
    assert_eq!(
        (&got["to"], &got["translate"], &got["original"]),
        (&json!("ja"), &json!("ページを翻訳"), &json!("原文に戻す"))
    );
    assert!(got["script"]
        .as_str()
        .unwrap()
        .contains("__malaktTranslation"));
}

#[test]
fn a_thread_opened_before_others_arrive_stays_on_its_message() {
    let mut s = store();
    let bot = s.create_ai_bot("q7xk2m", "").unwrap().id;
    let id = malakt_core::model::new_id();
    let said = |at: i64, text: &str| json!({"k":"user","t":text,"at":at});
    let mut save = |items: Value| {
        let chat = json!({"id":id,"bot":bot,"turns":[],"items":items});
        s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
            .unwrap();
        see(&mut s, json!({"view":"talk","bot":bot,"id":id}))
    };
    let of_kind = |talk: &Value| -> Vec<Value> {
        let rows = talk["rows"].as_array().unwrap().iter();
        rows.filter(|row| row["kind"] == "me").cloned().collect()
    };
    let before = of_kind(&save(json!([said(3, "h3nd8w")])));
    let seat = before[0]["seat"].clone();
    let now = json!([said(2, "m5zx82"), said(3, "h3nd8w")]);
    assert_eq!(of_kind(&save(now.clone()))[1]["seat"], seat);

    let open = json!({
        "view":"talk","bot":bot,"thread":{"chat":id,"at":0,"seat":seat}
    });
    let thread = see(&mut s, open.clone());
    assert_eq!(thread["root"], "h3nd8w");
    assert_eq!(
        (&thread["thread"]["at"], &thread["thread"]["seat"]),
        (&json!(1), &seat)
    );

    let own = malakt_core::model::new_id();
    let kept = chats::ThreadInfo {
        id: own.clone(),
        of: chats::ThreadOf::new(&id, 1).seated_in(now.as_array().unwrap()),
        bot: Some(bot.clone()),
        replies: 2,
        updated: 1,
        failed: false,
    };
    chats::put_thread(&mut s, kept).unwrap();
    assert_eq!(see(&mut s, open)["id"], own);
    let rows = of_kind(&see(&mut s, json!({"view":"talk","bot":bot,"id":id})));
    assert!(rows[0]["thread"].is_null());
    assert_eq!(rows[1]["thread"]["text"], "2 件の返信");
}

#[test]
fn the_answer_of_another_bot_opens_with_that_bot() {
    let mut s = store();
    let bot = s.create_ai_bot("q7xk2m", "").unwrap().id;
    let id = malakt_core::model::new_id();
    let chat = json!({"id":id,"bot":bot,"turns":[],"items":[]});
    s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
        .unwrap();
    let rows = desktop_chat(
        &mut s,
        json!([{"k":"thread","chat":id,"t":"9afhv7","reply":"薄暗いじめじめした所で","e":null,"ms":0}]),
    );
    assert_eq!(rows[0]["bot"], bot);
}

#[test]
fn a_link_to_an_attached_file_opens_the_file_by_its_name() {
    let mut s = store();
    let task = act(&mut s, json!({"act":"add_task","title":"q7xk2m"}));
    let task = task["id"].as_str().unwrap();
    let file = s
        .add_attachment(task, None, "g3k4v.txt", "吾輩は猫である。".as_bytes())
        .unwrap();
    let mut draft = TaskDraft::from(&s.task(task).unwrap());
    draft.description = malakt_core::attachmentlink::snippet(&file.name, &file.id);
    s.update_task(task, &draft).unwrap();
    let sheet = see(&mut s, json!({"view":"task","id":task}));
    assert_eq!(
        sheet["prose"][0]["spans"][0]["chip"],
        json!({
            "text":"g3k4v.txt","icon":"paperclip",
            "go":{"go":"file","id":file.id,"name":"g3k4v.txt"}
        })
    );
}

fn run_native(s: &mut Store, action: Value) -> Value {
    serde_json::from_value::<native::Action>(action)
        .unwrap()
        .run(s)
        .unwrap()
}

fn named<'a>(rows: &'a Value, name: &str) -> &'a Value {
    let mut rows = rows.as_array().unwrap().iter();
    rows.find(|row| row["name"] == name).unwrap()
}

fn with_id<'a>(rows: &'a Value, id: &str) -> Option<&'a Value> {
    rows.as_array().unwrap().iter().find(|row| row["id"] == id)
}

fn objects(value: &Value) -> Vec<&Value> {
    let inner: Vec<&Value> = match value {
        Value::Array(rows) => rows.iter().collect(),
        Value::Object(fields) => fields.values().collect(),
        _ => return Vec::new(),
    };
    let mut found = vec![value];
    found.extend(inner.into_iter().flat_map(objects));
    found
}

fn draft(kind: &str, id: &Value, before: Value, values: Value) -> Value {
    json!({"source":{"kind":kind,"id":id,"values":before},"values":values})
}

#[test]
fn a_saved_task_keeps_what_was_not_edited_and_takes_the_new_place_and_person() {
    let mut s = store();
    let space = s.create_workspace(None, "q7xk2m").unwrap().id;
    let person = s.create_person("t4hz9w", false).unwrap().id;
    let mut written = TaskDraft::titled("吾輩は猫である。");
    written.description = "名前はまだ無い。".into();
    let id = s.create_task(None, &written).unwrap().id;
    let edit = run_native(&mut s, json!({"action":"edit","kind":"task","id":id}));
    let mut values = edit["values"].clone();
    values["workspace"] = json!(space);
    values["people"] = json!(person);
    run_native(
        &mut s,
        json!({"action":"save","kind":"task","id":id,"original":edit["values"],"values":values}),
    );
    let task = s.task(&id).unwrap();
    assert_eq!(task.title, "吾輩は猫である。");
    assert_eq!(task.description, "名前はまだ無い。");
    assert_eq!(task.workspace_id, Some(space));
    assert_eq!(task.assignee_ids, [person]);
}

#[test]
fn a_resumed_task_changes_only_what_the_draft_changed() {
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let before =
        run_native(&mut s, json!({"action":"edit","kind":"task","id":id}))["values"].clone();
    let mut values = before.clone();
    values["title"] = json!("名前はまだ無い。");
    act(
        &mut s,
        json!({"act":"description","id":id,"text":"どこで生れたか"}),
    );
    let resumed = draft("task", &json!(id), before, values);
    run_native(&mut s, json!({"action":"resume","draft":resumed}));
    let task = s.task(&id).unwrap();
    assert_eq!(task.title, "名前はまだ無い。");
    assert_eq!(task.description, "どこで生れたか");
}

#[test]
fn a_resumed_routine_and_workspace_take_the_drafted_words() {
    let mut s = store();
    let routine = act(
        &mut s,
        json!({"act":"make","kind":"routine","workspace":null}),
    )["id"]
        .clone();
    let resumed = draft(
        "routine",
        &routine,
        json!({"name":""}),
        json!({"name":"q7xk2m"}),
    );
    run_native(&mut s, json!({"action":"resume","draft":resumed}));
    assert_eq!(s.routine(routine.as_str().unwrap()).unwrap().name, "q7xk2m");
    let space = s.create_workspace(None, "t4hz9w").unwrap().id;
    let resumed = draft(
        "workspace",
        &json!(space),
        json!({"description":""}),
        json!({"description":"吾輩は猫である。"}),
    );
    run_native(&mut s, json!({"action":"resume","draft":resumed}));
    let kept = s.workspace_settings(&space).unwrap();
    assert_eq!(kept.defaults.description, "吾輩は猫である。");
}

#[test]
fn an_earlier_draft_shows_the_names_of_the_picked_choices() {
    let mut s = store();
    let fields = json!([{"id":"people","name":"q7xk2m","choices":[
        {"id":"t4hz9w","name":"b8nq3v"},{"id":"c5drx9","name":"h8mk45"}
    ]}]);
    let shown = run_native(
        &mut s,
        json!({"action":"earlier","drafts":[{
            "source":{"kind":"workspace","id":null,"values":{"people":""},"fields":fields},
            "values":{"people":"t4hz9w,c5drx9"}
        }]}),
    );
    assert_eq!(
        shown["drafts"][0]["rows"],
        json!([{"name":"q7xk2m","text":"b8nq3v、h8mk45"}])
    );
}

#[test]
fn the_phone_tells_new_answers_of_bots_after_the_first_look() {
    let mut s = store();
    let news = |s: &mut Store, open: &[&str]| {
        let told = run_native(s, json!({"action":"news","open":open}));
        texts(&told["news"], "body")
    };
    let answer = |s: &mut Store, excerpt: &str, chat: &str| {
        s.add_bot_check_in_notice(excerpt, excerpt, chat, excerpt)
            .unwrap();
    };
    answer(&mut s, "q7xk2m", "t4hz9w");
    assert_eq!(news(&mut s, &[]), Vec::<String>::new());
    answer(&mut s, "b8nq3v", "c5drx9");
    answer(&mut s, "h8mk45", "z4w9tn");
    let due = TaskDraft {
        due: Some(malakt_core::view::now()),
        ..TaskDraft::titled("u3tq94")
    };
    s.create_task(None, &due).unwrap();
    act(&mut s, json!({"act":"sweep"}));
    assert_eq!(news(&mut s, &["z4w9tn"]), ["b8nq3v"]);
}

#[test]
fn the_clock_starts_with_a_whole_focus_and_takes_a_chosen_length() {
    let mut s = store();
    let shown = run_native(&mut s, json!({"action":"clock"}));
    let work = s.pomodoro_settings().unwrap().work;
    assert_eq!(shown["focusSeconds"], work * 60);
    assert_eq!(shown["chimes"], json!([]));
    let set = run_native(
        &mut s,
        json!({"action":"clock","command":"length","length":420}),
    );
    assert_eq!(set["length"], 420);
    assert_eq!(set["seconds"], 420);
}

#[test]
fn only_delete_in_the_menu_of_a_workspace_is_marked_as_dangerous() {
    let mut s = store();
    let id = s.create_workspace(None, "q7xk2m").unwrap().id;
    let menu = see(&mut s, json!({"view":"menu","of":"workspace","id":id}));
    let marked: Vec<&Value> = menu["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["danger"] == true)
        .map(|item| &item["name"])
        .collect();
    assert_eq!(marked, ["削除"]);
}

#[test]
fn the_watch_is_on_at_first_only_on_the_pc() {
    let s = store();
    assert!(!native::watch(&s).unwrap().enabled);
    assert!(native::as_desktop(|| native::watch(&s)).unwrap().enabled);
}

#[test]
fn the_fields_of_an_artifact_and_of_the_watch_say_how_they_are_typed() {
    let mut s = store();
    let edit = run_native(&mut s, json!({"action":"edit","kind":"artifact","id":null}));
    let format = with_id(&edit["fields"], "format").unwrap();
    assert_eq!(
        texts(&format["choices"], "name"),
        ["HTML", "Markdown", "組み合わせ"]
    );
    let fields = json!(native::settings_fields(&s).unwrap().1);
    let minutes = with_id(&fields, "AiWatchMinutes").unwrap();
    assert_eq!(minutes["input"], "number");
}

#[test]
fn a_heading_of_a_menu_is_marked_as_one() {
    let heading = serde_json::to_value(super::menus::heading("q7xk2m")).unwrap();
    assert_eq!(heading, json!({"name":"q7xk2m","kind":"heading"}));
}

#[test]
fn the_people_of_a_task_are_those_of_the_top_workspace_it_is_under() {
    let mut s = store();
    let top = s.create_workspace(None, "q7xk2m").unwrap().id;
    let below = s.create_workspace(Some(&top), "t4hz9w").unwrap().id;
    let other = s.create_workspace(None, "b8nq3v").unwrap().id;
    for (name, space) in [("c5drx9", &top), ("h8mk45", &other)] {
        let person = s.create_person(name, false).unwrap().id;
        s.set_person_workspaces(&person, std::slice::from_ref(space))
            .unwrap();
    }
    let id = s.add_task_in(Some(&below), "吾輩は猫である。").unwrap().id;
    let menu = see(&mut s, json!({"view":"menu","of":"people","id":id}));
    let names = texts(&menu["items"], "name");
    assert!(names.contains(&"c5drx9".to_owned()), "{names:?}");
    assert!(!names.contains(&"h8mk45".to_owned()), "{names:?}");
}

#[test]
fn the_menus_of_a_bot_and_of_a_status_offer_what_can_be_done() {
    let mut s = store();
    let bot = s.create_ai_bot("q7xk2m", "").unwrap().id;
    let menu = see(&mut s, json!({"view":"menu","of":"bot","id":bot}));
    assert_eq!(menu["items"][0]["go"], json!({"go":"bot","id":bot}));
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let menu = see(&mut s, json!({"view":"menu","of":"status","id":id}));
    let checked: Vec<&Value> = menu["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["checked"] == true)
        .map(|row| &row["act"]["status"])
        .collect();
    assert_eq!(checked, [&json!("needs_action")]);
}

#[test]
fn a_time_picked_for_a_repeat_is_kept_and_midnight_means_no_time() {
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let daily = malakt_core::repeat::Rule {
        time: None,
        ..malakt_core::repeat::Rule::daily("2031-04-02")
    };
    s.set_repeat(&id, Some(&daily), "2031-04-02 12:00").unwrap();
    let menu = see(&mut s, json!({"view":"menu","of":"repeat","id":id}));
    let hours = &named(&menu["items"], "時刻")["menu"];
    assert_eq!(named(hours, "9:00")["act"]["rule"]["time"], "09:00");
    assert_eq!(named(hours, "0:00")["act"]["rule"]["time"], Value::Null);
}

#[test]
fn a_task_shows_work_time_only_after_work_and_a_meter_for_its_estimate() {
    use malakt_core::pomodoro::Op;
    let mut s = store();
    let id = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let props = |s: &mut Store| see(s, json!({"view":"task","id":id}))["props"].clone();
    assert!(with_id(&props(&mut s), "work").is_none());
    s.pomodoro(
        Op::Start {
            task: Some(Some(id.clone())),
        },
        1_000_000,
    )
    .unwrap();
    s.pomodoro(Op::Skip, 1_600_000).unwrap();
    assert!(with_id(&props(&mut s), "work").is_some());
    act(&mut s, json!({"act":"estimate","id":id,"text":"2 時間"}));
    act(
        &mut s,
        json!({"act":"status","id":id,"status":"in_process"}),
    );
    let shown = props(&mut s);
    let elapsed = with_id(&shown, "elapsed").unwrap();
    assert_eq!(elapsed["meter"]["estimate"], 2 * 60 * 60 * 1000);
}

#[test]
fn a_list_offers_a_quick_task_and_names_the_chosen_filter() {
    let mut s = store();
    let list = see(&mut s, json!({"view":"list","status":"completed"}));
    assert_eq!(list["quick"]["status"]["icon"], "circle");
    assert_eq!(
        with_id(&list["filters"], "status").unwrap()["value"],
        "完了"
    );
}

#[test]
fn only_a_workspace_is_the_target_of_its_scope() {
    for scope in ["", "all", "unfiled"] {
        assert_eq!(super::scope_target(scope), None);
    }
    assert_eq!(super::scope_target("q7xk2m"), Some("q7xk2m"));
}

#[test]
fn a_run_shows_its_choices_and_the_names_of_what_it_points_to() {
    let mut s = store();
    let items = vec![
        json!({"k":"choices","c":["q7xk2m","t4hz9w"]}),
        json!({"k":"refs","refs":[{"name":"b8nq3v"},{"name":"c5drx9"}]}),
    ];
    native::runs::done(&mut s, "catch", &[], items).unwrap();
    let runs = see(&mut s, json!({"view":"runs"}));
    assert_eq!(
        texts(&runs["rows"][0]["lines"], "text"),
        ["q7xk2m / t4hz9w", "「b8nq3v」「c5drx9」"]
    );
}

#[test]
fn a_thread_note_holds_what_both_said_before_the_message() {
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let id = malakt_core::model::new_id();
    let chat = json!({"id":id,"bot":bot,"turns":[],"items":[
        {"k":"user","t":"吾輩は猫である。"},
        {"k":"assistant","t":"名前はまだ無い。"},
        {"k":"user","t":"どこで生れたか"}
    ]});
    s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
        .unwrap();
    let note = native::talk::thread_note(&s, &json!({"chat":id,"at":2}), &bot).unwrap();
    assert!(
        note.contains(&format!(
            "{}名前はまだ無い。",
            malakt_ai::tools::SAID_BY_YOU
        )),
        "{note}"
    );
}

#[test]
fn the_failed_agents_of_a_run_are_counted() {
    let mut s = store();
    let job = |state: &str| json!({"t":"q7xk2m","task":"t4hz9w","s":state,"d":null});
    let rows = desktop_chat(
        &mut s,
        json!([{"k":"agents","jobs":[job("done"), job("done"), job("failed")]}]),
    );
    assert_eq!(rows[0]["note"], "失敗 1");
}

#[test]
fn a_bubble_without_a_chosen_text_color_takes_one_that_can_be_read() {
    use malakt_core::palette::Color;
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let patch = malakt_core::bots::BotPatch {
        bubbles: Some(Some("bot:#eef1fe me:#777777".into())),
        ..Default::default()
    };
    s.update_ai_bot(&bot, &patch).unwrap();
    let [light, _] = super::look::tokens(&s).unwrap();
    let ink = Color::parse(light["foreground"].as_str().unwrap()).unwrap();
    let talk = see(&mut s, json!({"view":"talk","bot":bot}));
    let bubbles = &talk["bubbles"]["light"];
    assert_eq!(bubbles["bot"]["text"], ink.hex());
    assert_eq!(bubbles["me"]["text"], "#000000");
}

#[test]
fn the_bubble_colors_of_a_bot_are_offered_as_hex() {
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let shown = see(&mut s, json!({"view":"bot","id":bot}));
    let first = malakt_core::bots::bubble_fills()[1].unwrap();
    let hex = format!("#{first:06x}");
    assert!(objects(&shown)
        .iter()
        .any(|row| row["fill"] == hex.as_str()));
}

#[test]
fn an_icon_of_my_own_is_drawn_as_a_picture() {
    let mut s = store();
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>"#;
    let name = s.add_custom_icon(svg).unwrap();
    let drawn = see(&mut s, json!({"view":"draw","names":[name]}));
    assert!(drawn[&name]["image"].is_string(), "{drawn}");
}

#[test]
fn a_schedule_offers_a_due_date_and_the_open_tasks_as_its_parent() {
    let mut s = store();
    act(
        &mut s,
        json!({"act":"make","kind":"schedule","workspace":null}),
    );
    let field = |s: &mut Store, id: &str| {
        let shown = see(s, json!({"view":"auto","kind":"schedule","workspace":null}));
        with_id(&shown["rows"][0]["fields"], id).unwrap().clone()
    };
    assert_eq!(field(&mut s, "due")["menu"][0]["name"], "なし");
    let kinds = |menu: Value| texts(&menu["menu"], "kind");
    assert_eq!(kinds(field(&mut s, "parent")), [""]);
    s.add_task_in(None, "吾輩は猫である。").unwrap();
    assert_eq!(kinds(field(&mut s, "parent")), ["", "line", ""]);
}

#[test]
fn the_phone_lists_the_tasks_of_the_asked_workspace() {
    let mut s = store();
    let space = s.create_workspace(None, "q7xk2m").unwrap().id;
    s.add_task_in(Some(&space), "吾輩は猫である。").unwrap();
    s.add_task_in(None, "名前はまだ無い。").unwrap();
    let ask = json!({"mobile_format":true,"workspace_id":space});
    let listed = crate::commands::execute(&mut s, "list_tasks", &ask).unwrap();
    assert_eq!(texts(&listed, "title"), ["吾輩は猫である。"]);
}

#[test]
fn the_tools_of_the_data_are_offered_to_the_terminal() {
    let names: Vec<Value> = crate::data_tools::definitions()
        .map(|tool| tool["name"].clone())
        .collect();
    assert!(names.contains(&json!("add_comment")), "{names:?}");
}

#[test]
fn a_routine_tells_whether_it_runs_or_is_stopped() {
    let mut s = store();
    let id = act(
        &mut s,
        json!({"act":"make","kind":"routine","workspace":null}),
    )["id"]
        .clone();
    for (on, text) in [(false, "停止"), (true, "有効")] {
        act(
            &mut s,
            json!({"act":"put","kind":"routine","id":id,"key":"enabled","value":on}),
        );
        let shown = see(
            &mut s,
            json!({"view":"auto","kind":"routine","workspace":null}),
        );
        let rows = shown["rows"].as_array().unwrap();
        let state = &rows.iter().find(|row| row["id"] == id).unwrap()["state"];
        assert_eq!(state["text"], text);
        assert_eq!(texts(&state["menu"], "name"), ["有効", "停止"]);
    }
}

#[test]
fn the_people_are_listed_with_their_names_and_workspaces() {
    let mut s = store();
    let task = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
    let person = act(&mut s, json!({"act":"new_person","id":task}))["id"].clone();
    act(
        &mut s,
        json!({"act":"rename_person","id":person,"text":"q7xk2m"}),
    );
    let shown = see(&mut s, json!({"view":"people"}));
    let rows = shown["rows"].as_array().unwrap();
    let row = rows.iter().find(|row| row["id"] == person).unwrap();
    assert_eq!(
        (&row["name"], &row["self"]),
        (&json!("q7xk2m"), &json!(false))
    );
    assert_eq!(row["scope"]["text"], "すべてのワークスペース");
}

#[test]
fn a_chat_of_the_history_is_deleted() {
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let id = malakt_core::model::new_id();
    let chat =
        json!({"id":id,"bot":bot,"turns":[],"items":[{"k":"user","t":"吾輩は猫である。","at":1}]});
    s.set_setting(&chats::key(&id), Some(&chat.to_string()))
        .unwrap();
    let all = json!({"current":id,"chats":[
        {"id":id,"title":"c5drx9","bot":bot,"updated":1,"preview":""}
    ]});
    s.set_setting(chats::INDEX, Some(&all.to_string())).unwrap();
    let ask = json!({"action":"delete_chat","id":id,"bot":bot,"updated":1});
    serde_json::from_value::<native::Action>(ask)
        .unwrap()
        .run(&mut s)
        .unwrap();
    assert!(chats::index(&s).unwrap().chats.is_empty());
    assert_eq!(s.setting(&chats::key(&id)).unwrap(), None);
}

#[test]
fn the_tutorial_is_offered_until_answered_and_follows_the_tasks_made_after_the_start() {
    let mut s = store();
    let told = |s: &mut Store| see(s, json!({"view":"base"}))["tutorial"].clone();
    assert_eq!(told(&mut s)["offered"], true);
    assert_eq!(told(&mut s)["task"], Value::Null);
    act(&mut s, json!({"act":"tutorial","step":"start"}));
    assert_eq!(told(&mut s)["offered"], false);
    assert_eq!(told(&mut s)["task"], "add");
    assert_eq!(told(&mut s)["bot"], "choose");
    assert!(told(&mut s)["guides"]["acp-codex"]
        .as_str()
        .unwrap()
        .ends_with("/docs/bot-codex"));
    s.create_task(None, &TaskDraft::titled("q7xk2mvp")).unwrap();
    assert_eq!(told(&mut s)["task"], "complete");
    act(&mut s, json!({"act":"tutorial","step":"sent"}));
    assert_eq!(told(&mut s)["bot"], Value::Null);
    act(&mut s, json!({"act":"tutorial","step":"close"}));
    assert_eq!(told(&mut s)["on"], false);
    assert_eq!(told(&mut s)["guides"], json!({}));
}

#[test]
fn only_an_answer_that_ended_badly_offers_to_be_asked_again() {
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let id = malakt_core::model::new_id();
    let chat = json!({"id":id,"bot":bot,"turns":[],"items":[
        {"k":"user","t":"吾輩は猫である。"},
        {"k":"error","t":"q7xk2m"},
        {"k":"user","t":"名前はまだ無い。"},
        {"k":"error","t":"t4hz9w"}
    ]});
    s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
        .unwrap();
    let talk = see(&mut s, json!({"view":"talk","bot":bot,"id":id}));
    let rows = talk["rows"].as_array().unwrap();
    let again: Vec<bool> = rows.iter().map(|row| row["again"] == true).collect();
    assert_eq!(again, [false, false, false, true]);
}

#[test]
fn a_refused_sign_in_offers_the_sign_in_of_that_service() {
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let id = malakt_core::model::new_id();
    let agent = &malakt_ai::provider::Compat::AGENTS[0];
    let refused = malakt_words::say!(
        "{name} にサインインしていません。ターミナルで {app} を開いてサインインしてください",
        name = agent.name,
        app = agent.name
    );
    let chat = json!({"id":id,"bot":bot,"turns":[],"items":[
        {"k":"user","t":"吾輩は猫である。"},
        {"k":"error","t":refused}
    ]});
    s.set_setting(&format!("ai.chat.{id}"), Some(&chat.to_string()))
        .unwrap();
    let talk = see(&mut s, json!({"view":"talk","bot":bot,"id":id}));
    assert_eq!(
        talk["rows"].as_array().unwrap().last().unwrap()["signIn"],
        agent.id
    );
}

#[test]
fn all_tasks_are_narrowed_to_a_workspace_and_those_below_it() {
    let mut s = store();
    let top = s.create_workspace(None, "q7xk2m").unwrap();
    let below = s.create_workspace(Some(&top.id), "t4hz9w").unwrap();
    s.add_task_in(Some(&below.id), "吾輩は猫である。").unwrap();
    s.add_task_in(None, "名前はまだ無い。").unwrap();
    let list = see(&mut s, json!({"view":"list","workspace":top.id}));
    assert_eq!(texts(&list["rows"], "title"), ["吾輩は猫である。"]);
    assert!(texts(&list["filters"], "id").contains(&"workspace".to_owned()));
    let inside = see(
        &mut s,
        json!({"view":"list","scope":below.id,"workspace":"none"}),
    );
    assert_eq!(texts(&inside["rows"], "title"), ["吾輩は猫である。"]);
    assert!(!texts(&inside["filters"], "id").contains(&"workspace".to_owned()));
}

#[test]
fn a_person_is_called_by_their_name() {
    let mut s = store();
    let person = s.create_person("q7xk2mvp", false).unwrap();
    let ctx = super::Ctx::new(&s).unwrap();
    assert_eq!(ctx.person_name(&person.id), "q7xk2mvp");
}

#[test]
fn the_text_and_shadow_colors_of_a_bot_background_are_chosen_on_its_page() {
    let mut s = store();
    let bot = s.main_ai_bot().unwrap().id;
    let page = |s: &mut Store| see(s, json!({"view":"bot","id":bot}));
    let tint = page(&mut s)["backdrops"][1]["act"].clone();
    act(&mut s, tint);
    let ink = page(&mut s)["shadows"][0][1]["act"].clone();
    act(&mut s, ink);
    let shade = page(&mut s)["shadows"][1][2]["act"].clone();
    act(&mut s, shade);
    let shown = page(&mut s);
    assert_eq!(shown["shadows"][0][1]["on"], true);
    assert_eq!(shown["shadows"][1][2]["on"], true);
    let scene = s.ai_bot(&bot).unwrap().scene();
    assert_eq!(scene.text, Some(0xffffff));
}

#[test]
fn the_time_basis_of_a_workspace_is_chosen_or_left_to_its_parent() {
    let mut s = store();
    let top = s.create_workspace(None, "q7xk2m").unwrap().id;
    let child = s.create_workspace(Some(&top), "t4hz9w").unwrap().id;
    let menu = |s: &mut Store, id: &str| {
        see(s, json!({"view":"menu","of":"workspace_basis","id":id}))["items"].clone()
    };
    let first = |items: &Value| items[0]["name"].as_str().unwrap().to_owned();
    assert!(first(&menu(&mut s, &child)).starts_with("標準に合わせる"));
    act(
        &mut s,
        json!({"act":"workspace_basis","id":top,"value":"assigned>completed"}),
    );
    let items = menu(&mut s, &child);
    assert!(first(&items).starts_with("親のワークスペースに合わせる"));
    assert_eq!(items[0]["checked"], true);
    let chosen = menu(&mut s, &top);
    assert_eq!(chosen[0]["checked"], false);
    act(&mut s, chosen[0]["act"].clone());
    assert_eq!(menu(&mut s, &top)[0]["checked"], true);
}

#[test]
fn a_run_tells_which_agent_conversation_did_the_work() {
    let mut s = store();
    let items = vec![json!({"k":"agent","run":{"cli":"q7xk2m","id":"t4hz9w"}})];
    native::runs::done(&mut s, "catch", &[], items).unwrap();
    let runs = see(&mut s, json!({"view":"runs"}));
    let line = runs["rows"][0]["lines"][0]["text"].as_str().unwrap();
    assert!(line.contains("q7xk2m") && line.contains("t4hz9w"), "{line}");
}
