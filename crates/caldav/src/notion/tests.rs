use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::*;
use crate::bridge::Bridge;
use crate::testkit::{zone, App};

const DB: &str = "11111111-2222-3333-4444-555555555555";

struct Fake {
    database: Value,
    pages: BTreeMap<String, Value>,
    users: Vec<Value>,
    calls: Vec<String>,
    clock: u32,
    next: u32,
}

impl Fake {
    fn new(properties: Value) -> Self {
        Fake {
            database: json!({"object": "database", "id": DB, "title": [{"plain_text": "タスク"}], "properties": properties}),
            pages: BTreeMap::new(),
            users: vec![
                json!({"object": "user", "id": "u-zcqb7stw", "name": "zcqb7stw", "type": "person", "person": {"email": "phj6yuzl@ij8nrifm.example"}}),
                json!({"object": "user", "id": "u-bot", "name": "bot", "type": "bot", "bot": {}}),
            ],
            calls: Vec::new(),
            clock: 0,
            next: 0,
        }
    }

    fn tick(&mut self) -> String {
        self.clock += 1;
        format!("2026-11-28T00:{:02}:00.000Z", self.clock)
    }

    fn stored(&self, name: &str, input: &Value) -> Value {
        let kind = self.database["properties"][name]["type"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let mut v = input.clone();
        if let Some(parts) = v.get_mut(&kind).and_then(Value::as_array_mut) {
            for p in parts.iter_mut() {
                if let Some(text) = p["text"]["content"].as_str().map(str::to_owned) {
                    p["plain_text"] = json!(text);
                }
                if kind == "people" {
                    let id = p["id"].as_str().unwrap_or_default().to_owned();
                    if let Some(u) = self.users.iter().find(|u| u["id"] == json!(id)) {
                        *p = u.clone();
                    }
                }
            }
        }
        v["type"] = json!(kind);
        v
    }

    fn add_page(&mut self, title: &str, extra: Value) -> String {
        self.next += 1;
        let id = format!("aaaaaaaa-bbbb-cccc-dddd-{:012}", self.next);
        let title_name = self.database["properties"]
            .as_object()
            .unwrap()
            .iter()
            .find(|(_, p)| p["type"] == json!("title"))
            .map(|(name, _)| name.clone())
            .unwrap();
        let mut props = json!({});
        props[title_name] = json!({"title": [{"type": "text", "text": {"content": title}}]});
        for (k, v) in extra.as_object().unwrap() {
            props[k] = v.clone();
        }
        let props: serde_json::Map<String, Value> = props
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), self.stored(k, v)))
            .collect();
        let edited = self.tick();
        self.pages.insert(
            id.clone(),
            json!({"object": "page", "id": id, "url": format!("https://www.notion.so/{}", id.replace('-', "")),
                   "archived": false, "last_edited_time": edited, "properties": props}),
        );
        id
    }

    fn edit(&mut self, id: &str, props: Value) {
        let stored: Vec<(String, Value)> = props
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), self.stored(k, v)))
            .collect();
        let edited = self.tick();
        let page = self.pages.get_mut(id).unwrap();
        for (k, v) in stored {
            page["properties"][k] = v;
        }
        page["last_edited_time"] = json!(edited);
    }

    fn prop(&self, id: &str, name: &str) -> Value {
        self.pages[id]["properties"][name].clone()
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
        let path = path.split('?').next().unwrap_or(path);
        let parts: Vec<&str> = path.split('/').collect();
        match (method, parts.as_slice()) {
            ("GET", ["users", "me"]) => Ok((
                200,
                json!({"object": "user", "id": "u-bot", "type": "bot", "bot": {"workspace_name": "チーム"}}),
            )),
            ("GET", ["users"]) => Ok((200, json!({"results": self.users, "has_more": false}))),
            ("POST", ["search"]) => Ok((
                200,
                json!({"results": [self.database.clone()], "has_more": false}),
            )),
            ("GET", ["databases", id]) if *id == DB => Ok((200, self.database.clone())),
            ("POST", ["databases", id, "query"]) if *id == DB => {
                let results: Vec<Value> = self
                    .pages
                    .values()
                    .filter(|p| p["archived"] != json!(true))
                    .cloned()
                    .collect();
                Ok((200, json!({"results": results, "has_more": false})))
            }
            ("GET", ["pages", id]) => match self.pages.get(*id) {
                Some(p) => Ok((200, p.clone())),
                None => Ok((404, json!({"message": "not found"}))),
            },
            ("PATCH", ["pages", id]) => {
                let id = id.to_string();
                if !self.pages.contains_key(&id) {
                    return Ok((404, json!({"message": "not found"})));
                }
                let body = body.cloned().unwrap_or_default();
                if body["archived"] == json!(true) {
                    self.pages.get_mut(&id).unwrap()["archived"] = json!(true);
                } else {
                    self.edit(&id, body["properties"].clone());
                }
                Ok((200, self.pages[&id].clone()))
            }
            ("POST", ["pages"]) => {
                let body = body.cloned().unwrap_or_default();
                assert_eq!(body["parent"]["database_id"], json!(DB));
                let id = self.add_page("", json!({}));
                self.edit(&id, body["properties"].clone());
                Ok((200, self.pages[&id].clone()))
            }
            _ => Ok((400, json!({"message": format!("unknown {method} {path}")}))),
        }
    }
}

