use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::*;
use crate::testkit::{zone, App};

const LIST: &str = "901";

struct Fake {
    tasks: BTreeMap<String, Value>,
    calls: Vec<String>,
    bodies: Vec<Value>,
    clock: u64,
    next: u32,
}

const STATUSES: &[(&str, &str)] = &[
    ("to do", "open"),
    ("in progress", "custom"),
    ("review", "custom"),
    ("complete", "done"),
    ("cancelled", "closed"),
];
const USERS: &[(u64, &str, &str)] = &[
    (7, "phj6yuzl", "Phj6yuzl@ij8nrifm.example"),
    (8, "g6lrz0o8", ""),
];

fn unescape(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            out.push(u8::from_str_radix(&text[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn user(id: u64) -> Value {
    let (id, name, email) = USERS.iter().find(|u| u.0 == id).copied().unwrap();
    json!({"id": id, "username": name, "email": if email.is_empty() { Value::Null } else { json!(email) }})
}

impl Fake {
    fn new() -> Self {
        Fake {
            tasks: BTreeMap::new(),
            calls: Vec::new(),
            bodies: Vec::new(),
            clock: 1_764_000_000_000,
            next: 0,
        }
    }

    fn tick(&mut self) -> String {
        self.clock += 1000;
        self.clock.to_string()
    }

    fn add(&mut self, name: &str, extra: Value) -> String {
        self.next += 1;
        let id = format!("86c{:04}", self.next);
        let mut task = json!({
            "id": id, "name": name, "description": "", "text_content": "",
            "status": {"status": "to do", "type": "open", "orderindex": 0},
            "priority": null, "due_date": null, "due_date_time": false,
            "start_date": null, "start_date_time": false, "time_estimate": null,
            "parent": null, "assignees": [], "tags": [],
            "url": format!("https://app.clickup.com/t/{id}"),
            "list": {"id": LIST}, "date_updated": self.tick(),
        });
        self.apply(&mut task, &extra);
        self.tasks.insert(id.clone(), task);
        id
    }

    fn apply(&self, task: &mut Value, changes: &Value) {
        for (k, v) in changes.as_object().unwrap() {
            match k.as_str() {
                "status" => {
                    let s = STATUSES.iter().find(|s| json!(s.0) == *v).unwrap();
                    task["status"] = json!({"status": s.0, "type": s.1});
                }
                "priority" if v.is_null() => task["priority"] = Value::Null,
                "priority" => task["priority"] = json!({"id": v.as_u64().unwrap().to_string()}),
                "due_date" | "start_date" if !v.is_null() => {
                    task[k] = json!(v.as_i64().unwrap().to_string())
                }
                "time_estimate" => task[k] = v.clone(),
                "assignees" if v.is_array() => {
                    task["assignees"] = json!(v
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|i| user(i.as_u64().unwrap()))
                        .collect::<Vec<_>>())
                }
                "assignees" => {
                    let mut now: Vec<u64> = task["assignees"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|u| u["id"].as_u64().unwrap())
                        .collect();
                    now.retain(|i| !v["rem"].as_array().unwrap().contains(&json!(i)));
                    now.extend(
                        v["add"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|i| i.as_u64().unwrap()),
                    );
                    task["assignees"] = json!(now.into_iter().map(user).collect::<Vec<_>>());
                }
                "tags" => {
                    task["tags"] = json!(v
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|t| json!({"name": t.as_str().unwrap().to_lowercase()}))
                        .collect::<Vec<_>>())
                }
                _ => task[k] = v.clone(),
            }
        }
    }
}

impl Transport for Fake {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value), String> {
        self.calls.push(format!("{method} {path}"));
        if let Some(b) = body {
            self.bodies.push(b.clone());
        }
        let bare = path.split('?').next().unwrap_or(path);
        let parts: Vec<&str> = bare.split('/').collect();
        match (method, parts.as_slice()) {
            ("GET", ["user"]) => Ok((200, json!({"user": user(7)}))),
            ("GET", ["team"]) => Ok((200, json!({"teams": [{"id": "t1", "name": "チーム"}]}))),
            ("GET", ["team", "t1", "space"]) => {
                Ok((200, json!({"spaces": [{"id": "s1", "name": "イベント"}]})))
            }
            ("GET", ["space", "s1", "folder"]) => Ok((
                200,
                json!({"folders": [{"id": "f1", "name": "12 月", "lists": [{"id": LIST, "name": "権力"}]}]}),
            )),
            ("GET", ["space", "s1", "list"]) => {
                Ok((200, json!({"lists": [{"id": "902", "name": "メモ"}]})))
            }
            ("GET", ["list", l]) if *l == LIST => Ok((
                200,
                json!({"id": LIST, "statuses": STATUSES.iter().enumerate().map(|(i, (n, t))| json!({"status": n, "type": t, "orderindex": i})).collect::<Vec<_>>()}),
            )),
            ("GET", ["list", l, "member"]) if *l == LIST => {
                Ok((200, json!({"members": [user(7), user(8)]})))
            }
            ("GET", ["list", l, "task"]) if *l == LIST => {
                let page: usize = path
                    .split("page=")
                    .nth(1)
                    .unwrap()
                    .split('&')
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap();
                let all: Vec<Value> = self.tasks.values().cloned().collect();
                let got: Vec<Value> = all.iter().skip(page * 100).take(100).cloned().collect();
                let last = (page + 1) * 100 >= all.len();
                Ok((200, json!({"tasks": got, "last_page": last})))
            }
            ("POST", ["list", l, "task"]) if *l == LIST => {
                let b = body.unwrap().clone();
                let id = self.add("", b);
                Ok((200, self.tasks[&id].clone()))
            }
            ("GET", ["task", id]) => match self.tasks.get(*id) {
                Some(t) => Ok((200, t.clone())),
                None => Ok((404, json!({"err": "Task not found"}))),
            },
            ("PUT", ["task", id]) => {
                let id = id.to_string();
                let mut t = self.tasks[&id].clone();
                self.apply(&mut t, body.unwrap());
                t["date_updated"] = json!(self.tick());
                self.tasks.insert(id, t.clone());
                Ok((200, t))
            }
            ("POST", ["task", id, "tag", tag]) => {
                let tag = unescape(tag);
                let t = self.tasks.get_mut(*id).unwrap();
                t["tags"].as_array_mut().unwrap().push(json!({"name": tag}));
                Ok((200, json!({})))
            }
            ("DELETE", ["task", id, "tag", tag]) => {
                let tag = unescape(tag);
                let t = self.tasks.get_mut(*id).unwrap();
                t["tags"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|x| x["name"] != json!(tag));
                Ok((200, json!({})))
            }
            ("DELETE", ["task", id]) => match self.tasks.remove(*id) {
                Some(_) => Ok((204, Value::Null)),
                None => Ok((404, Value::Null)),
            },
            _ => Ok((404, json!({"err": format!("unknown {method} {path}")}))),
        }
    }
}

fn bridge(fake: Fake) -> Bridge<ClickUp<Fake>> {
    Bridge::new(ClickUp::new(fake, zone()), zone())
}

fn fake(b: &mut Bridge<ClickUp<Fake>>) -> &mut Fake {
    b.service.transport()
}

fn app() -> App {
    App::at(&format!("{LIST}/"))
}

const DEC1_1030: i64 = 1_796_088_600_000;
const DEC2: i64 = 1_796_137_200_000;

#[test]
fn tasks_come_in() {
    let mut f = Fake::new();
    let a = f.add(
        "ために諸国民と",
        json!({"status": "in progress", "priority": 2, "due_date": DEC1_1030, "due_date_time": true,
               "start_date": DEC2, "assignees": [7, 8], "tags": ["権力"], "time_estimate": 5_400_000,
               "description": "わが\n100 人\n"}),
    );
    f.add(
        "めに諸国民と",
        json!({"status": "cancelled", "priority": 4, "parent": a}),
    );
    f.add("崇高な理想", json!({"status": "complete", "priority": 3}));
    let mut server = bridge(f);
    let mut app = app();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let (_, venue) = app.task("ために諸国民と");
    assert_eq!(venue.status, "IN-PROCESS");
    assert_eq!(venue.priority, 2);
    assert_eq!(venue.due.as_deref(), Some("2026-12-01 10:30"));
    assert_eq!(venue.start.as_deref(), Some("2026-12-02"));
    assert_eq!(venue.estimate.as_deref(), Some("PT1H30M"));
    assert_eq!(venue.body, "わが\n100 人");
    assert_eq!(venue.categories, vec!["権力"]);
    let uris: Vec<&str> = venue.attendees.iter().map(|a| a.uri.as_str()).collect();
    assert_eq!(
        uris,
        ["mailto:phj6yuzl@ij8nrifm.example", "urn:clickup:user:8"]
    );
    assert_eq!(
        venue.url.as_deref(),
        Some(format!("https://app.clickup.com/t/{a}").as_str())
    );
    let (_, flyer) = app.task("めに諸国民と");
    assert_eq!(flyer.status, "CANCELLED");
    assert_eq!(flyer.priority, 9);
    assert_eq!(flyer.parent.as_deref(), Some(a.as_str()));
    let (_, list) = app.task("崇高な理想");
    assert_eq!(list.status, "COMPLETED");
    assert_eq!(list.priority, 5);
}

#[test]
fn local_changes_go_to_clickup() {
    let mut f = Fake::new();
    let a = f.add(
        "ために諸国民と",
        json!({"tags": ["権力"], "assignees": [7]}),
    );
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    {
        let (_, t) = app.task("ために諸国民と");
        t.summary = "信義に信頼して".into();
        t.status = "COMPLETED".into();
        t.due = Some("2026-12-01 10:30".into());
        t.estimate = Some("P1D".into());
        t.categories = vec!["Venue".into()];
        t.priority = 1;
        t.attendees.push(Attendee {
            uri: "urn:clickup:user:8".into(),
            name: "g6lrz0o8".into(),
            role: "R".into(),
            done: false,
        });
        t.attendees.push(Attendee {
            uri: "mailto:guest@ij8nrifm.example".into(),
            name: "による".into(),
            role: "R".into(),
            done: false,
        });
        t.settle();
    }
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let task = fake(&mut server).tasks[&a].clone();
    assert_eq!(task["name"], json!("信義に信頼して"));
    assert_eq!(task["status"]["status"], json!("complete"));
    assert_eq!(task["due_date"], json!(DEC1_1030.to_string()));
    assert_eq!(task["due_date_time"], json!(true));
    assert_eq!(task["time_estimate"], json!(24 * 60 * 60_000));
    assert_eq!(task["priority"]["id"], json!("2"));
    assert_eq!(task["tags"], json!([{"name": "Venue"}]));
    let ids: Vec<u64> = task["assignees"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids, [7, 8]);
    let (_, t) = app.task("信義に信頼して");
    assert_eq!(t.estimate.as_deref(), Some("P1D"));
    assert_eq!(t.categories, vec!["Venue"]);
    assert_eq!(t.attendees.len(), 3);
    let before = fake(&mut server).calls.len();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!fake(&mut server).calls[before..]
        .iter()
        .any(|c| !c.starts_with("GET")));
}

