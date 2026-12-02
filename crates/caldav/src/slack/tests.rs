use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::*;
use crate::testkit::App;

const LIST: &str = "F0LIST0001";

fn schema(with_status: bool) -> Value {
    let mut cols = vec![
        json!({"id": "Col1", "key": "name", "name": "Name", "type": "text", "is_primary_column": true}),
        json!({"id": "Col2", "key": "todo_completed", "name": "Completed", "type": "todo_completed"}),
        json!({"id": "Col3", "key": "todo_assignee", "name": "Assignee", "type": "todo_assignee"}),
        json!({"id": "Col4", "key": "todo_due_date", "name": "Due date", "type": "todo_due_date"}),
        json!({"id": "Col6", "key": "priority", "name": "Priority", "type": "select", "options": {"choices": [
            {"value": "high", "label": "High"}, {"value": "medium", "label": "Medium"}, {"value": "low", "label": "Low"}]}}),
        json!({"id": "Col7", "key": "tags", "name": "Tags", "type": "multi_select", "options": {"choices": [
            {"value": "venue", "label": "会場"}, {"value": "pr", "label": "会に"}]}}),
        json!({"id": "Col8", "key": "notes", "name": "Notes", "type": "rich_text"}),
        json!({"id": "Col9", "key": "start", "name": "Start date", "type": "date"}),
    ];
    if with_status {
        cols.push(json!({"id": "Col5", "key": "status", "name": "Status", "type": "select", "options": {"choices": [
            {"value": "not_started", "label": "Not started"},
            {"value": "in_progress", "label": "In progress"},
            {"value": "done", "label": "Done"}]}}));
    }
    Value::Array(cols)
}

struct Fake {
    with_status: bool,
    items: BTreeMap<String, BTreeMap<String, Value>>,
    stamps: BTreeMap<String, u64>,
    calls: Vec<String>,
    clock: u64,
    next: u32,
    refuse: Option<(&'static str, &'static str)>,
}

fn user(id: &str) -> Value {
    match id {
        "U1" => {
            json!({"id": "U1", "name": "phj6yuzl", "profile": {"display_name": "phj6yuzl", "email": "Phj6yuzl@ij8nrifm.example"}})
        }
        "U2" => {
            json!({"id": "U2", "name": "g6lrz0o8", "profile": {"display_name": "", "real_name": "mjqq5dfm"}})
        }
        _ => Value::Null,
    }
}

impl Fake {
    fn new(with_status: bool) -> Self {
        Fake {
            with_status,
            items: BTreeMap::new(),
            stamps: BTreeMap::new(),
            calls: Vec::new(),
            clock: 1_796_000_000,
            next: 0,
            refuse: None,
        }
    }

    fn add(&mut self, title: &str, cells: Value) -> String {
        self.next += 1;
        let id = format!("Rec{:04}", self.next);
        let mut fields = BTreeMap::new();
        fields.insert("Col1".to_owned(), json!({"rich_text": rich(title)}));
        self.items.insert(id.clone(), fields);
        self.set(&id, &cells);
        id
    }

    fn set(&mut self, id: &str, cells: &Value) {
        let fields = self.items.get_mut(id).unwrap();
        for c in cells.as_array().unwrap() {
            let col = c["column_id"].as_str().unwrap().to_owned();
            let mut v = c.as_object().unwrap().clone();
            v.remove("column_id");
            v.remove("row_id");
            let empty = v.values().all(|x| x.as_array().is_some_and(Vec::is_empty));
            if empty {
                fields.remove(&col);
            } else {
                fields.insert(col, Value::Object(v));
            }
        }
        self.clock += 1;
        self.stamps.insert(id.to_owned(), self.clock);
    }

    fn list_info(&self) -> Value {
        json!({"id": LIST, "name": "権力", "list_metadata": {"schema": schema(self.with_status)}})
    }

