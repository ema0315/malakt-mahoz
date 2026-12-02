use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::*;
use crate::testkit::{zone, App};

const URL: &str = "redmine+https://redmine.ij8nrifm.example/";

struct Fake {
    issues: BTreeMap<u64, Value>,
    calls: Vec<String>,
    bodies: Vec<Value>,
    clock: u32,
    next: u64,
    refuse: Option<(u16, Value)>,
}

const STATUSES: &[(u64, &str, bool)] = &[
    (1, "新規", false),
    (2, "進行中", false),
    (3, "解決", false),
    (5, "終了", true),
    (6, "却下", true),
];
const PRIORITIES: &[(u64, &str)] = &[
    (1, "てい"),
    (2, "通常"),
    (3, "て煮"),
    (4, "急いで"),
    (5, "今すぐ"),
];
const USERS: &[(u64, &str)] = &[(7, "zcqb7stw"), (8, "mjqq5dfm")];

impl Fake {
    fn new() -> Self {
        Fake {
            issues: BTreeMap::new(),
            calls: Vec::new(),
            bodies: Vec::new(),
            clock: 0,
            next: 100,
            refuse: None,
        }
    }

    fn tick(&mut self) -> String {
        self.clock += 1;
        format!("2026-11-28T00:{:02}:00Z", self.clock)
    }

    fn add(&mut self, project: u64, subject: &str, extra: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        let mut issue = json!({
            "id": id, "project": {"id": project, "name": "p"},
            "tracker": {"id": 1, "name": "タスク"},
            "status": {"id": 1, "name": "新規", "is_closed": false},
            "priority": {"id": 2, "name": "通常"},
            "subject": subject, "description": "", "done_ratio": 0,
            "start_date": null, "due_date": null, "estimated_hours": null,
            "updated_on": self.tick(),
        });
        self.apply(&mut issue, &extra);
        self.issues.insert(id, issue);
        id
    }

    fn apply(&self, issue: &mut Value, changes: &Value) {
        for (k, v) in changes.as_object().unwrap() {
            let empty = v == "" || v.is_null();
            match k.as_str() {
                "status_id" => {
                    let (id, name, closed) =
                        STATUSES.iter().find(|s| json!(s.0) == *v).copied().unwrap();
                    issue["status"] = json!({"id": id, "name": name, "is_closed": closed});
                }
                "priority_id" => {
                    let (id, name) = PRIORITIES
                        .iter()
                        .find(|p| json!(p.0) == *v)
                        .copied()
                        .unwrap();
                    issue["priority"] = json!({"id": id, "name": name});
                }
                "parent_issue_id" if empty => {
                    issue.as_object_mut().unwrap().remove("parent");
                }
                "parent_issue_id" => issue["parent"] = json!({"id": v}),
                "assigned_to_id" if empty => {
                    issue.as_object_mut().unwrap().remove("assigned_to");
                }
                "assigned_to_id" => {
                    let (id, name) = USERS.iter().find(|u| json!(u.0) == *v).copied().unwrap();
                    issue["assigned_to"] = json!({"id": id, "name": name});
                }
                "project_id" => issue["project"] = json!({"id": v, "name": "p"}),
                _ if empty => issue[k] = Value::Null,
                _ => issue[k] = v.clone(),
            }
        }
    }

    fn query(path: &str, key: &str) -> Option<String> {
        let q = path.split_once('?')?.1;
        q.split('&')
            .find_map(|kv| kv.strip_prefix(&format!("{key}=")).map(str::to_owned))
    }

