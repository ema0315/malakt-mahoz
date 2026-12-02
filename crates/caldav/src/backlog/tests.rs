use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::*;
use crate::testkit::{zone, App};

const URL: &str = "backlog+https://b7r1oamz.backlog.jp/";

struct Fake {
    issues: BTreeMap<u64, Value>,
    calls: Vec<String>,
    bodies: Vec<Value>,
    clock: u32,
    next: u64,
    refuse: Option<(u16, Value)>,
}

const STATUSES: &[(u64, &str, i64)] = &[
    (1, "もあと", 1000),
    (2, "処理中", 2000),
    (3, "輩はここ", 3000),
    (4, "完了", 4000),
    (77, "確認待ち", 2500),
];
const USERS: &[(u64, &str)] = &[(7, "zcqb7stw"), (8, "mjqq5dfm")];
const CATEGORIES: &[(u64, &str)] = &[(30, "かも"), (31, "会場")];

impl Fake {
    fn new() -> Self {
        Fake {
            issues: BTreeMap::new(),
            calls: Vec::new(),
            bodies: Vec::new(),
            clock: 0,
            next: 500,
            refuse: None,
        }
    }

    fn tick(&mut self) -> String {
        self.clock += 1;
        format!("2026-11-28T00:{:02}:00Z", self.clock)
    }

    fn add(&mut self, project: u64, summary: &str, extra: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        let mut issue = json!({
            "id": id, "projectId": project, "issueKey": format!("EV-{}", id - 500), "keyId": id - 500,
            "issueType": {"id": 1, "name": "タスク"},
            "summary": summary, "description": "",
            "resolution": null,
            "priority": {"id": 3, "name": "中"},
            "status": {"id": 1, "name": "もあと"},
            "category": [], "startDate": null, "dueDate": null, "estimatedHours": null,
            "parentIssueId": null, "updated": self.tick(),
        });
        self.apply(&mut issue, &extra);
        self.issues.insert(id, issue);
        id
    }