fn tasks_db() -> Fake {
    Fake::new(json!({
        "名前": {"id": "title", "type": "title", "title": {}},
        "ステータス": {"id": "s", "type": "status", "status": {
            "options": [
                {"id": "o1", "name": "未着手"}, {"id": "o2", "name": "進行中"},
                {"id": "o3", "name": "完了"}, {"id": "o4", "name": "中止"}
            ],
            "groups": [
                {"id": "g1", "name": "To-do", "option_ids": ["o1"]},
                {"id": "g2", "name": "In progress", "option_ids": ["o2"]},
                {"id": "g3", "name": "Complete", "option_ids": ["o3", "o4"]}
            ]
        }},
        "期限": {"id": "d", "type": "date", "date": {}},
        "担当者": {"id": "p", "type": "people", "people": {}},
        "タグ": {"id": "t", "type": "multi_select", "multi_select": {"options": []}},
        "優先度": {"id": "r", "type": "select", "select": {"options": [
            {"name": "高"}, {"name": "中"}, {"name": "低"}
        ]}},
        "親アイテム": {"id": "x", "type": "relation", "relation": {"database_id": DB}}
    }))
}

fn bridge(fake: Fake) -> Bridge<Notion<Fake>> {
    Bridge::new(Notion::new(fake, zone()), zone())
}

fn fake(b: &mut Bridge<Notion<Fake>>) -> &mut Fake {
    b.service.transport()
}

#[test]
fn pages_come_in_as_tasks() {
    let mut f = tasks_db();
    let a = f.add_page(
        "ために諸国民と",
        json!({
            "ステータス": {"status": {"name": "進行中"}},
            "期限": {"date": {"start": "2026-12-01"}},
            "担当者": {"people": [{"object": "user", "id": "u-zcqb7stw"}]},
            "タグ": {"multi_select": [{"name": "権力"}]},
            "優先度": {"select": {"name": "高"}}
        }),
    );
    let b = f.add_page(
        "めに諸国民と",
        json!({
            "ステータス": {"status": {"name": "中止"}},
            "期限": {"date": {"start": "2026-12-02T10:30:00.000+09:00"}},
            "親アイテム": {"relation": [{"id": a}]}
        }),
    );
    let mut server = bridge(f);
    let mut app = App::at(&format!("{DB}/"));
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let (_, venue) = app.task("ために諸国民と");
    assert_eq!(venue.status, "IN-PROCESS");
    assert_eq!(venue.due.as_deref(), Some("2026-12-01"));
    assert_eq!(venue.categories, vec!["権力"]);
    assert_eq!(venue.priority, 2);
    assert_eq!(venue.attendees[0].uri, "mailto:phj6yuzl@ij8nrifm.example");
    assert_eq!(venue.attendees[0].name, "zcqb7stw");
    assert_eq!(
        venue.url.as_deref(),
        Some(format!("https://www.notion.so/{}", a.replace('-', "")).as_str())
    );
    let (_, flyer) = app.task("めに諸国民と");
    assert_eq!(flyer.status, "CANCELLED");
    assert_eq!(flyer.due.as_deref(), Some("2026-12-02 10:30"));
    assert_eq!(flyer.parent.as_deref(), Some(a.as_str()));
    let item = app.items.iter().find(|i| i.uid == b).unwrap();
    assert_eq!(item.href, format!("{DB}/{b}"));

    fake(&mut server).calls.clear();
    let out = app.sync(&mut server);
    assert!(out.updates.is_empty() && out.errors.is_empty());
    assert!(!fake(&mut server)
        .calls
        .iter()
        .any(|c| c.starts_with("PATCH") || c.starts_with("POST pages")));
}

