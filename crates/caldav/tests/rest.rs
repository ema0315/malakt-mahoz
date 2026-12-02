mod fake;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use fake::{Reply, Server as Fake};
use malakt_caldav::rest::Transport;
use malakt_caldav::service::{self, Kind};
use malakt_caldav::{backlog, redmine};
use serde_json::json;

const KEY: &str = "k8v3qz7m";

#[test]
fn backlog_projects_are_found_over_http_with_the_key_in_the_query() {
    let fake = Fake::start(|req| match req.path.split('?').next().unwrap() {
        "/api/v2/users/myself" => Reply::new(
            200,
            json!({"id": 7, "userId": "q7xk2mvp", "mailAddress": "Q7xk2mvp@b9yr4wde.example"})
                .to_string(),
        ),
        "/api/v2/projects" => Reply::new(
            200,
            json!([{"id": 10, "name": "だ彼"}, {"id": 12, "name": "から別"}]).to_string(),
        ),
        _ => Reply::new(404, ""),
    });
    let url = backlog::account_url(&fake.origin);
    assert_eq!(Kind::of(&url), Kind::Backlog);
    let found = service::discover(&url, "", KEY).unwrap();
    assert_eq!(found.base, url);
    assert_eq!(found.user.as_deref(), Some("q7xk2mvp"));
    assert_eq!(
        found.addresses,
        ["urn:backlog:user:7", "mailto:q7xk2mvp@b9yr4wde.example"]
    );
    let hrefs: Vec<(&str, &str)> = found
        .calendars
        .iter()
        .map(|c| (c.href.as_str(), c.name.as_str()))
        .collect();
    assert_eq!(hrefs, [("10/", "だ彼"), ("12/", "から別")]);
    let paths: Vec<String> = fake.requests().into_iter().map(|r| r.path).collect();
    assert_eq!(
        paths,
        [
            format!("/api/v2/users/myself?apiKey={KEY}"),
            format!("/api/v2/projects?archived=false&apiKey={KEY}"),
        ]
    );
}

#[test]
fn backlog_writes_are_sent_as_a_form() {
    let fake = Fake::start(|_| Reply::new(201, json!({"id": 501}).to_string()));
    let mut server = backlog::connect(&backlog::account_url(&fake.origin), KEY);
    let (status, value) = server
        .service
        .transport()
        .call(
            "POST",
            "issues",
            Some(&json!({"summary": "れは", "categoryId[]": [30, 31]})),
        )
        .unwrap();
    assert_eq!(status, 201);
    assert_eq!(value, json!({"id": 501}));
    let req = &fake.requests()[0];
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, format!("/api/v2/issues?apiKey={KEY}"));
    assert_eq!(
        req.header("content-type"),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(req.header("accept"), Some("application/json"));
    let mut parts: Vec<&str> = req.body.split('&').collect();
    parts.sort();
    assert_eq!(
        parts,
        [
            "categoryId%5B%5D=30",
            "categoryId%5B%5D=31",
            "summary=%E3%82%8C%E3%81%AF"
        ]
    );
}

#[test]
fn redmine_projects_are_found_over_http_with_the_key_in_a_header() {
    let fake = Fake::start(|req| {
        if req.header("x-redmine-api-key") != Some(KEY) {
            return Reply::new(401, "");
        }
        match req.path.split('?').next().unwrap() {
            "/users/current.json" => Reply::new(
                200,
                json!({"user": {"id": 3, "login": "w3n8zt5r", "mail": "W3n8zt5r@b9yr4wde.example"}})
                    .to_string(),
            ),
            "/projects.json" => Reply::new(
                200,
                json!({"projects": [
                    {"id": 1, "name": "だ彼", "status": 1},
                    {"id": 2, "name": "から別", "parent": {"id": 1}, "status": 5}
                ], "total_count": 2})
                .to_string(),
            ),
            _ => Reply::new(404, ""),
        }
    });
    let url = redmine::account_url(&fake.origin);
    assert_eq!(Kind::of(&url), Kind::Redmine);
    let found = service::discover(&url, "", KEY).unwrap();
    assert_eq!(found.user.as_deref(), Some("w3n8zt5r"));
    assert_eq!(
        found.addresses,
        ["urn:redmine:user:3", "mailto:w3n8zt5r@b9yr4wde.example"]
    );
    let got: Vec<(&str, &str, bool)> = found
        .calendars
        .iter()
        .map(|c| (c.href.as_str(), c.name.as_str(), c.read_only))
        .collect();
    assert_eq!(got, [("1/", "だ彼", false), ("2/", "だ彼 » から別", true)]);
    assert_eq!(fake.requests()[1].path, "/projects.json?limit=100&offset=0");
}

#[test]
fn redmine_writes_are_sent_as_json() {
    let fake = Fake::start(|_| Reply::new(204, ""));
    let mut server = redmine::connect(&redmine::account_url(&fake.origin), KEY);
    let (status, value) = server
        .service
        .transport()
        .call(
            "PUT",
            "issues/4.json",
            Some(&json!({"issue": {"subject": "フワフワし"}})),
        )
        .unwrap();
    assert_eq!(status, 204);
    assert_eq!(value, serde_json::Value::Null);
    let req = &fake.requests()[0];
    assert_eq!(req.path, "/issues/4.json");
    assert_eq!(req.header("content-type"), Some("application/json"));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&req.body).unwrap(),
        json!({"issue": {"subject": "フワフワし"}})
    );
}

#[test]
fn a_busy_service_is_asked_again_after_the_wait_it_names() {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let fake = Fake::start(move |_| {
        if seen.fetch_add(1, Ordering::SeqCst) == 0 {
            Reply::new(429, "").with("Retry-After", "1")
        } else {
            Reply::new(200, json!({"user": {"login": "w3n8zt5r"}}).to_string())
        }
    });
    let mut server = redmine::connect(&redmine::account_url(&fake.origin), KEY);
    let (status, value) = server
        .service
        .transport()
        .call("GET", "users/current.json", None)
        .unwrap();
    assert_eq!(status, 200);
    assert_eq!(value["user"]["login"], "w3n8zt5r");
    assert_eq!(count.load(Ordering::SeqCst), 2);
}