    fn item(&self, id: &str) -> Value {
        let cols = schema(self.with_status);
        let fields: Vec<Value> = self.items[id]
            .iter()
            .map(|(col, v)| {
                let key = cols
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|c| c["id"] == json!(col))
                    .map(|c| c["key"].clone())
                    .unwrap_or(Value::Null);
                let mut f = v.as_object().unwrap().clone();
                f.insert("column_id".into(), json!(col));
                f.insert("key".into(), key);
                if let Some(r) = v.get("rich_text") {
                    f.insert("text".into(), json!(plain(r)));
                }
                Value::Object(f)
            })
            .collect();
        json!({"id": id, "list_id": LIST, "updated_timestamp": self.stamps[id].to_string(), "fields": fields})
    }
}

fn arg<'a>(args: &'a [(&str, String)], key: &str) -> Option<&'a str> {
    args.iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.as_str())
}

impl Cli for Fake {
    fn call(&mut self, method: &str, args: &[(&str, String)]) -> Result<String, String> {
        self.calls.push(method.to_owned());
        if let Some((m, code)) = self.refuse {
            if m == method {
                return Ok(json!({"ok": false, "error": code}).to_string());
            }
        }
        let list_ok = |args: &[(&str, String)]| arg(args, "list_id") == Some(LIST);
        let v = match method {
            "auth.test" => json!({"ok": true, "user_id": "U1", "user": "phj6yuzl", "team_id": "T1",
                                  "team": "V45vilpg", "url": "https://v45vilpg.slack.com/"}),
            "users.info" => match user(arg(args, "user").unwrap()) {
                Value::Null => json!({"ok": false, "error": "user_not_found"}),
                u => json!({"ok": true, "user": u}),
            },
            _ if !list_ok(args) => json!({"ok": false, "error": "list_not_found"}),
            "slackLists.items.list" => {
                let limit: usize = arg(args, "limit").unwrap().parse().unwrap();
                let ids: Vec<&String> = self.items.keys().collect();
                let start: usize = arg(args, "cursor").map_or(0, |c| c.parse().unwrap());
                let take = limit.min(2);
                let page: Vec<Value> = ids
                    .iter()
                    .skip(start)
                    .take(take)
                    .map(|i| self.item(i))
                    .collect();
                let next = if start + take < ids.len() && limit > 1 {
                    (start + take).to_string()
                } else {
                    String::new()
                };
                let mut v =
                    json!({"ok": true, "items": page, "response_metadata": {"next_cursor": next}});
                if arg(args, "include_list") == Some("true") {
                    v["list"] = self.list_info();
                }
                v
            }
            "slackLists.items.info" => match self.items.contains_key(arg(args, "id").unwrap()) {
                true => json!({"ok": true, "list": self.list_info(),
                               "record": self.item(arg(args, "id").unwrap()), "subtasks": []}),
                false => json!({"ok": false, "error": "record_not_found"}),
            },
            "slackLists.items.create" => {
                let cells: Value =
                    serde_json::from_str(arg(args, "initial_fields").unwrap()).unwrap();
                self.next += 1;
                let id = format!("Rec{:04}", self.next);
                self.items.insert(id.clone(), BTreeMap::new());
                self.set(&id, &cells);
                json!({"ok": true, "item": self.item(&id)})
            }
            "slackLists.items.update" => {
                let cells: Value = serde_json::from_str(arg(args, "cells").unwrap()).unwrap();
                let row = cells[0]["row_id"].as_str().unwrap().to_owned();
                assert!(cells
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|c| c["row_id"] == json!(row)));
                if !self.items.contains_key(&row) {
                    json!({"ok": false, "error": "row_not_found"})
                } else {
                    self.set(&row, &cells);
                    json!({"ok": true})
                }
            }
            "slackLists.items.delete" => match self.items.remove(arg(args, "id").unwrap()) {
                Some(_) => json!({"ok": true}),
                None => json!({"ok": false, "error": "record_not_found"}),
            },
            _ => json!({"ok": false, "error": "unknown_method"}),
        };
        Ok(format!("warn: profile\n{v}\n"))
    }
}

fn bridge(fake: Fake) -> Bridge<Slack<Fake>> {
    Bridge::new(Slack::new(fake), crate::testkit::zone())
}

fn fake(b: &mut Bridge<Slack<Fake>>) -> &mut Fake {
    b.service.cli()
}