#[test]
fn local_changes_go_to_notion_and_unheld_fields_stay() {
    let mut f = tasks_db();
    let a = f.add_page("ために諸国民と", json!({}));
    let mut server = bridge(f);
    let mut app = App::at(&format!("{DB}/"));
    app.sync(&mut server);
    {
        let (_, t) = app.task("ために諸国民と");
        t.status = "COMPLETED".into();
        t.due = Some("2026-12-24 18:00".into());
        t.body = "利は国民がこれを享".into();
        t.estimate = Some("PT2H".into());
    }
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let notion = fake(&mut server);
    assert_eq!(
        notion.prop(&a, "ステータス")["status"]["name"],
        json!("完了")
    );
    assert_eq!(
        notion.prop(&a, "期限")["date"]["start"],
        json!("2026-12-24T18:00:00+09:00")
    );
    notion.edit(
        &a,
        json!({"名前": {"title": [{"type": "text", "text": {"content": "信義に信頼して"}}]}}),
    );
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let (_, t) = app.task("信義に信頼して");
    assert_eq!(t.body, "利は国民がこれを享");
    assert_eq!(t.estimate.as_deref(), Some("PT2H"));
    assert_eq!(t.status, "COMPLETED");
}

#[test]
fn new_tasks_become_pages_and_deleted_tasks_stay_in_notion() {
    let mut server = bridge(tasks_db());
    let mut app = App::at(&format!("{DB}/"));
    let key = app.add("意しここに主");
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let notion = fake(&mut server);
    let (id, page) = notion.pages.iter().next().unwrap();
    let id = id.clone();
    assert_eq!(plain(&page["properties"]["名前"]["title"]), "意しここに主");
    assert_eq!(
        page["properties"]["ステータス"]["status"]["name"],
        json!("未着手")
    );
    let item = app
        .items
        .iter()
        .find(|i| i.key.as_deref() == Some(key.as_str()))
        .unwrap();
    assert_eq!(item.href, format!("{DB}/{id}"));
    assert_eq!(item.uid, id);
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(app.tasks.len(), 1);
    assert_eq!(
        app.tasks[&key].url.as_deref(),
        Some(format!("https://www.notion.so/{}", id.replace('-', "")).as_str())
    );
    app.tasks.remove(&key);
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_ne!(fake(&mut server).pages[&id]["archived"], json!(true));
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(app.tasks.is_empty());
    let b = fake(&mut server).add_page("子孫", json!({}));
    app.sync(&mut server);
    assert!(app.tasks.values().any(|t| t.summary == "子孫"));
    fake(&mut server).pages.get_mut(&b).unwrap()["archived"] = json!(true);
    let out = app.sync(&mut server);
    assert_eq!(out.deletes.len(), 1);
    assert!(app.tasks.is_empty());
}

