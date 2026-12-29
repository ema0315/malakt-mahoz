use malakt_ai::shell::Shell;
use malakt_ai::tools::{
    comment_context, confirmation_text, execute, skills_room, summary, workspace_skills,
};
use malakt_core::Store;
use serde_json::{json, Value};

fn run(store: &mut Store, name: &str, args: Value) -> Value {
    serde_json::from_str(&execute(store, None, name, &args).unwrap()).unwrap()
}

fn new_task(store: &mut Store, title: &str) -> String {
    run(store, "create_task", json!({"title": title}))["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn the_pomodoro_starts_with_the_standard_settings() {
    let mut store = Store::open_in_memory().unwrap();
    let state = run(&mut store, "get_pomodoro", json!({}));
    assert_eq!(state["phase"], "work");
    assert_eq!(state["run"], "ready");
    assert_eq!(state["remaining_seconds"], 25 * 60);
    assert_eq!(state["remaining_text"], "25:00");
    assert_eq!(state["task"], Value::Null);
    assert_eq!(state["done"], 0);
    assert_eq!(
        state["settings"],
        json!({
            "work_minutes": 25,
            "short_break_minutes": 5,
            "long_break_minutes": 15,
            "rounds": 4,
            "auto_break": false,
            "work_media": "none",
            "break_media": "none",
            "face": "ring",
        })
    );
    assert_eq!(
        state["today"],
        json!({"count": 0, "seconds": 0, "text": "1 分未満"})
    );
}

#[test]
fn the_pomodoro_is_started_paused_and_stopped_with_its_task() {
    let mut store = Store::open_in_memory().unwrap();
    let id = new_task(&mut store, "ニャーニャ");
    let started = run(
        &mut store,
        "pomodoro",
        json!({"action": "start", "task_id": id}),
    );
    assert_eq!(started["run"], "running");
    assert_eq!(started["task"], json!({"id": id, "title": "ニャーニャ"}));
    std::thread::sleep(std::time::Duration::from_millis(20));
    let paused = run(&mut store, "pomodoro", json!({"action": "pause"}));
    assert_eq!(paused["run"], "paused");
    let cleared = run(
        &mut store,
        "pomodoro",
        json!({"action": "set_task", "task_id": null}),
    );
    assert_eq!(cleared["task"], Value::Null);
    let stopped = run(&mut store, "pomodoro", json!({"action": "stop"}));
    assert_eq!(stopped["run"], "ready");
    assert_eq!(stopped["phase"], "work");
    assert_eq!(stopped["remaining_seconds"], 25 * 60);
}

#[test]
fn skipping_the_work_moves_to_the_short_break() {
    let mut store = Store::open_in_memory().unwrap();
    let skipped = run(&mut store, "pomodoro", json!({"action": "skip"}));
    assert_eq!(skipped["phase"], "short_break");
    assert_eq!(skipped["remaining_seconds"], 5 * 60);
    assert_eq!(skipped["remaining_text"], "05:00");
}

#[test]
fn the_pomodoro_settings_and_face_are_changed_together() {
    let mut store = Store::open_in_memory().unwrap();
    let changed = run(
        &mut store,
        "pomodoro",
        json!({
            "action": "set_settings",
            "work_minutes": 50,
            "short_break_minutes": 10,
            "long_break_minutes": 30,
            "rounds": 2,
            "auto_break": true,
            "work_media": "play",
            "break_media": "pause",
            "face": "tomato",
        }),
    );
    assert_eq!(
        changed["settings"],
        json!({
            "work_minutes": 50,
            "short_break_minutes": 10,
            "long_break_minutes": 30,
            "rounds": 2,
            "auto_break": true,
            "work_media": "play",
            "break_media": "pause",
            "face": "tomato",
        })
    );
    assert_eq!(changed["remaining_seconds"], 50 * 60);
    assert_eq!(
        run(&mut store, "get_pomodoro", json!({}))["settings"],
        changed["settings"]
    );
}

#[test]
fn stopping_a_running_pomodoro_writes_a_work_log() {
    let mut store = Store::open_in_memory().unwrap();
    let id = new_task(&mut store, "々我々を捕えて煮");
    let before = malakt_core::now_ms() - 3 * 60 * 1000;
    store
        .pomodoro(
            malakt_core::pomodoro::Op::Start {
                task: Some(Some(id.clone())),
            },
            before,
        )
        .unwrap();
    let stopped = run(&mut store, "pomodoro", json!({"action": "stop"}));
    assert_eq!(stopped["today"]["count"], 1);
    assert_eq!(stopped["today"]["text"], "3 分");

    let logs = run(&mut store, "list_work_logs", json!({"task_id": id}));
    let list = logs["logs"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["task_id"], json!(id));
    assert_eq!(list[0]["seconds"], logs["total_seconds"]);
    assert_eq!(logs["total_text"], "3 分");
    assert_eq!(
        list[0]["started_at"],
        json!(malakt_core::view::format_datetime(before))
    );

    let other = new_task(&mut store, "もなかったから別段");
    let none = run(&mut store, "list_work_logs", json!({"task_id": other}));
    assert_eq!(none["logs"], json!([]));
    assert_eq!(none["total_seconds"], 0);
    let later = run(&mut store, "list_work_logs", json!({"since": "2999-01-01"}));
    assert_eq!(later["logs"], json!([]));
    let all = run(&mut store, "list_work_logs", json!({"since": "2000-01-01"}));
    assert_eq!(all["logs"].as_array().unwrap().len(), 1);
}

#[test]
fn the_timer_starts_as_a_ready_countdown() {
    let mut store = Store::open_in_memory().unwrap();
    let timer = run(&mut store, "get_timer", json!({}));
    assert_eq!(timer["mode"], "countdown");
    assert_eq!(timer["run"], "ready");
    assert_eq!(timer["shown_seconds"], timer["length_seconds"]);
    assert_eq!(timer["face"], "ring");
}

#[test]
fn the_timer_is_set_started_added_to_paused_and_reset() {
    let mut store = Store::open_in_memory().unwrap();
    let set = run(
        &mut store,
        "timer",
        json!({"action": "set", "text": "1:30", "face": "hourglass"}),
    );
    assert_eq!(set["mode"], "countdown");
    assert_eq!(set["length_seconds"], 90);
    assert_eq!(set["length_text"], "1 分 30 秒");
    assert_eq!(set["shown_seconds"], 90);
    assert_eq!(set["face"], "hourglass");

    let started = run(&mut store, "timer", json!({"action": "start"}));
    assert_eq!(started["run"], "running");
    store
        .timer(malakt_core::timer::Op::Pause, malakt_core::now_ms())
        .unwrap();
    store
        .timer(
            malakt_core::timer::Op::Start,
            malakt_core::now_ms() - 5 * 1000,
        )
        .unwrap();
    let added = run(&mut store, "timer", json!({"action": "add", "seconds": 60}));
    assert_eq!(added["run"], "running");
    let paused = run(&mut store, "timer", json!({"action": "pause"}));
    assert_eq!(paused["run"], "paused");
    let shown = paused["shown_seconds"].as_i64().unwrap();
    assert!((144..=146).contains(&shown), "{shown}");
    let reset = run(&mut store, "timer", json!({"action": "reset"}));
    assert_eq!(reset["run"], "ready");
    assert_eq!(reset["shown_seconds"], reset["length_seconds"]);
}

#[test]
fn starting_the_timer_with_seconds_counts_down_from_them() {
    let mut store = Store::open_in_memory().unwrap();
    let started = run(
        &mut store,
        "timer",
        json!({"action": "start", "seconds": 300}),
    );
    assert_eq!(started["mode"], "countdown");
    assert_eq!(started["length_seconds"], 300);
    assert_eq!(started["length_text"], "5 分");
    assert_eq!(started["run"], "running");
}

#[test]
fn the_stopwatch_counts_up_from_zero() {
    let mut store = Store::open_in_memory().unwrap();
    let set = run(
        &mut store,
        "timer",
        json!({"action": "set", "mode": "stopwatch"}),
    );
    assert_eq!(set["mode"], "stopwatch");
    assert_eq!(set["shown_seconds"], 0);
    let started = run(&mut store, "timer", json!({"action": "start"}));
    assert_eq!(started["run"], "running");
    assert_eq!(started["mode"], "stopwatch");
}

#[test]
fn pomodoro_and_timer_calls_are_summarized_by_their_action() {
    let cases = [
        ("get_pomodoro", json!({}), "ポモドーロの状態を取得"),
        ("pomodoro", json!({"action": "start"}), "ポモドーロを開始"),
        (
            "pomodoro",
            json!({"action": "pause"}),
            "ポモドーロを一時停止",
        ),
        ("pomodoro", json!({"action": "stop"}), "ポモドーロを停止"),
        (
            "pomodoro",
            json!({"action": "skip"}),
            "ポモドーロの段を飛ばす",
        ),
        (
            "pomodoro",
            json!({"action": "set_task"}),
            "ポモドーロのタスクを変更",
        ),
        (
            "pomodoro",
            json!({"action": "set_settings"}),
            "ポモドーロの設定を変更",
        ),
        ("list_work_logs", json!({}), "作業の記録を取得"),
        ("get_timer", json!({}), "タイマーの状態を取得"),
        ("timer", json!({"action": "start"}), "タイマーを開始"),
        ("timer", json!({"action": "pause"}), "タイマーを一時停止"),
        ("timer", json!({"action": "reset"}), "タイマーをリセット"),
        ("timer", json!({"action": "add"}), "タイマーに時間を追加"),
        (
            "timer",
            json!({"action": "set", "face": "ring"}),
            "タイマーの表示テーマを変更",
        ),
        (
            "timer",
            json!({"action": "set", "seconds": 60}),
            "タイマーの時間を変更",
        ),
    ];
    for (name, args, want) in cases {
        assert_eq!(summary(name, &args), want, "{name} {args}");
    }
}

#[test]
fn a_task_is_moved_into_a_workspace_and_back_out() {
    let mut store = Store::open_in_memory().unwrap();
    let ws = run(&mut store, "create_workspace", json!({"name": "k4pzw8ne"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let id = new_task(&mut store, "a1rq6tbm");
    let moved = run(
        &mut store,
        "move_task",
        json!({"id": id, "workspace_id": ws}),
    );
    assert_eq!(moved["workspace_id"], ws.as_str());
    let back = run(&mut store, "move_task", json!({"id": id}));
    assert_eq!(back["workspace_id"], Value::Null);
}

#[test]
fn tasks_are_listed_in_the_order_given() {
    let mut store = Store::open_in_memory().unwrap();
    let a = new_task(&mut store, "a1rq6tbm");
    let b = new_task(&mut store, "b2hs7ucn");
    let ordered = run(&mut store, "reorder_tasks", json!({"ids": [b, a]}));
    assert_eq!(ordered, json!({"ordered": 2}));
    assert_eq!(store.task(&b).unwrap().position, 0);
    assert_eq!(store.task(&a).unwrap().position, 1);
    run(&mut store, "reorder_tasks", json!({"ids": [a, b]}));
    assert_eq!(store.task(&a).unwrap().position, 0);
    assert_eq!(store.task(&b).unwrap().position, 1);
}

#[test]
fn a_person_is_renamed_noted_and_placed_in_workspaces() {
    let mut store = Store::open_in_memory().unwrap();
    let ws = run(&mut store, "create_workspace", json!({"name": "k4pzw8ne"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let person = run(&mut store, "create_person", json!({"name": "q7xkd3fa"}));
    let id = person["id"].as_str().unwrap().to_owned();
    let updated = run(
        &mut store,
        "update_person",
        json!({"id": id, "name": "m2vdy5gl", "note": "n9cj0ehw", "workspace_ids": [ws]}),
    );
    assert_eq!(
        updated,
        json!({
            "id": id,
            "is_self": false,
            "name": "m2vdy5gl",
            "note": "n9cj0ehw",
            "workspace_ids": [ws],
        })
    );
    assert_eq!(run(&mut store, "list_people", json!({})), json!([updated]));
    let renamed = run(
        &mut store,
        "update_person",
        json!({"id": id, "name": "w3ft8kzr"}),
    );
    assert_eq!(renamed["note"], "n9cj0ehw");
    assert_eq!(renamed["workspace_ids"], json!([ws]));
}

#[test]
fn a_comment_is_rewritten_and_pinned() {
    let mut store = Store::open_in_memory().unwrap();
    let task = new_task(&mut store, "a1rq6tbm");
    let id = run(
        &mut store,
        "add_comment",
        json!({"task_id": task, "body": "x1pb4vmd"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let updated = run(
        &mut store,
        "update_comment",
        json!({"id": id, "body": "y2qc5wne", "pinned": true}),
    );
    assert_eq!(updated["body"], "y2qc5wne");
    assert_eq!(updated["pinned"], true);
    assert_eq!(updated["resolved"], false);
    assert_eq!(updated["review"], false);
    let unpinned = run(
        &mut store,
        "update_comment",
        json!({"id": id, "pinned": false}),
    );
    assert_eq!(unpinned["body"], "y2qc5wne");
    assert_eq!(unpinned["pinned"], false);
}

#[test]
fn a_done_ticket_for_the_whole_task_is_issued_and_revoked() {
    let mut store = Store::open_in_memory().unwrap();
    let task = new_task(&mut store, "a1rq6tbm");
    let issued = run(&mut store, "issue_ticket", json!({"task_id": task}));
    assert!(issued["ticket"].as_str().unwrap().starts_with("mmct_"));
    assert_eq!(issued["person_id"], Value::Null);
    assert_eq!(issued["whole_task"], true);
    assert_eq!(
        issued["usage"],
        "malakt-mahoz redeem <ticket> --message \"完了報告\""
    );
    assert_eq!(
        run(&mut store, "revoke_tickets", json!({"task_id": task})),
        json!({"revoked": 1})
    );
    assert_eq!(
        run(&mut store, "revoke_tickets", json!({"task_id": task})),
        json!({"revoked": 0})
    );
}

#[test]
fn a_new_store_has_no_notices_and_reads_them_all_at_once() {
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(run(&mut store, "list_notices", json!({})), json!([]));
    assert_eq!(
        run(&mut store, "mark_notices_read", json!({})),
        json!({"read": 0})
    );
    assert_eq!(
        run(&mut store, "mark_notices_read", json!({"ids": []})),
        json!({"read": 0})
    );
}

#[test]
fn done_notices_start_on_for_every_role_and_each_task() {
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(
        run(&mut store, "get_done_notices", json!({})),
        json!({
            "enabled": true,
            "muted_people": [],
            "muted_workspaces": [],
            "roles": ["R", "A", "C", "I"],
            "when": "each",
        })
    );
}

#[test]
fn a_new_workspace_has_empty_settings() {
    let mut store = Store::open_in_memory().unwrap();
    let ws = run(&mut store, "create_workspace", json!({"name": "k4pzw8ne"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        run(&mut store, "get_workspace_settings", json!({"id": ws})),
        json!({
            "id": ws,
            "date": null,
            "assignee_ids": [],
            "due": "none",
            "due_days": null,
            "due_date": null,
            "due_time": "",
            "priority": null,
            "categories": [],
            "description": "",
            "link_workspace_ids": [],
            "terminal_dir": "",
        })
    );
}

#[test]
fn a_bot_is_created_and_remembers_and_forgets_facts() {
    let mut store = Store::open_in_memory().unwrap();
    let bot = run(
        &mut store,
        "create_ai_bot",
        json!({"name": "z8gt1sxo", "instructions": "i3dk7rqa"}),
    );
    let id = bot["id"].as_str().unwrap().to_owned();
    assert_eq!(
        bot,
        json!({
            "id": id,
            "name": "z8gt1sxo",
            "instructions": "i3dk7rqa",
            "icon": "bot",
            "color": null,
            "check_in": null,
            "background": null,
            "bubbles": null,
            "main": false,
            "memories": [],
        })
    );
    let remembered = run(
        &mut store,
        "remember_for_bot",
        json!({"bot_id": id, "fact": "f5mw2ybh"}),
    );
    assert_eq!(remembered["memories"], json!(["f5mw2ybh"]));
    let forgotten = run(
        &mut store,
        "forget_for_bot",
        json!({"bot_id": id, "fact": "f5mw2ybh"}),
    );
    assert_eq!(forgotten["memories"], json!([]));
    let painted = run(
        &mut store,
        "update_ai_bot",
        json!({"id": id, "background": "fade:#8E4EC6,#3e63dd"}),
    );
    assert_eq!(painted["background"], "fade:#8e4ec6,#3e63dd");
    let plain = run(
        &mut store,
        "update_ai_bot",
        json!({"id": id, "background": ""}),
    );
    assert_eq!(plain["background"], Value::Null);
    let cute = run(
        &mut store,
        "update_ai_bot",
        json!({
            "id": id,
            "background": "tint:#ffb3d9",
            "bubbles": "bot:fill=#FFE4F0,text=#8a1f5c me:#d6409f",
        }),
    );
    assert_eq!(cute["background"], "tint:#ffb3d9");
    assert_eq!(
        cute["bubbles"],
        "bot:fill=#ffe4f0,text=#8a1f5c me:fill=#d6409f"
    );
    let listed = run(&mut store, "list_ai_bots", json!({}));
    let shown = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["id"] == id.as_str())
        .unwrap();
    assert_eq!(shown["bubbles"], cute["bubbles"]);
    let back = run(
        &mut store,
        "update_ai_bot",
        json!({"id": id, "bubbles": ""}),
    );
    assert_eq!(back["bubbles"], Value::Null);
    assert_eq!(back["background"], "tint:#ffb3d9");
}

#[test]
fn task_and_people_calls_are_summarized_by_what_they_do() {
    let cases = [
        ("move_task", "タスクを移動"),
        ("reorder_tasks", "タスクを並べ替え"),
        ("update_person", "担当者を更新"),
        ("update_comment", "コメントを更新"),
        ("issue_ticket", "完了チケットを発行"),
        ("revoke_tickets", "完了チケットを取り消し"),
        ("list_notices", "通知を取得"),
        ("mark_notices_read", "通知を既読にする"),
        ("get_workspace_settings", "ワークスペースの設定を取得"),
        ("get_done_notices", "完了の通知の設定を取得"),
        ("get_notice_keep", "通知の保存期間を取得"),
    ];
    for (name, text) in cases {
        assert_eq!(summary(name, &json!({})), text, "{name}");
    }
}

fn id_of(value: Value) -> String {
    value["id"].as_str().unwrap().to_owned()
}

#[test]
fn a_reply_is_shown_with_its_task_workspace_and_thread_root() {
    let mut store = Store::open_in_memory().unwrap();
    let ws = id_of(run(
        &mut store,
        "create_workspace",
        json!({"name": "k4pzw8ne"}),
    ));
    let task = id_of(run(
        &mut store,
        "create_task",
        json!({"title": "a1rq6tbm", "workspace_id": ws}),
    ));
    let person = id_of(run(
        &mut store,
        "create_person",
        json!({"name": "q7xkd3fa"}),
    ));
    let root: Value = serde_json::from_str(
        &execute(
            &mut store,
            Some(&person),
            "add_comment",
            &json!({"task_id": task, "body": "r1vk8sem", "review": true}),
        )
        .unwrap(),
    )
    .unwrap();
    let root = id_of(root);
    let reply = id_of(run(
        &mut store,
        "add_comment",
        json!({"task_id": task, "body": "r2pw3nld", "reply_to": root}),
    ));
    let shown = comment_context(&store, &reply).unwrap();
    assert_eq!(shown["body"], "r2pw3nld");
    assert_eq!(shown["author"], Value::Null);
    assert_eq!(shown["reply_to"], root.as_str());
    assert_eq!(shown["link"], format!("malakt-mahoz://comment/{reply}"));
    assert_eq!(
        shown["task"],
        json!({"id": task, "title": "a1rq6tbm", "status": "needs_action", "workspace": "k4pzw8ne"})
    );
    assert_eq!(shown["thread_root"]["id"], root.as_str());
    assert_eq!(shown["thread_root"]["author"], "q7xkd3fa");
    assert_eq!(shown["thread_root"]["review"], true);
    let root_shown = comment_context(&store, &root).unwrap();
    assert_eq!(root_shown["author"], "q7xkd3fa");
    assert_eq!(root_shown["author_id"], person.as_str());
    assert!(root_shown.get("thread_root").is_none());
}

#[test]
fn deleting_people_comments_and_tickets_asks_with_their_names() {
    let mut store = Store::open_in_memory().unwrap();
    let task = new_task(&mut store, "a1rq6tbm");
    let person = id_of(run(
        &mut store,
        "create_person",
        json!({"name": "q7xkd3fa"}),
    ));
    let short = id_of(run(
        &mut store,
        "add_comment",
        json!({"task_id": task, "body": "r2pw3nld\nw8bt2qfy"}),
    ));
    let long = id_of(run(
        &mut store,
        "add_comment",
        json!({"task_id": task, "body": "0123456789012345678901234567890123456789abcdef"}),
    ));
    let ask = |name: &str, args: Value| confirmation_text(&store, name, &args, &Shell::Cmd);
    assert_eq!(
        ask("delete_person", json!({"id": person})),
        "担当者「q7xkd3fa」を削除します。元に戻せません。"
    );
    assert_eq!(
        ask("delete_comment", json!({"id": short})),
        "コメント「r2pw3nld…」を削除します。元に戻せません。"
    );
    assert_eq!(
        ask("delete_comment", json!({"id": long})),
        "コメント「0123456789012345678901234567890123456789…」を削除します。元に戻せません。"
    );
    assert_eq!(
        ask("revoke_tickets", json!({"task_id": task})),
        "タスク「a1rq6tbm」の、使われていない完了チケットをすべて取り消します。元に戻せません。"
    );
    assert_eq!(ask("create_task", json!({})), "create_task を実行します。");
}

#[test]
fn asking_an_agent_names_it_and_lists_the_folder_options_and_prompt() {
    let store = Store::open_in_memory().unwrap();
    let ask = |args: Value| confirmation_text(&store, "run_agent", &args, &Shell::Cmd);
    assert_eq!(
        ask(json!({
            "agent": "codex",
            "prompt": "p1hx6zac",
            "dir": "~/d1mf4oug",
            "options": "-x",
            "session_id": "s1jq9vyt",
        })),
        "Codex に コマンドプロンプト（cmd.exe） で次の作業を頼みます。\nフォルダー: ~/d1mf4oug\nオプション: -x\n前の会話の続きです。\np1hx6zac"
    );
    assert_eq!(
        ask(json!({"agent": "claude", "prompt": "p1hx6zac"})),
        "Claude Code に コマンドプロンプト（cmd.exe） で次の作業を頼みます。\np1hx6zac"
    );
}

#[test]
fn asking_agents_in_parallel_lists_each_job_and_the_tasks_to_make() {
    let mut store = Store::open_in_memory().unwrap();
    let task = new_task(&mut store, "a1rq6tbm");
    let text = confirmation_text(
        &store,
        "run_agents",
        &json!({
            "agent": "claude",
            "jobs": [
                {"title": "j1ng5rku", "prompt": "p1hx6zac"},
                {"title": "j2cy7lte", "prompt": "p2vb0dmw", "agent": "pi", "task_id": task},
            ],
        }),
        &Shell::Cmd,
    );
    assert_eq!(
        text,
        "2 件の作業を、エージェントに コマンドプロンプト（cmd.exe） で並列に頼みます。\n・j1ng5rku（Claude Code）\n・j2cy7lte（pi）\nタスクを 1 件作ります。\n結果は、それぞれのタスクのコメントに書きます。"
    );
}

#[test]
fn rules_of_one_workspace_are_written_under_its_name_in_order() {
    let mut store = Store::open_in_memory().unwrap();
    let ws = id_of(run(
        &mut store,
        "create_workspace",
        json!({"name": "k4pzw8ne"}),
    ));
    let mut ids = Vec::new();
    for (name, body) in [("n1sd4xqo", "b1kz7umt"), ("n2hw0frc", "b2ev6pyl")] {
        ids.push(id_of(run(
            &mut store,
            "create_ai_skill",
            json!({"workspace_id": ws, "name": name, "body": body}),
        )));
    }
    assert_eq!(
        workspace_skills(&store, &[ws.as_str()], skills_room(None)).unwrap(),
        format!(
            "ワークスペース「k4pzw8ne」のスキル\n- n1sd4xqo（ID: {}）: b1kz7umt\n- n2hw0frc（ID: {}）: b2ev6pyl",
            ids[0], ids[1]
        )
    );
}

#[test]
fn reordering_schedule_assignees_keeps_their_roles_and_the_template() {
    let mut store = Store::open_in_memory().unwrap();
    let ws = id_of(run(
        &mut store,
        "create_workspace",
        json!({"name": "k4pzw8ne"}),
    ));
    let made = run(
        &mut store,
        "create_schedule",
        json!({
            "workspace_id": ws,
            "title": "t1gm3zav",
            "schedule": {"unit": "month", "from": "2099-11-28", "time": "09:00"},
            "assignees": [
                {"person": "p1xb8rwe", "roles": ["R", "A"]},
                {"person": "p2yt5nck", "roles": ["C"]},
            ],
            "estimate": "1日3時間",
        }),
    );
    assert_eq!(made["estimate"], "1日3時間");
    let first = made["assignee_ids"][0].as_str().unwrap().to_owned();
    let second = made["assignee_ids"][1].as_str().unwrap().to_owned();
    let changed = run(
        &mut store,
        "update_schedule",
        json!({"id": made["id"], "assignees": [{"person": "p2yt5nck"}, {"person": "p1xb8rwe"}]}),
    );
    assert_eq!(
        changed["assignees"],
        json!([
            {"person_id": second, "roles": ["C"]},
            {"person_id": first, "roles": ["R", "A"]},
        ])
    );
    assert_eq!(changed["title"], "t1gm3zav");
    assert_eq!(changed["estimate"], "1日3時間");
}

#[test]
fn time_stats_are_split_by_person_with_open_estimates() {
    let mut store = Store::open_in_memory().unwrap();
    let person = id_of(run(
        &mut store,
        "create_person",
        json!({"name": "q7xkd3fa"}),
    ));
    let done = id_of(run(
        &mut store,
        "create_task",
        json!({"title": "a1rq6tbm", "estimate": "2時間"}),
    ));
    run(
        &mut store,
        "set_assignee",
        json!({"task_id": done, "person": "q7xkd3fa", "roles": ["R"]}),
    );
    run(
        &mut store,
        "create_task",
        json!({"title": "b2hs7ucn", "estimate": "1時間"}),
    );
    run(
        &mut store,
        "update_task",
        json!({"id": done, "status": "completed"}),
    );
    let stats = run(&mut store, "get_time_stats", json!({"period": "all"}));
    assert_eq!(stats["period"], "all");
    assert_eq!(stats["total"]["done"], 1);
    assert_eq!(stats["total"]["within_estimate"], 1);
    assert_eq!(stats["total"]["open"], 1);
    assert_eq!(stats["total"]["open_estimate"], "1時間");
    let rows = stats["by_person"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["person_id"], person.as_str());
    assert_eq!(rows[0]["name"], "q7xkd3fa");
    assert_eq!(rows[0]["done"], 1);
    assert_eq!(rows[0]["open_estimate"], Value::Null);
    assert_eq!(rows[1]["person_id"], Value::Null);
    assert_eq!(rows[1]["name"], Value::Null);
    assert_eq!(rows[1]["open"], 1);
    assert_eq!(rows[1]["open_estimate"], "1時間");
}

#[test]
fn a_bot_check_in_is_listed_as_unread_and_read_by_its_id() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .add_bot_check_in_notice("h5ns2gdu", "e7wl4qbz", "c3fo9mki", "d8pa1vty")
        .unwrap();
    let list = run(&mut store, "list_notices", json!({"limit": 10}));
    let rows = list.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["text"], "h5ns2gdu");
    assert_eq!(rows[0]["excerpt"], "e7wl4qbz");
    assert_eq!(rows[0]["task_id"], Value::Null);
    assert_eq!(rows[0]["unread"], true);
    let id = rows[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        run(&mut store, "mark_notices_read", json!({"ids": [id]})),
        json!({"read": 1})
    );
    assert_eq!(
        run(&mut store, "list_notices", json!({}))[0]["unread"],
        false
    );
}

#[test]
fn a_folder_starting_with_the_home_mark_is_under_the_home_folder() {
    let home = dirs::home_dir().unwrap();
    assert_eq!(
        malakt_ai::tools::expand_dir(" ~/f4ka8rnu "),
        home.join("f4ka8rnu")
    );
    assert_eq!(malakt_ai::tools::expand_dir("~"), home);
    assert_eq!(
        malakt_ai::tools::expand_dir("/f4ka8rnu"),
        std::path::PathBuf::from("/f4ka8rnu")
    );
}

#[test]
fn notification_rules_are_made_changed_listed_and_deleted() {
    let mut store = Store::open_in_memory().unwrap();
    let made = run(
        &mut store,
        "create_catch_rule",
        json!({"name": "q7xk2mvp", "app": "^r4tn$", "text": "w8dz", "skip": "x5gt", "instruction": "吾輩は猫である"}),
    );
    assert_eq!(made["name"], "q7xk2mvp");
    assert_eq!(made["app"], "^r4tn$");
    assert_eq!(made["text"], "w8dz");
    assert_eq!(made["skip"], "x5gt");
    assert_eq!(made["instruction"], "吾輩は猫である");
    assert_eq!(made["enabled"], true);
    let id = made["id"].as_str().unwrap().to_owned();

    let changed = run(
        &mut store,
        "update_catch_rule",
        json!({"id": id, "enabled": false, "text": "c6ni"}),
    );
    assert_eq!(changed["enabled"], false);
    assert_eq!(changed["text"], "c6ni");
    assert_eq!(changed["app"], "^r4tn$");
    assert_eq!(
        run(&mut store, "list_catch_rules", json!({})),
        json!([changed])
    );

    let wrong = execute(
        &mut store,
        None,
        "create_catch_rule",
        &json!({"name": "g7hu", "text": "("}),
    )
    .unwrap_err();
    assert!(
        wrong.contains("一致の正規表現「(」が正しくありません"),
        "{wrong}"
    );
    assert_eq!(store.catch_rules().unwrap().len(), 1);

    assert_eq!(
        run(&mut store, "delete_catch_rule", json!({"id": id})),
        json!({"deleted": id})
    );
    assert!(store.catch_rules().unwrap().is_empty());
}

#[test]
fn notification_rule_calls_are_summarized() {
    assert_eq!(
        summary("create_catch_rule", &json!({"name": "q7xk2mvp"})),
        "外部通知のルールを追加: q7xk2mvp"
    );
    assert_eq!(
        summary("list_catch_rules", &json!({})),
        "外部通知のルールを取得"
    );
    assert_eq!(
        summary("update_catch_rule", &json!({})),
        "外部通知のルールを変更"
    );
    assert_eq!(
        summary("delete_catch_rule", &json!({})),
        "外部通知のルールを削除"
    );
}

#[test]
fn a_skill_in_another_distro_is_copied_for_the_agent() {
    use malakt_ai::shell::Shell;
    use malakt_core::folders::{self, Home, Wsl};
    let home = tempfile::tempdir().unwrap();
    let mut store = Store::open_in_memory().unwrap();
    for skill in store.ai_skills(None).unwrap() {
        store.delete_ai_skill(&skill.id).unwrap();
    }
    let dir = home
        .path()
        .join(folders::AGENTS)
        .join("skills")
        .join("q7xk2m");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), "吾輩は猫である。").unwrap();
    let mut far = Home::at(home.path());
    far.wsl = Some(Wsl {
        distro: "t4hz9w".into(),
        home: "/home/k3vn8r".into(),
    });
    store.put_folder_skills(folders::read(&[far]));
    let root = std::path::Path::new("w3n8c5");
    let given = |distro: &str| {
        let shell = Shell::Wsl {
            distro: distro.into(),
        };
        malakt_ai::tools::agent_skills(&store, malakt_ai::agent::Cli::Claude, &shell, &[], root)
            .unwrap()
    };
    let same = given("t4hz9w");
    assert!(same.text.contains("/home/k3vn8r/"), "{}", same.text);
    assert!(same.files.is_empty());
    let other = given("h3nd8wzr");
    assert!(!other.text.contains("/home/k3vn8r/"), "{}", other.text);
    assert_eq!(other.files.len(), 1);
    assert!(other.files[0].1.contains("吾輩は猫である。"));
    let name = other.files[0].0.file_name().unwrap();
    assert_eq!(name, "folder-q7xk2m.md");
}

#[test]
fn an_artifact_is_edited_twice_restored_to_its_first_version_and_listed_under_its_task() {
    let mut store = Store::open_in_memory().unwrap();
    let task = new_task(&mut store, "t8wy3hgk");
    let made = run(
        &mut store,
        "create_artifact",
        json!({"title": "r5ke2nsd", "kind": "html", "content": "<p>m2dc7pzv</p>", "task_id": task}),
    );
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(made["task_id"], task.as_str());
    run(
        &mut store,
        "update_artifact",
        json!({"id": id, "content": "<p>f6xj9qlr</p>"}),
    );
    run(
        &mut store,
        "update_artifact",
        json!({"id": id, "content": "<p>b4ts1vwo</p>"}),
    );
    let latest = run(&mut store, "get_artifact", json!({"id": id}));
    assert_eq!(latest["content"], "<p>b4ts1vwo</p>");
    let versions = run(&mut store, "list_artifact_versions", json!({"id": id}));
    let numbers: Vec<i64> = versions
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["n"].as_i64().unwrap())
        .collect();
    assert_eq!(numbers.len(), 3);
    let first = *numbers.last().unwrap();
    let restored = run(
        &mut store,
        "restore_artifact_version",
        json!({"id": id, "revision": first}),
    );
    assert_eq!(restored["restored"], first);
    let back = run(&mut store, "get_artifact", json!({"id": id}));
    assert_eq!(back["content"], "<p>m2dc7pzv</p>");
    let under_task = run(&mut store, "list_artifacts", json!({"task_id": task}));
    assert_eq!(under_task.as_array().unwrap().len(), 1);
    assert_eq!(under_task[0]["id"], id.as_str());
}

#[test]
fn a_settled_review_opens_again_with_a_reply_and_the_thread_reads_back_in_order_with_the_task() {
    let mut store = Store::open_in_memory().unwrap();
    let task = new_task(&mut store, "d7nk4qxw");
    let root = id_of(run(
        &mut store,
        "add_comment",
        json!({"task_id": task, "body": "z3bt8hmr", "review": true}),
    ));
    let settle = |store: &mut Store, resolved: bool| {
        run(
            store,
            "update_comment",
            json!({"id": root, "resolved": resolved}),
        )["resolved"]
            .clone()
    };
    assert_eq!(settle(&mut store, true), true);
    let reply = id_of(run(
        &mut store,
        "add_comment",
        json!({"task_id": task, "body": "p6vj1fsc", "reply_to": root}),
    ));
    let thread = |store: &mut Store| -> Vec<(String, bool)> {
        run(store, "get_task", json!({"id": task}))["comments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                (
                    c["id"].as_str().unwrap().to_owned(),
                    c["resolved"].as_bool().unwrap(),
                )
            })
            .collect()
    };
    let open = [(root.clone(), false), (reply.clone(), false)];
    assert_eq!(thread(&mut store), open);
    assert_eq!(settle(&mut store, true), true);
    run(
        &mut store,
        "update_task",
        json!({"id": task, "status": "completed"}),
    );
    assert_eq!(thread(&mut store), [(root.clone(), true), (reply, false)]);
    let done = run(&mut store, "get_task", json!({"id": task}));
    assert_eq!(done["status"], "completed");
}