#[test]
fn new_tasks_are_made_and_deleted_tasks_stay_in_clickup() {
    let mut f = Fake::new();
    let old = f.add("ないやうにす", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let parent = app.add("生存を保持しよ");
    let child = app.add("らす恵沢を確保");
    {
        let t = app.tasks.get_mut(&child).unwrap();
        t.parent = Some(format!("uid-{parent}"));
        t.status = "IN-PROCESS".into();
        t.due = Some("2026-12-02".into());
        t.categories = vec!["行為".into()];
    }
    let (old_key, _) = app.task("ないやうにす");
    app.tasks.remove(&old_key);
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let tasks = &fake(&mut server).tasks;
    assert!(tasks.contains_key(&old));
    let made = tasks
        .values()
        .find(|t| t["name"] == json!("生存を保持しよ"))
        .unwrap();
    let kid = tasks
        .values()
        .find(|t| t["name"] == json!("らす恵沢を確保"))
        .unwrap();
    assert_eq!(kid["parent"], made["id"]);
    assert_eq!(kid["status"]["status"], json!("in progress"));
    assert_eq!(kid["due_date"], json!(DEC2.to_string()));
    assert_eq!(kid["due_date_time"], json!(false));
    assert_eq!(kid["tags"], json!([{"name": "行為"}]));
    assert!(made["priority"].is_null());
    assert_eq!(
        app.task("らす恵沢を確保").1.due.as_deref(),
        Some("2026-12-02")
    );
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!app.tasks.values().any(|t| t.summary == "ないやうにす"));
}