fn app() -> App {
    App::at(&format!("{LIST}/"))
}

fn field<'a>(f: &'a Fake, id: &str, col: &str) -> Option<&'a Value> {
    f.items[id].get(col)
}

fn person(uri: &str, name: &str) -> Attendee {
    Attendee {
        uri: uri.into(),
        name: name.into(),
        role: "R".into(),
        done: false,
    }
}

#[test]
fn items_come_in() {
    let mut f = Fake::new(true);
    let a = f.add(
        "ために諸国民と",
        json!([
            {"column_id": "Col5", "select": ["in_progress"]},
            {"column_id": "Col6", "select": ["high"]},
            {"column_id": "Col4", "date": ["2026-12-01"]},
            {"column_id": "Col9", "date": ["2026-11-30"]},
            {"column_id": "Col3", "user": ["U1", "U2"]},
            {"column_id": "Col7", "select": ["venue"]},
            {"column_id": "Col8", "rich_text": rich("わが\n100 人")},
        ]),
    );
    f.add(
        "めに諸国民と",
        json!([{"column_id": "Col2", "checkbox": true}, {"column_id": "Col6", "select": ["low"]}]),
    );
    f.add("崇高な理想", json!([]));
    let mut server = bridge(f);
    let mut app = app();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(app.tasks.len(), 3);
    let (_, venue) = app.task("ために諸国民と");
    assert_eq!(venue.status, "IN-PROCESS");
    assert_eq!(venue.priority, 2);
    assert_eq!(venue.due.as_deref(), Some("2026-12-01"));
    assert_eq!(venue.start.as_deref(), Some("2026-11-30"));
    assert_eq!(venue.body, "わが\n100 人");
    assert_eq!(venue.categories, vec!["会場"]);
    let who: Vec<(&str, &str)> = venue
        .attendees
        .iter()
        .map(|a| (a.uri.as_str(), a.name.as_str()))
        .collect();
    assert_eq!(
        who,
        [
            ("mailto:phj6yuzl@ij8nrifm.example", "phj6yuzl"),
            ("urn:slack:user:U2", "mjqq5dfm")
        ]
    );
    assert_eq!(
        venue.url.as_deref(),
        Some(format!("https://v45vilpg.slack.com/lists/T1/{LIST}?record_id={a}").as_str())
    );
    let (_, flyer) = app.task("めに諸国民と");
    assert_eq!(flyer.status, "COMPLETED");
    assert_eq!(flyer.priority, 9);
    let (_, names) = app.task("崇高な理想");
    assert_eq!(names.status, "NEEDS-ACTION");
    assert_eq!(names.priority, 0);
    assert!(
        fake(&mut server)
            .calls
            .iter()
            .filter(|c| *c == "slackLists.items.list")
            .count()
            >= 3
    );
}

#[test]
fn local_changes_go_to_slack() {
    let mut f = Fake::new(true);
    let a = f.add(
        "ために諸国民と",
        json!([{"column_id": "Col3", "user": ["U1"]}, {"column_id": "Col7", "select": ["venue"]},
               {"column_id": "Col4", "date": ["2026-12-03"]}]),
    );
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    {
        let (_, t) = app.task("ために諸国民と");
        t.summary = "信義に信頼して".into();
        t.status = "COMPLETED".into();
        t.due = Some("2026-12-01 10:30".into());
        t.start = None;
        t.priority = 1;
        t.categories = vec!["会場".into(), "新規".into()];
        t.body = "ることの".into();
        t.attendees.push(person("urn:slack:user:U2", "mjqq5dfm"));
        t.attendees
            .push(person("mailto:guest@ij8nrifm.example", "による"));
        t.settle();
    }
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let f = fake(&mut server);
    assert_eq!(
        plain(&field(f, &a, "Col1").unwrap()["rich_text"]),
        "信義に信頼して"
    );
    assert_eq!(field(f, &a, "Col2").unwrap()["checkbox"], json!(true));
    assert_eq!(field(f, &a, "Col5").unwrap()["select"], json!(["done"]));
    assert_eq!(field(f, &a, "Col4").unwrap()["date"], json!(["2026-12-01"]));
    assert_eq!(field(f, &a, "Col6").unwrap()["select"], json!(["high"]));
    assert_eq!(field(f, &a, "Col7").unwrap()["select"], json!(["venue"]));
    assert_eq!(field(f, &a, "Col3").unwrap()["user"], json!(["U1", "U2"]));
    assert_eq!(
        plain(&field(f, &a, "Col8").unwrap()["rich_text"]),
        "ることの"
    );
    let (_, t) = app.task("信義に信頼して");
    assert_eq!(t.due.as_deref(), Some("2026-12-01 10:30"));
    assert_eq!(t.categories, vec!["会場", "新規"]);
    assert_eq!(t.attendees.len(), 3);
    assert_eq!(t.status, "COMPLETED");
    let before = fake(&mut server).calls.len();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!fake(&mut server).calls[before..]
        .iter()
        .any(|c| c.ends_with(".update") || c.ends_with(".create") || c.ends_with(".delete")));
    app.task("信義に信頼して").1.due = None;
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(field(fake(&mut server), &a, "Col4").is_none());
}