    fn page(path: &str, key: &str, all: Vec<Value>) -> Value {
        let offset: usize = Self::query(path, "offset")
            .and_then(|o| o.parse().ok())
            .unwrap_or(0);
        let limit: usize = Self::query(path, "limit")
            .and_then(|o| o.parse().ok())
            .unwrap_or(25);
        let total = all.len();
        let page: Vec<Value> = all.into_iter().skip(offset).take(limit).collect();
        json!({key: page, "total_count": total, "offset": offset, "limit": limit})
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
        if method != "GET" {
            if let Some(r) = self.refuse.take() {
                return Ok(r);
            }
        }
        let bare = path.split('?').next().unwrap_or(path);
        let parts: Vec<&str> = bare.split('/').collect();
        match (method, parts.as_slice()) {
            ("GET", ["users", "current.json"]) => Ok((
                200,
                json!({"user": {"id": 7, "login": "phj6yuzl", "firstname": "dhg8u3y4", "lastname": "zcqb7stw", "mail": "Phj6yuzl@ij8nrifm.example"}}),
            )),
            ("GET", ["projects.json"]) => {
                let all = vec![
                    json!({"id": 1, "name": "イベント", "identifier": "event", "status": 1}),
                    json!({"id": 2, "name": "こで", "identifier": "desk", "status": 1, "parent": {"id": 1, "name": "イベント"}}),
                    json!({"id": 3, "name": "獰悪", "identifier": "old", "status": 5}),
                ];
                Ok((200, Self::page(path, "projects", all)))
            }
            ("GET", ["issue_statuses.json"]) => Ok((
                200,
                json!({"issue_statuses": STATUSES.iter().map(|(id, name, closed)| json!({"id": id, "name": name, "is_closed": closed})).collect::<Vec<_>>()}),
            )),
            ("GET", ["enumerations", "issue_priorities.json"]) => Ok((
                200,
                json!({"issue_priorities": PRIORITIES.iter().map(|(id, name)| json!({"id": id, "name": name, "is_default": *id == 2, "active": true})).collect::<Vec<_>>()}),
            )),
            ("GET", ["projects", "1", "memberships.json"]) => {
                let all = USERS
                    .iter()
                    .map(|(id, name)| json!({"id": id, "project": {"id": 1}, "user": {"id": id, "name": name}}))
                    .chain([json!({"id": 99, "project": {"id": 1}, "group": {"id": 50, "name": "開発"}})])
                    .collect();
                Ok((200, Self::page(path, "memberships", all)))
            }
            ("GET", ["issues.json"]) => {
                assert_eq!(Self::query(path, "status_id").as_deref(), Some("*"));
                let project: u64 = Self::query(path, "project_id").unwrap().parse().unwrap();
                let all = self
                    .issues
                    .values()
                    .filter(|i| i["project"]["id"] == json!(project))
                    .cloned()
                    .collect();
                Ok((200, Self::page(path, "issues", all)))
            }
            ("GET", ["issues", file]) => {
                let id: u64 = file.trim_end_matches(".json").parse().unwrap();
                match self.issues.get(&id) {
                    Some(i) => Ok((200, json!({"issue": i}))),
                    None => Ok((404, Value::Null)),
                }
            }
            ("PUT", ["issues", file]) => {
                let id: u64 = file.trim_end_matches(".json").parse().unwrap();
                let Some(mut issue) = self.issues.get(&id).cloned() else {
                    return Ok((404, Value::Null));
                };
                self.apply(&mut issue, &body.unwrap()["issue"]);
                issue["updated_on"] = json!(self.tick());
                self.issues.insert(id, issue);
                Ok((204, Value::Null))
            }
            ("POST", ["issues.json"]) => {
                let changes = body.unwrap()["issue"].clone();
                let project = changes["project_id"].as_u64().unwrap();
                let id = self.add(project, "", changes);
                Ok((201, json!({"issue": self.issues[&id]})))
            }
            ("DELETE", ["issues", file]) => {
                let id: u64 = file.trim_end_matches(".json").parse().unwrap();
                match self.issues.remove(&id) {
                    Some(_) => Ok((204, Value::Null)),
                    None => Ok((404, Value::Null)),
                }
            }
            _ => Ok((404, Value::Null)),
        }
    }
}