    fn apply(&self, issue: &mut Value, changes: &Value) {
        let number = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok());
        for (k, v) in changes.as_object().unwrap() {
            let empty = v == "" || v.is_null();
            match k.as_str() {
                "statusId" => {
                    let s = STATUSES.iter().find(|s| Some(s.0) == number(v)).unwrap();
                    issue["status"] = json!({"id": s.0, "name": s.1});
                }
                "resolutionId" => {
                    let name = ["とも思わ", "対応しない", "無効", "重複", "吾輩は猫で"]
                        [number(v).unwrap() as usize];
                    issue["resolution"] = json!({"id": number(v), "name": name});
                }
                "priorityId" => {
                    let name = match number(v) {
                        Some(2) => "高",
                        Some(4) => "低",
                        _ => "中",
                    };
                    issue["priority"] = json!({"id": number(v), "name": name});
                }
                "assigneeId" if empty => issue["assignee"] = Value::Null,
                "assigneeId" => {
                    let u = USERS.iter().find(|u| Some(u.0) == number(v)).unwrap();
                    issue["assignee"] = json!({"id": u.0, "name": u.1});
                }
                "categoryId[]" => {
                    let cats: Vec<Value> = v
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(|c| CATEGORIES.iter().find(|x| Some(x.0) == number(c)))
                        .map(|c| json!({"id": c.0, "name": c.1}))
                        .collect();
                    issue["category"] = json!(cats);
                }
                "parentIssueId" if empty => issue["parentIssueId"] = Value::Null,
                "parentIssueId" => issue["parentIssueId"] = json!(number(v)),
                "startDate" | "dueDate" if !empty => {
                    issue[k] = json!(format!("{}T00:00:00Z", v.as_str().unwrap()))
                }
                "projectId" | "issueTypeId" => {}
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
        if method != "GET" && method != "POST" {
            if let Some(r) = self.refuse.take() {
                return Ok(r);
            }
        }
        let bare = path.split('?').next().unwrap_or(path);
        let parts: Vec<&str> = bare.split('/').collect();
        match (method, parts.as_slice()) {
            ("GET", ["users", "myself"]) => Ok((
                200,
                json!({"id": 7, "userId": "phj6yuzl", "name": "zcqb7stw", "mailAddress": "Phj6yuzl@ij8nrifm.example"}),
            )),
            ("GET", ["projects"]) => {
                assert_eq!(Self::query(path, "archived").as_deref(), Some("false"));
                Ok((
                    200,
                    json!([{"id": 10, "projectKey": "EV", "name": "イベント", "archived": false}]),
                ))
            }
            ("GET", ["projects", "10", "statuses"]) => Ok((
                200,
                json!(STATUSES
                    .iter()
                    .map(|(id, name, order)| json!({"id": id, "name": name, "displayOrder": order}))
                    .collect::<Vec<_>>()),
            )),
            ("GET", ["projects", "10", "users"]) => Ok((
                200,
                json!(USERS
                    .iter()
                    .map(|(id, name)| json!({"id": id, "name": name}))
                    .collect::<Vec<_>>()),
            )),
            ("GET", ["projects", "10", "categories"]) => Ok((
                200,
                json!(CATEGORIES
                    .iter()
                    .map(|(id, name)| json!({"id": id, "name": name}))
                    .collect::<Vec<_>>()),
            )),
            ("GET", ["projects", "10", "issueTypes"]) => Ok((
                200,
                json!([{"id": 2, "name": "バグ", "displayOrder": 1}, {"id": 1, "name": "タスク", "displayOrder": 0}]),
            )),
            ("GET", ["issues"]) => {
                assert_eq!(Self::query(path, "projectId[]").as_deref(), Some("10"));
                let offset: usize = Self::query(path, "offset").unwrap().parse().unwrap();
                let count: usize = Self::query(path, "count").unwrap().parse().unwrap();
                let all: Vec<Value> = self
                    .issues
                    .values()
                    .filter(|i| i["projectId"] == json!(10))
                    .skip(offset)
                    .take(count)
                    .cloned()
                    .collect();
                Ok((200, json!(all)))
            }
            ("GET", ["issues", id]) => match self.issues.get(&id.parse().unwrap()) {
                Some(i) => Ok((200, i.clone())),
                None => Ok((404, json!({"errors": [{"message": "No issue."}]}))),
            },
            ("PATCH", ["issues", id]) => {
                let id: u64 = id.parse().unwrap();
                let Some(mut issue) = self.issues.get(&id).cloned() else {
                    return Ok((404, Value::Null));
                };
                self.apply(&mut issue, body.unwrap());
                issue["updated"] = json!(self.tick());
                self.issues.insert(id, issue.clone());
                Ok((200, issue))
            }
            ("POST", ["issues"]) => {
                let b = body.unwrap();
                assert_eq!(b["issueTypeId"], json!(1));
                assert!(b.get("statusId").is_none());
                let id = self.add(b["projectId"].as_u64().unwrap(), "", b.clone());
                Ok((201, self.issues[&id].clone()))
            }
            ("DELETE", ["issues", id]) => match self.issues.remove(&id.parse().unwrap()) {
                Some(i) => Ok((200, i)),
                None => Ok((404, Value::Null)),
            },
            _ => Ok((404, Value::Null)),
        }
    }
}

fn bridge(fake: Fake) -> Bridge<Backlog<Fake>> {
    Bridge::new(Backlog::new(fake, "https://b7r1oamz.backlog.jp/"), zone())
}

fn fake(b: &mut Bridge<Backlog<Fake>>) -> &mut Fake {
    b.service.transport()
}

fn app() -> App {
    App::at("10/")
}

#[test]
fn issues_come_in_as_tasks() {
    let mut f = Fake::new();
    let a = f.add(
        10,
        "て煮て食うとい",
        json!({"statusId": 2, "priorityId": 2, "dueDate": "2026-12-01", "startDate": "2026-11-20",
               "assigneeId": 7, "estimatedHours": 1.5, "description": "は書\r\n100 人\r\n", "categoryId[]": [31]}),
    );
    f.add(
        10,
        "煮て食うとい",
        json!({"statusId": 4, "resolutionId": 1, "priorityId": 4, "parentIssueId": a}),
    );
    f.add(10, "かもあとで", json!({"statusId": 4, "resolutionId": 0}));
    f.add(10, "だけは記憶", json!({"statusId": 77}));
    f.add(11, "ほかのプロジェクト", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(app.tasks.len(), 4);
    let (_, venue) = app.task("て煮て食うとい");
    assert_eq!(venue.status, "IN-PROCESS");
    assert_eq!(venue.priority, 2);
    assert_eq!(venue.due.as_deref(), Some("2026-12-01"));
    assert_eq!(venue.start.as_deref(), Some("2026-11-20"));
    assert_eq!(venue.estimate.as_deref(), Some("PT1H30M"));
    assert_eq!(venue.body, "は書\n100 人");
    assert_eq!(venue.categories, vec!["会場"]);
    assert_eq!(venue.attendees[0].uri, "urn:backlog:user:7");
    assert_eq!(
        venue.url.as_deref(),
        Some("https://b7r1oamz.backlog.jp/view/EV-1")
    );
    let (_, flyer) = app.task("煮て食うとい");
    assert_eq!(flyer.status, "CANCELLED");
    assert_eq!(flyer.priority, 9);
    assert_eq!(flyer.parent.as_deref(), Some(a.to_string().as_str()));
    assert_eq!(app.task("かもあとで").1.status, "COMPLETED");
    assert_eq!(app.task("だけは記憶").1.status, "IN-PROCESS");
}

#[test]
fn local_changes_go_to_backlog_and_finer_values_stay() {
    let mut f = Fake::new();
    let a = f.add(10, "て煮て食うとい", json!({"dueDate": "2026-12-01"}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    {
        let (_, t) = app.task("て煮て食うとい");
        t.summary = "食うという話で".into();
        t.status = "CANCELLED".into();
        t.due = Some("2026-12-03 18:00".into());
        t.estimate = Some("P1D".into());
        t.categories = vec!["会場".into(), "たし".into()];
        t.priority = 1;
    }
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let issue = fake(&mut server).issues[&a].clone();
    assert_eq!(issue["summary"], json!("食うという話で"));
    assert_eq!(issue["status"]["name"], json!("完了"));
    assert_eq!(issue["resolution"]["name"], json!("対応しない"));
    assert_eq!(issue["dueDate"], json!("2026-12-03T00:00:00Z"));
    assert_eq!(issue["estimatedHours"], json!(24.0));
    assert_eq!(issue["priority"]["name"], json!("高"));
    assert_eq!(issue["category"], json!([{"id": 31, "name": "会場"}]));
    let (_, t) = app.task("食うという話で");
    assert_eq!(t.status, "CANCELLED");
    assert_eq!(t.due.as_deref(), Some("2026-12-03 18:00"));
    assert_eq!(t.estimate.as_deref(), Some("P1D"));
    let mut cats = t.categories.clone();
    cats.sort();
    assert_eq!(cats, vec!["たし", "会場"]);
    app.task("食うという話で").1.status = "COMPLETED".into();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(
        fake(&mut server).issues[&a]["resolution"]["name"],
        json!("とも思わ")
    );
    let before = fake(&mut server).calls.len();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!fake(&mut server).calls[before..]
        .iter()
        .any(|c| !c.starts_with("GET")));
}

#[test]
fn new_tasks_become_issues_and_deleted_tasks_stay_in_backlog() {
    let mut f = Fake::new();
    let old = f.add(10, "当時は何とい", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let parent = app.add("で生れたかとん");
    let child = app.add("とで聞くとそれ");
    {
        let t = app.tasks.get_mut(&child).unwrap();
        t.parent = Some(format!("uid-{parent}"));
        t.status = "IN-PROCESS".into();
        t.categories = vec!["かも".into()];
    }
    let (old_key, _) = app.task("当時は何とい");
    app.tasks.remove(&old_key);
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let issues = &fake(&mut server).issues;
    assert!(issues.contains_key(&old));
    let made = issues
        .values()
        .find(|i| i["summary"] == json!("で生れたかとん"))
        .unwrap();
    let kid = issues
        .values()
        .find(|i| i["summary"] == json!("とで聞くとそれ"))
        .unwrap();
    assert_eq!(kid["parentIssueId"], made["id"]);
    assert_eq!(kid["status"]["name"], json!("処理中"));
    assert_eq!(kid["category"][0]["name"], json!("かも"));
    let (_, t) = app.task("で生れたかとん");
    assert_eq!(t.priority, 0);
    assert_eq!(t.status, "NEEDS-ACTION");
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!app.tasks.values().any(|t| t.summary == "当時は何とい"));
}

#[test]
fn a_new_issue_whose_status_is_refused_is_not_left_behind() {
    let mut server = bridge(Fake::new());
    let mut app = app();
    app.sync(&mut server);
    let k = app.add("で生れたかとん");
    app.tasks.get_mut(&k).unwrap().status = "COMPLETED".into();
    fake(&mut server).refuse = Some((
        400,
        json!({"errors": [{"message": "状態を変更できません"}]}),
    ));
    let out = app.sync(&mut server);
    assert!(
        out.errors
            .iter()
            .any(|e| e.contains("状態を変更できません")),
        "{:?}",
        out.errors
    );
    assert!(fake(&mut server).issues.is_empty());
}

#[test]
fn one_assignee_goes_to_backlog_and_the_rest_stay_here() {
    let mut f = Fake::new();
    let a = f.add(10, "て煮て食うとい", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let person = |id: &str| Attendee {
        uri: id.into(),
        name: String::new(),
        role: "R".into(),
        done: false,
    };
    {
        let (_, t) = app.task("て煮て食うとい");
        t.attendees = vec![
            person("urn:backlog:user:8"),
            person("urn:backlog:user:7"),
            person("mailto:guest@ij8nrifm.example"),
        ];
        t.settle();
    }
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(fake(&mut server).issues[&a]["assignee"]["id"], json!(7));
    let (_, t) = app.task("て煮て食うとい");
    let uris: Vec<&str> = t.attendees.iter().map(|a| a.uri.as_str()).collect();
    assert_eq!(
        uris,
        [
            "mailto:guest@ij8nrifm.example",
            "urn:backlog:user:7",
            "urn:backlog:user:8"
        ]
    );
}

#[test]
fn backlog_changes_come_in() {
    let mut f = Fake::new();
    let a = f.add(10, "て煮て食うとい", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let issue = fake(&mut server).issues.get_mut(&a).unwrap();
    issue["summary"] = json!("食うという話で");
    issue["status"] = json!({"id": 3, "name": "輩はここ"});
    issue["updated"] = json!("2026-11-29T00:00:00Z");
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(app.task("食うという話で").1.status, "IN-PROCESS");
    fake(&mut server).issues.get_mut(&a).unwrap()["projectId"] = json!(11);
    app.sync(&mut server);
    assert!(app.tasks.is_empty());
}

#[test]
fn projects_are_found_with_the_key() {
    let mut f = Fake::new();
    let found = discover(URL, &mut f).unwrap();
    assert_eq!(found.base, URL);
    assert_eq!(found.user.as_deref(), Some("phj6yuzl"));
    assert_eq!(
        found.addresses,
        ["urn:backlog:user:7", "mailto:phj6yuzl@ij8nrifm.example"]
    );
    assert_eq!(found.calendars.len(), 1);
    assert_eq!(found.calendars[0].href, "10/");
    assert_eq!(found.calendars[0].name, "イベント");
}

#[test]
fn many_issues_are_read_page_by_page() {
    let mut f = Fake::new();
    for i in 0..230 {
        f.add(10, &format!("時々 {i}"), json!({}));
    }
    let mut server = bridge(f);
    let mut app = app();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(app.tasks.len(), 230);
}

#[test]
fn urls() {
    assert_eq!(account_url("https://b7r1oamz.backlog.jp"), URL);
    assert!(is_backlog(URL));
    assert_eq!(server(URL), "https://b7r1oamz.backlog.jp/");
}

#[test]
fn an_issue_moved_to_another_workspace_is_deleted_and_one_issue_can_be_read_alone() {
    let mut f = Fake::new();
    let a = f.add(10, "のは時", json!({}));
    let b = f.add(10, "猫である名前はま", json!({}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    let got = crate::Server::get(&mut server, &format!("10/{b}"))
        .unwrap()
        .unwrap();
    assert_eq!(got.href, format!("10/{b}"));
    assert!(got.ics.contains("SUMMARY:猫である名前はま"), "{}", got.ics);
    let key = app.task("のは時").0;
    app.tasks.remove(&key);
    app.moved.insert(key);
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!fake(&mut server).issues.contains_key(&a));
    assert!(fake(&mut server).issues.contains_key(&b));
    assert!(fake(&mut server)
        .calls
        .contains(&format!("DELETE issues/{a}")));
}

#[test]
fn a_start_date_and_a_return_to_not_started_go_to_backlog() {
    let mut f = Fake::new();
    let a = f.add(10, "のは時", json!({"statusId": 2}));
    let mut server = bridge(f);
    let mut app = app();
    app.sync(&mut server);
    {
        let (_, t) = app.task("のは時");
        t.status = "NEEDS-ACTION".into();
        t.start = Some("2026-12-01 09:30".into());
    }
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let issue = &fake(&mut server).issues[&a];
    assert_eq!(issue["status"]["name"], json!("もあと"));
    assert_eq!(issue["startDate"], json!("2026-12-01T00:00:00Z"));
    let (_, t) = app.task("のは時");
    assert_eq!(t.status, "NEEDS-ACTION");
    assert_eq!(t.start.as_deref(), Some("2026-12-01 09:30"));
}