#[test]
fn both_sides_changed_takes_notion_and_unknown_people_stay_here() {
    let mut f = tasks_db();
    let a = f.add_page("ために諸国民と", json!({}));
    let mut server = bridge(f);
    let mut app = App::at(&format!("{DB}/"));
    app.sync(&mut server);
    fake(&mut server).edit(
        &a,
        json!({"名前": {"title": [{"type": "text", "text": {"content": "会場A"}}]}}),
    );
    app.task("ために諸国民と").1.summary = "会場B".into();
    let out = app.sync(&mut server);
    assert!(
        out.notices.iter().any(|n| n.contains("タイトル")),
        "{:?}",
        out.notices
    );
    assert!(app.tasks.values().any(|t| t.summary == "会場A"));
    let local_only = Attendee {
        uri: "urn:uuid:0000".into(),
        name: "自分".into(),
        role: "R".into(),
        done: false,
    };
    app.task("会場A").1.attendees = vec![local_only.clone()];
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(fake(&mut server).prop(&a, "担当者")["people"], json!([]));
    fake(&mut server).edit(
        &a,
        json!({"名前": {"title": [{"type": "text", "text": {"content": "会場C"}}]}}),
    );
    app.sync(&mut server);
    assert_eq!(app.task("会場C").1.attendees, vec![local_only]);
    app.task("会場C").1.attendees = vec![Attendee {
        uri: "mailto:phj6yuzl@ij8nrifm.example".into(),
        name: "zcqb7stw".into(),
        role: "R".into(),
        done: false,
    }];
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(
        fake(&mut server).prop(&a, "担当者")["people"][0]["id"],
        json!("u-zcqb7stw")
    );
}

#[test]
fn databases_are_found_with_the_token() {
    let mut f = tasks_db();
    let found = discover(&mut f).unwrap();
    assert_eq!(found.base, BASE);
    assert_eq!(found.user.as_deref(), Some("チーム"));
    assert_eq!(found.calendars.len(), 1);
    assert_eq!(found.calendars[0].name, "タスク");
    assert_eq!(found.calendars[0].href, format!("{DB}/"));
    assert!(is_notion("https://api.notion.com/v1"));
}

#[test]
fn checkbox_and_select_status_and_description() {
    let mut f = Fake::new(json!({
        "Name": {"type": "title", "title": {}},
        "Done": {"type": "checkbox", "checkbox": {}},
        "Description": {"type": "rich_text", "rich_text": {}},
        "Progress": {"type": "number", "number": {"format": "percent"}}
    }));
    let a = f.add_page("", json!({}));
    f.edit(
        &a,
        json!({"Name": {"title": [{"type": "text", "text": {"content": "Buy milk"}}]},
               "Done": {"checkbox": true},
               "Description": {"rich_text": [{"type": "text", "text": {"content": "2 本"}}]},
               "Progress": {"number": 0.5}}),
    );
    let mut server = bridge(f);
    let mut app = App::at(&format!("{DB}/"));
    app.sync(&mut server);
    let (_, t) = app.task("Buy milk");
    assert_eq!(t.status, "COMPLETED");
    assert_eq!(t.body, "2 本");
    t.status = "NEEDS-ACTION".into();
    t.percent = 30;
    t.body = "3 本".into();
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let notion = fake(&mut server);
    assert_eq!(notion.prop(&a, "Done")["checkbox"], json!(false));
    assert_eq!(plain(&notion.prop(&a, "Description")["rich_text"]), "3 本");
    assert_eq!(notion.prop(&a, "Progress")["number"], json!(0.3));
}

#[test]
fn values_are_read_and_written() {
    let z = zone();
    assert_eq!(read_date("2026-12-01", &z).as_deref(), Some("2026-12-01"));
    assert_eq!(
        read_date("2026-12-01T01:00:00.000Z", &z).as_deref(),
        Some("2026-12-01 10:00")
    );
    assert_eq!(
        write_date("2026-12-01 10:00", &z).as_deref(),
        Some("2026-12-01T10:00:00+09:00")
    );
    assert_eq!(priority_of_name("High"), 2);
    assert_eq!(priority_of_name("緊急"), 1);
    assert_eq!(priority_of_name("低"), 9);
    assert_eq!(status_of_name("対応中"), "IN-PROCESS");
    assert_eq!(status_of_name("Done"), "COMPLETED");
    let long = "あ".repeat(4500);
    assert_eq!(rich(&long).as_array().unwrap().len(), 3);
    assert!(named("Due date", DUE_NAMES) && named("due_date", DUE_NAMES));
}