fn bridge(fake: Fake) -> Bridge<Redmine<Fake>> {
    Bridge::new(
        Redmine::new(fake, "https://redmine.ij8nrifm.example/"),
        zone(),
    )
}

fn fake(b: &mut Bridge<Redmine<Fake>>) -> &mut Fake {
    b.service.transport()
}

fn app() -> App {
    App::at("1/")
}

#[test]
fn issues_come_in_as_tasks() {
    let mut f = Fake::new();
    let a = f.add(
        1,
        "て煮て食うとい",
        json!({"status_id": 2, "priority_id": 4, "due_date": "2026-12-01", "start_date": "2026-11-20",
               "assigned_to_id": 7, "done_ratio": 30, "estimated_hours": 1.5, "description": "は書\r\n100 人\r\n"}),
    );
    f.add(
        1,
        "煮て食うとい",
        json!({"status_id": 6, "priority_id": 1, "parent_issue_id": a}),
    );
    f.add(1, "かもあとで", json!({"status_id": 5, "priority_id": 3}));
    f.add(2, "いていた", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(app.tasks.len(), 3);
    let (_, venue) = app.task("て煮て食うとい");
    assert_eq!(venue.status, "IN-PROCESS");
    assert_eq!(venue.priority, 1);
    assert_eq!(venue.due.as_deref(), Some("2026-12-01"));
    assert_eq!(venue.start.as_deref(), Some("2026-11-20"));
    assert_eq!(venue.percent, 30);
    assert_eq!(venue.estimate.as_deref(), Some("PT1H30M"));
    assert_eq!(venue.body, "は書\n100 人");
    assert_eq!(venue.attendees[0].uri, "urn:redmine:user:7");
    assert_eq!(venue.attendees[0].name, "zcqb7stw");
    assert_eq!(
        venue.url.as_deref(),
        Some(format!("https://redmine.ij8nrifm.example/issues/{a}").as_str())
    );
    let (_, flyer) = app.task("煮て食うとい");
    assert_eq!(flyer.status, "CANCELLED");
    assert_eq!(flyer.priority, 9);
    assert_eq!(flyer.parent.as_deref(), Some(a.to_string().as_str()));
    let (_, list) = app.task("かもあとで");
    assert_eq!(list.status, "COMPLETED");
    assert_eq!(list.priority, 2);
    let item = app.items.iter().find(|i| i.uid == a.to_string()).unwrap();
    assert_eq!(item.href, format!("1/{a}"));
}

#[test]
fn local_changes_go_to_redmine_and_finer_values_stay() {
    let mut f = Fake::new();
    let a = f.add(1, "て煮て食うとい", json!({"due_date": "2026-12-01"}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    {
        let (_, t) = app.task("て煮て食うとい");
        t.summary = "食うという話で".into();
        t.status = "COMPLETED".into();
        t.due = Some("2026-12-03 18:00".into());
        t.estimate = Some("P1D".into());
        t.categories = vec!["たし".into()];
        t.priority = 2;
    }
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let issue = fake(&mut server).issues[&a].clone();
    assert_eq!(issue["subject"], json!("食うという話で"));
    assert_eq!(issue["status"]["name"], json!("終了"));
    assert_eq!(issue["due_date"], json!("2026-12-03"));
    assert_eq!(issue["estimated_hours"], json!(24.0));
    assert_eq!(issue["priority"]["name"], json!("て煮"));
    let (_, t) = app.task("食うという話で");
    assert_eq!(t.due.as_deref(), Some("2026-12-03 18:00"));
    assert_eq!(t.estimate.as_deref(), Some("P1D"));
    assert_eq!(t.categories, vec!["たし"]);
    let put = fake(&mut server)
        .bodies
        .iter()
        .rev()
        .find(|b| b["issue"].get("subject").is_some())
        .cloned()
        .unwrap();
    let mut keys: Vec<&String> = put["issue"].as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "done_ratio",
            "due_date",
            "estimated_hours",
            "priority_id",
            "status_id",
            "subject"
        ]
    );
    let before = fake(&mut server).calls.len();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!fake(&mut server).calls[before..]
        .iter()
        .any(|c| !c.starts_with("GET")));
}