#[test]
fn new_items_are_made_and_deleted_items_stay_in_slack() {
    let mut f = Fake::new(true);
    let old = f.add("ないやうにす", json!([]));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let made = app.add("生存を保持しよ");
    {
        let t = app.tasks.get_mut(&made).unwrap();
        t.status = "IN-PROCESS".into();
        t.due = Some("2026-12-02".into());
        t.attendees
            .push(person("mailto:phj6yuzl@ij8nrifm.example", "phj6yuzl"));
    }
    let (old_key, _) = app.task("ないやうにす");
    app.tasks.remove(&old_key);
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let f = fake(&mut server);
    assert!(f.items.contains_key(&old));
    let (id, _) = f
        .items
        .iter()
        .find(|(_, v)| plain(&v["Col1"]["rich_text"]) == "生存を保持しよ")
        .unwrap();
    let id = id.clone();
    assert_eq!(
        field(f, &id, "Col5").unwrap()["select"],
        json!(["in_progress"])
    );
    assert_eq!(
        field(f, &id, "Col4").unwrap()["date"],
        json!(["2026-12-02"])
    );
    assert_eq!(field(f, &id, "Col3").unwrap()["user"], json!(["U1"]));
    assert!(field(f, &id, "Col6").is_none());
    let (_, t) = app.task("生存を保持しよ");
    assert_eq!(t.status, "IN-PROCESS");
    assert!(t
        .url
        .as_deref()
        .unwrap()
        .ends_with(&format!("?record_id={id}")));
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!app.tasks.values().any(|t| t.summary == "ないやうにす"));
}

#[test]
fn slack_changes_come_in() {
    let mut f = Fake::new(true);
    let a = f.add("めに諸国民と", json!([]));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    fake(&mut server).set(
        &a,
        &json!([{"column_id": "Col1", "rich_text": rich("と決意し 500 念願し")},
                {"column_id": "Col6", "select": ["high"]}]),
    );
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let (_, t) = app.task("と決意し 500 念願し");
    assert_eq!(t.priority, 2);
    fake(&mut server).items.remove(&a);
    app.sync(&mut server);
    assert!(app.tasks.is_empty());
}

#[test]
fn a_list_with_only_the_check_keeps_in_progress_and_cancelled() {
    let mut f = Fake::new(false);
    let a = f.add("ために諸国民と", json!([]));
    let b = f.add("めに諸国民と", json!([]));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    app.task("ために諸国民と").1.status = "IN-PROCESS".into();
    app.task("めに諸国民と").1.status = "CANCELLED".into();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let f = fake(&mut server);
    assert!(field(f, &a, "Col2").is_none());
    assert_eq!(field(f, &b, "Col2").unwrap()["checkbox"], json!(true));
    assert_eq!(app.task("ために諸国民と").1.status, "IN-PROCESS");
    assert_eq!(app.task("めに諸国民と").1.status, "CANCELLED");
    let before = fake(&mut server).calls.len();
    app.sync(&mut server);
    assert!(!fake(&mut server).calls[before..]
        .iter()
        .any(|c| c.ends_with(".update")));
}