#[test]
fn children_made_in_the_same_sync_point_to_their_parent() {
    let mut server = bridge(tasks_db());
    let mut app = App::at(&format!("{DB}/"));
    let parent = app.add("権力");
    let child = app.add("ために諸国民と");
    app.tasks.get_mut(&child).unwrap().parent = Some(format!("uid-{parent}"));
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let parent_id = app
        .items
        .iter()
        .find(|i| i.key.as_deref() == Some(parent.as_str()))
        .unwrap()
        .uid
        .clone();
    let child_id = app
        .items
        .iter()
        .find(|i| i.key.as_deref() == Some(child.as_str()))
        .unwrap()
        .uid
        .clone();
    assert_eq!(
        fake(&mut server).prop(&child_id, "親アイテム")["relation"][0]["id"],
        json!(parent_id)
    );
    assert_eq!(
        app.tasks[&child].parent.as_deref(),
        Some(parent_id.as_str())
    );
}

#[test]
fn high_priority_from_the_app_picks_the_high_option() {
    let mut f = tasks_db();
    let a = f.add_page("ために諸国民と", json!({}));
    let mut server = bridge(f);
    let mut app = App::at(&format!("{DB}/"));
    app.sync(&mut server);
    app.task("ために諸国民と").1.priority = 1;
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(
        fake(&mut server).prop(&a, "優先度")["select"]["name"],
        json!("高")
    );
}

#[test]
fn a_page_moved_to_another_workspace_is_archived_and_one_page_can_be_read_alone() {
    let mut f = tasks_db();
    let a = f.add_page("国政は", json!({}));
    let b = f.add_page("国民の厳粛な信託", json!({}));
    let mut server = bridge(f);
    let mut app = App::at(&format!("{DB}/"));
    app.sync(&mut server);
    let got = crate::Server::get(&mut server, &format!("{DB}/{b}"))
        .unwrap()
        .unwrap();
    assert_eq!(got.href, format!("{DB}/{b}"));
    assert!(got.ics.contains("SUMMARY:国民の厳粛な信託"), "{}", got.ics);
    let key = app.task("国政は").0;
    app.tasks.remove(&key);
    app.moved.insert(key);
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(fake(&mut server).pages[&a]["archived"], json!(true));
    assert_ne!(fake(&mut server).pages[&b]["archived"], json!(true));
}

#[test]
fn a_select_status_a_start_date_and_tags_are_written_to_the_page() {
    let f = Fake::new(json!({
        "q7xk2mvp": {"id": "title", "type": "title", "title": {}},
        "Status": {"id": "s", "type": "select", "select": {"options": [
            {"name": "Not started"}, {"name": "In progress"}, {"name": "Done"}
        ]}},
        "Start date": {"id": "a", "type": "date", "date": {}},
        "Due": {"id": "d", "type": "date", "date": {}},
        "Tags": {"id": "t", "type": "multi_select", "multi_select": {"options": []}}
    }));
    let mut server = bridge(f);
    let id = fake(&mut server).add_page(
        "国政は",
        json!({"Status": {"select": {"name": "Not started"}}}),
    );
    let mut app = App::at(&format!("{DB}/"));
    app.sync(&mut server);
    assert_eq!(app.task("国政は").1.status, "NEEDS-ACTION");
    {
        let (_, t) = app.task("国政は");
        t.status = "IN-PROCESS".into();
        t.start = Some("2026-12-01".into());
        t.due = Some("2026-12-08".into());
        t.categories = vec!["諸国民".into(), "協和".into()];
    }
    let out = app.sync(&mut server);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    let f = fake(&mut server);
    assert_eq!(
        f.prop(&id, "Status")["select"]["name"],
        json!("In progress")
    );
    assert_eq!(
        f.prop(&id, "Start date")["date"]["start"],
        json!("2026-12-01")
    );
    assert_eq!(f.prop(&id, "Due")["date"]["start"], json!("2026-12-08"));
    let mut tags: Vec<String> = f.prop(&id, "Tags")["multi_select"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    tags.sort();
    assert_eq!(tags, ["協和", "諸国民"]);
    let (_, t) = app.task("国政は");
    assert_eq!(t.status, "IN-PROCESS");
    assert_eq!(t.start.as_deref(), Some("2026-12-01"));
}