#[test]
fn new_tasks_become_issues_and_deleted_tasks_stay_in_redmine() {
    let mut f = Fake::new();
    let old = f.add(1, "当時は何とい", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let parent = app.add("で生れたかとん");
    let child = app.add("とで聞くとそれ");
    let parent_uid = format!("uid-{parent}");
    {
        let t = app.tasks.get_mut(&child).unwrap();
        t.parent = Some(parent_uid);
        t.status = "IN-PROCESS".into();
        t.due = Some("2026-12-05".into());
    }
    let (old_key, _) = app.task("当時は何とい");
    app.tasks.remove(&old_key);
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let issues = &fake(&mut server).issues;
    assert!(issues.contains_key(&old));
    let made = issues
        .values()
        .find(|i| i["subject"] == json!("で生れたかとん"))
        .unwrap();
    let kid = issues
        .values()
        .find(|i| i["subject"] == json!("とで聞くとそれ"))
        .unwrap();
    assert_eq!(kid["parent"]["id"], made["id"]);
    assert_eq!(kid["status"]["name"], json!("進行中"));
    assert_eq!(kid["due_date"], json!("2026-12-05"));
    let (_, t) = app.task("で生れたかとん");
    assert_eq!(t.priority, 0);
    assert_eq!(
        t.url.as_deref(),
        Some(format!("https://redmine.ij8nrifm.example/issues/{}", made["id"]).as_str())
    );
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!app.tasks.values().any(|t| t.summary == "当時は何とい"));
}