#[test]
fn clickup_changes_come_in() {
    let mut f = Fake::new();
    let a = f.add("ために諸国民と", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let t = fake(&mut server).tasks.get_mut(&a).unwrap();
    t["name"] = json!("信義に信頼して");
    t["status"] = json!({"status": "review", "type": "custom"});
    t["date_updated"] = json!("1764999999999");
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(app.task("信義に信頼して").1.status, "IN-PROCESS");
    fake(&mut server).tasks.get_mut(&a).unwrap()["list"] = json!({"id": "902"});
    app.sync(&mut server);
    assert!(app.tasks.is_empty());
}

#[test]
fn lists_are_found_with_the_token() {
    let mut f = Fake::new();
    let found = discover(&mut f).unwrap();
    assert_eq!(found.base, BASE);
    assert_eq!(found.user.as_deref(), Some("phj6yuzl"));
    assert_eq!(
        found.addresses,
        ["mailto:phj6yuzl@ij8nrifm.example", "urn:clickup:user:7"]
    );
    let names: Vec<(&str, &str)> = found
        .calendars
        .iter()
        .map(|c| (c.href.as_str(), c.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("901/", "イベント / 12 月 / 権力"),
            ("902/", "イベント / メモ")
        ]
    );
}

#[test]
fn many_tasks_are_read_page_by_page() {
    let mut f = Fake::new();
    for i in 0..230 {
        f.add(&format!("タスク {i}"), json!({}));
    }
    let mut server = bridge(f);
    let mut app = app();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(app.tasks.len(), 230);
}

#[test]
fn a_task_moved_to_another_workspace_is_deleted_and_one_task_can_be_read_alone() {
    let mut f = Fake::new();
    let a = f.add("国政は", json!({}));
    let b = f.add("国民の厳粛な信託", json!({}));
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
    assert!(!fake(&mut server).tasks.contains_key(&a));
    assert!(fake(&mut server).tasks.contains_key(&b));
}

#[test]
fn a_cancel_here_picks_the_cancelled_status_in_clickup() {
    let mut f = Fake::new();
    let a = f.add("国政は", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    app.task("国政は").1.status = "CANCELLED".into();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(
        fake(&mut server).tasks[&a]["status"]["status"],
        json!("cancelled")
    );
    assert_eq!(app.task("国政は").1.status, "CANCELLED");
}