#[test]
fn lists_are_found_from_the_urls() {
    assert_eq!(
        list_ids(&format!(
            "https://v45vilpg.slack.com/lists/T1/{LIST}?view=1  F0LIST0002,{LIST}"
        ))
        .unwrap(),
        vec![LIST.to_owned(), "F0LIST0002".to_owned()]
    );
    assert!(list_ids("https://svupl5k5.example/lists/T1/F0LIST0001")
        .unwrap_err()
        .contains("svupl5k5.example"));
    assert!(list_ids("  ").is_err());
    let url = account_url(&[LIST.to_owned()]);
    assert!(is_slack(&url));
    assert_eq!(lists_of(&url), vec![LIST]);
    let found = discover(&url, Fake::new(true)).unwrap();
    assert_eq!(found.base, url);
    assert_eq!(found.user.as_deref(), Some("phj6yuzl"));
    assert_eq!(
        found.addresses,
        ["mailto:phj6yuzl@ij8nrifm.example", "urn:slack:user:U1"]
    );
    assert_eq!(found.calendars.len(), 1);
    assert_eq!(found.calendars[0].href, format!("{LIST}/"));
    assert_eq!(found.calendars[0].name, "権力");
    let e = discover(&account_url(&["F0NOTHERE1".to_owned()]), Fake::new(true)).unwrap_err();
    assert!(
        e.contains("F0NOTHERE1") && e.contains("list_not_found"),
        "{e}"
    );
}

#[test]
fn refusals_say_what_is_missing() {
    let mut f = Fake::new(true);
    f.add("ために諸国民と", json!([]));
    f.refuse = Some(("slackLists.items.update", "missing_scope"));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    app.task("ために諸国民と").1.summary = "信義に信頼して".into();
    let out = app.sync(&mut server);
    assert_eq!(out.errors.len(), 1);
    assert!(out.errors[0].contains("missing_scope"), "{:?}", out.errors);
    assert_eq!(app.task("信義に信頼して").1.summary, "信義に信頼して");
    let e = Missing.call("auth.test", &[]).unwrap_err();
    assert!(e.contains("Slack CLI"));
}

#[test]
fn an_item_moved_to_another_workspace_is_deleted_and_one_item_can_be_read_alone() {
    let mut f = Fake::new(true);
    let a = f.add("国政は", json!([]));
    let b = f.add("国民の厳粛な信託", json!([]));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let got = crate::Server::get(&mut server, &format!("{LIST}/{b}"))
        .unwrap()
        .unwrap();
    assert_eq!(got.href, format!("{LIST}/{b}"));
    assert!(got.ics.contains("SUMMARY:国民の厳粛な信託"), "{}", got.ics);
    let key = app.task("国政は").0;
    app.tasks.remove(&key);
    app.moved.insert(key);
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!fake(&mut server).items.contains_key(&a));
    assert!(fake(&mut server).items.contains_key(&b));
}

#[test]
fn the_installed_cli_finds_and_connects_the_lists() {
    install(|| Box::new(Fake::new(true)));
    let url = account_url(&[LIST.into()]);
    let found = discover_installed(&url).unwrap();
    assert_eq!(found.base, url);
    assert_eq!(found.calendars.len(), 1);
    assert_eq!(found.calendars[0].href, format!("{LIST}/"));
    let mut server = connect(&url);
    let made = crate::Server::create(
        &mut server,
        &format!("{LIST}/new"),
        &crate::ical::build(
            "uid-q7xk2mvp",
            &{
                let mut f = Fields::empty();
                f.summary = "日本国民は".into();
                f
            },
            &jiff::tz::TimeZone::UTC,
            jiff::Timestamp::UNIX_EPOCH,
        ),
    )
    .unwrap();
    assert!(
        made.href.starts_with(&format!("{LIST}/Rec")),
        "{}",
        made.href
    );
    match crate::Server::changes(&mut server, &format!("{LIST}/"), None).unwrap() {
        crate::Changes::Full { all } => assert_eq!(all.len(), 1),
        other => panic!("{other:?}"),
    }
}