#[test]
fn one_assignee_goes_to_redmine_and_the_rest_stay_here() {
    let mut f = Fake::new();
    let a = f.add(1, "て煮て食うとい", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let person = |id: &str, name: &str| Attendee {
        uri: id.into(),
        name: name.into(),
        role: "R".into(),
        done: false,
    };
    {
        let (_, t) = app.task("て煮て食うとい");
        t.attendees = vec![
            person("urn:redmine:user:8", "mjqq5dfm"),
            person("urn:redmine:user:7", "zcqb7stw"),
            person("mailto:guest@ij8nrifm.example", "でも薄"),
        ];
        t.settle();
    }
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(fake(&mut server).issues[&a]["assigned_to"]["id"], json!(7));
    let (_, t) = app.task("て煮て食うとい");
    let uris: Vec<&str> = t.attendees.iter().map(|a| a.uri.as_str()).collect();
    assert_eq!(
        uris,
        [
            "mailto:guest@ij8nrifm.example",
            "urn:redmine:user:7",
            "urn:redmine:user:8"
        ]
    );
    fake(&mut server)
        .issues
        .get_mut(&a)
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("assigned_to");
    fake(&mut server).issues.get_mut(&a).unwrap()["updated_on"] = json!("2026-11-29T00:00:00Z");
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let (_, t) = app.task("て煮て食うとい");
    let uris: Vec<&str> = t.attendees.iter().map(|a| a.uri.as_str()).collect();
    assert_eq!(
        uris,
        ["mailto:guest@ij8nrifm.example", "urn:redmine:user:8"]
    );
}

#[test]
fn redmine_changes_come_in() {
    let mut f = Fake::new();
    let a = f.add(1, "て煮て食うとい", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let issue = fake(&mut server).issues.get_mut(&a).unwrap();
    issue["subject"] = json!("食うという話で");
    issue["status"] = json!({"id": 3, "name": "解決", "is_closed": false});
    issue["updated_on"] = json!("2026-11-29T00:00:00Z");
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let (_, t) = app.task("食うという話で");
    assert_eq!(t.status, "IN-PROCESS");
    fake(&mut server).issues.get_mut(&a).unwrap()["project"] = json!({"id": 2});
    app.sync(&mut server);
    assert!(app.tasks.is_empty());
}

#[test]
fn refused_writes_say_why() {
    let mut f = Fake::new();
    f.add(1, "て煮て食うとい", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    app.task("て煮て食うとい").1.status = "COMPLETED".into();
    fake(&mut server).refuse = Some((422, json!({"errors": ["薄暗いじめじめした所でニ"]})));
    let out = app.sync(&mut server);
    assert!(
        out.errors
            .iter()
            .any(|e| e.contains("Redmine が受け付けませんでした。薄暗いじめじめした所でニ")),
        "{:?}",
        out.errors
    );
}

#[test]
fn projects_are_found_with_the_key() {
    let mut f = Fake::new();
    let found = discover(URL, &mut f).unwrap();
    assert_eq!(found.base, URL);
    assert_eq!(found.user.as_deref(), Some("phj6yuzl"));
    assert_eq!(
        found.addresses,
        ["urn:redmine:user:7", "mailto:phj6yuzl@ij8nrifm.example"]
    );
    let names: Vec<(&str, &str, bool)> = found
        .calendars
        .iter()
        .map(|c| (c.href.as_str(), c.name.as_str(), c.read_only))
        .collect();
    assert_eq!(
        names,
        [
            ("1/", "イベント", false),
            ("2/", "イベント » こで", false),
            ("3/", "獰悪", true)
        ]
    );
}

#[test]
fn many_issues_are_read_page_by_page() {
    let mut f = Fake::new();
    for i in 0..230 {
        f.add(1, &format!("チケット {i}"), json!({}));
    }
    let mut server = bridge(f);
    let mut app = app();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(app.tasks.len(), 230);
}

#[test]
fn durations_and_urls() {
    assert_eq!(minutes_of("P1DT2H30M"), Some(24 * 60 + 150));
    assert_eq!(minutes_of("PT45M"), Some(45));
    assert_eq!(minutes_of("P1W"), Some(7 * 24 * 60));
    assert_eq!(minutes_of("1H"), None);
    assert_eq!(duration_of(90), "PT1H30M");
    assert_eq!(duration_of(120), "PT2H");
    assert_eq!(duration_of(0), "PT0M");
    assert_eq!(
        account_url("https://r.ij8nrifm.example/redmine"),
        "redmine+https://r.ij8nrifm.example/redmine/"
    );
    assert!(is_redmine(URL));
    assert_eq!(server(URL), "https://redmine.ij8nrifm.example/");
}

#[test]
fn an_issue_moved_to_another_workspace_is_deleted_and_one_issue_can_be_read_alone() {
    let mut f = Fake::new();
    let a = f.add(1, "のは時", json!({}));
    let b = f.add(1, "猫である名前はま", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let got = crate::Server::get(&mut server, &format!("1/{b}"))
        .unwrap()
        .unwrap();
    assert_eq!(got.href, format!("1/{b}"));
    assert!(got.ics.contains("SUMMARY:猫である名前はま"), "{}", got.ics);
    let key = app.task("のは時").0;
    app.tasks.remove(&key);
    app.moved.insert(key);
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!fake(&mut server).issues.contains_key(&a));
    assert!(fake(&mut server).issues.contains_key(&b));
}

#[test]
fn a_start_date_and_a_cancel_go_to_redmine() {
    let mut f = Fake::new();
    let a = f.add(1, "のは時", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    {
        let (_, t) = app.task("のは時");
        t.status = "CANCELLED".into();
        t.start = Some("2026-12-01".into());
    }
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let issue = &fake(&mut server).issues[&a];
    assert_eq!(issue["status"]["name"], json!("却下"));
    assert_eq!(issue["start_date"], json!("2026-12-01"));
    let (_, t) = app.task("のは時");
    assert_eq!(t.status, "CANCELLED");
    assert_eq!(t.start.as_deref(), Some("2026-12-01"));
}
