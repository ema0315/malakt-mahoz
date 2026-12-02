mod fake;

use std::collections::HashSet;

use base64::Engine;
use fake::{Reply, Request, Server as Fake};
use malakt_caldav::http::{Found, Http};
use malakt_caldav::memory::{Memory, Shared};
use malakt_caldav::service::{self, Kind};
use malakt_caldav::{
    ical, Calendar, Changes, Fields, Input, Item, Local, Outcome, Server, WriteError,
};

const USER: &str = "q7xk2mvp";
const PASSWORD: &str = "w3n8zt5r";
const TASKS: &str = "/dav/cals/tasks/";

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)? + start;
    Some(&text[start..end])
}

fn multistatus(inner: &str) -> Reply {
    Reply::new(
        207,
        format!(
            "<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\">{inner}</d:multistatus>"
        ),
    )
}

fn etag_response(href: &str, etag: &str) -> String {
    format!(
        "<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:getetag>{}</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
        xml_escape(etag)
    )
}

fn calendars() -> String {
    let calendar = |href: &str, name: Option<&str>, comps: &str, privileges: &str| {
        let name = name.map_or(String::new(), |n| {
            format!("<d:displayname>{n}</d:displayname>")
        });
        format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop>\
             <d:resourcetype><d:collection/><c:calendar/></d:resourcetype>{name}\
             <c:supported-calendar-component-set>{comps}</c:supported-calendar-component-set>\
             <d:current-user-privilege-set>{privileges}</d:current-user-privilege-set>\
             </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        )
    };
    let home = "<d:response><d:href>/dav/cals/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>";
    let write = "<d:privilege><d:read/></d:privilege><d:privilege><d:write/></d:privilege>";
    let read = "<d:privilege><d:read/></d:privilege>";
    [
        home.to_owned(),
        calendar(TASKS, Some("民は"), "<c:comp name=\"VTODO\"/>", write),
        calendar(
            "/dav/cals/events/",
            Some("代表者"),
            "<c:comp name=\"VEVENT\"/>",
            write,
        ),
        calendar(
            "/dav/cals/x4kq9cbe/",
            None,
            "<c:comp name=\"VTODO\"/>",
            read,
        ),
    ]
    .concat()
}

fn handle(memory: &Shared, req: &Request) -> Reply {
    let expected = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{PASSWORD}"))
    );
    if req.header("authorization") != Some(expected.as_str()) {
        return Reply::new(401, "");
    }
    let mut m = memory.clone();
    match (req.method.as_str(), req.path.as_str()) {
        ("PROPFIND", "/.well-known/caldav") => Reply::new(301, "").with("Location", "/dav/"),
        ("PROPFIND", "/dav/") if req.body.contains("current-user-principal") => multistatus(
            "<d:response><d:href>/dav/</d:href><d:propstat><d:prop><d:current-user-principal><d:href>/dav/principals/u/</d:href></d:current-user-principal></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
        ),
        ("PROPFIND", "/dav/principals/u/") => multistatus(
            "<d:response><d:href>/dav/principals/u/</d:href><d:propstat><d:prop><c:calendar-home-set><d:href>/dav/cals/</d:href></c:calendar-home-set><c:calendar-user-address-set><d:href>mailto:q7xk2mvp@b9yr4wde.example</d:href></c:calendar-user-address-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
        ),
        ("PROPFIND", "/dav/cals/") => multistatus(&calendars()),
        ("PROPFIND", _) => Reply::new(404, ""),
        ("REPORT", path) if req.body.contains("sync-collection") => {
            let token = between(&req.body, "<d:sync-token>", "</d:sync-token>")
                .filter(|t| !t.is_empty());
            if !memory.lock().delta {
                return Reply::new(501, "");
            }
            if memory.lock().expired && token.is_some() {
                return Reply::new(
                    403,
                    "<d:error xmlns:d=\"DAV:\"><d:valid-sync-token/></d:error>",
                );
            }
            let (token, changed, removed) = match m.changes(path, token).unwrap() {
                Changes::Delta {
                    token,
                    changed,
                    removed,
                } => (token, changed, removed),
                Changes::Reset { token, all } => (token, all, Vec::new()),
                Changes::Full { .. } => unreachable!(),
            };
            let mut inner: String = changed.iter().map(|(h, e)| etag_response(h, e)).collect();
            for href in removed {
                inner.push_str(&format!(
                    "<d:response><d:href>{href}</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>"
                ));
            }
            inner.push_str(&format!("<d:sync-token>{token}</d:sync-token>"));
            multistatus(&inner)
        }
        ("REPORT", path) if req.body.contains("calendar-query") => {
            let all = memory
                .lock()
                .objects
                .iter()
                .filter(|(h, _)| h.starts_with(path) && h.as_str() != path)
                .map(|(h, (e, _))| etag_response(h, e))
                .collect::<String>();
            multistatus(&all)
        }
        ("REPORT", path) if req.body.contains("calendar-multiget") => {
            let mut hrefs = Vec::new();
            let mut rest = req.body.as_str();
            while let Some(href) = between(rest, "<d:href>", "</d:href>") {
                hrefs.push(href.to_owned());
                rest = &rest[rest.find("</d:href>").unwrap() + 9..];
            }
            let objects = m.fetch(path, &hrefs).unwrap();
            multistatus(
                &objects
                    .iter()
                    .map(|o| {
                        format!(
                            "<d:response><d:href>{}</d:href><d:propstat><d:prop><d:getetag>{}</d:getetag><c:calendar-data>{}</c:calendar-data></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
                            o.href,
                            xml_escape(&o.etag),
                            xml_escape(&o.ics)
                        )
                    })
                    .collect::<String>(),
            )
        }
        ("GET", path) => match m.get(path).unwrap() {
            Some(o) => Reply::new(200, o.ics).with("ETag", o.etag),
            None => Reply::new(404, ""),
        },
        ("PUT", path) => {
            let etag = req.header("if-match");
            match m.put(path, &req.body, etag) {
                Ok(Some(etag)) => Reply::new(201, "").with("ETag", etag),
                Ok(None) => Reply::new(204, ""),
                Err(WriteError::Conflict) => Reply::new(412, ""),
                Err(WriteError::Gone) => Reply::new(404, ""),
                Err(WriteError::Forbidden(_)) => Reply::new(403, "国民の厳粛な信託"),
                Err(WriteError::Other(e)) => Reply::new(500, e),
            }
        }
        ("DELETE", path) => match m.delete(path) {
            Ok(()) => Reply::new(204, ""),
            Err(WriteError::Gone) => Reply::new(404, ""),
            Err(WriteError::Forbidden(_)) => Reply::new(403, ""),
            Err(_) => Reply::new(500, ""),
        },
        _ => Reply::new(405, ""),
    }
}

fn caldav(memory: Memory) -> (Fake, Shared) {
    let shared = Shared::new(memory);
    let inside = shared.clone();
    let fake = Fake::start(move |req| handle(&inside, req));
    (fake, shared)
}

fn zone() -> jiff::tz::TimeZone {
    jiff::tz::TimeZone::fixed(jiff::tz::offset(9))
}

fn task(summary: &str) -> Fields {
    let mut f = Fields::empty();
    f.summary = summary.into();
    f.settle();
    f
}

fn remote_ics(uid: &str, summary: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//q7xk2mvp//EN\r\nBEGIN:VTODO\r\nUID:{uid}\r\nSUMMARY:{summary}\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\nEND:VCALENDAR\r\n"
    )
}

struct App {
    token: Option<String>,
    items: Vec<Item>,
    locals: Vec<Local>,
    moved: HashSet<String>,
}

impl App {
    fn new() -> Self {
        App {
            token: None,
            items: Vec::new(),
            locals: Vec::new(),
            moved: HashSet::new(),
        }
    }

    fn sync(&mut self, server: &mut Http) -> Outcome {
        let input = Input {
            calendars: vec![Calendar {
                id: "c1".into(),
                href: TASKS.into(),
                name: "民は".into(),
                token: self.token.clone(),
                read_only: false,
            }],
            items: self.items.clone(),
            locals: self.locals.clone(),
            moved: self.moved.clone(),
            zone: zone(),
            now: "2026-11-28T04:00:00Z".parse().unwrap(),
            normalize: |_| {},
        };
        let out = malakt_caldav::sync(server, &input);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        self.token = out.tokens[0].1.clone();
        self.items = out.items.clone();
        for u in &out.updates {
            if let Some(l) = self.locals.iter_mut().find(|l| l.key == u.key) {
                l.fields = u.fields.clone();
            }
        }
        out
    }
}

fn summary_on(memory: &Shared, href: &str) -> String {
    let ics = memory.lock().ics(href).unwrap().to_owned();
    ical::parse(&ics, &zone()).unwrap().unwrap().fields.summary
}

#[test]
fn discovery_follows_the_well_known_address_to_the_task_calendars() {
    let (fake, _) = caldav(Memory::new());
    let found = Http::discover(&fake.origin, USER, PASSWORD).unwrap();
    assert_eq!(found.base, format!("{}/dav/", fake.origin));
    assert_eq!(
        found.calendars,
        [
            Found {
                href: TASKS.into(),
                name: "民は".into(),
                read_only: false,
            },
            Found {
                href: "/dav/cals/x4kq9cbe/".into(),
                name: "x4kq9cbe".into(),
                read_only: true,
            },
        ]
    );
    assert_eq!(
        found.addresses,
        [
            "mailto:q7xk2mvp@b9yr4wde.example".to_owned(),
            format!("{}/dav/principals/u/", fake.origin),
        ]
    );
    assert_eq!(found.user, None);
    let paths: Vec<(String, String)> = fake
        .requests()
        .into_iter()
        .map(|r| (r.method, r.path))
        .collect();
    assert_eq!(
        paths,
        [
            ("PROPFIND", "/"),
            ("PROPFIND", "/.well-known/caldav"),
            ("PROPFIND", "/dav/"),
            ("PROPFIND", "/dav/principals/u/"),
            ("PROPFIND", "/dav/cals/"),
        ]
        .map(|(m, p)| (m.to_owned(), p.to_owned()))
    );
}

#[test]
fn discovery_through_the_service_picks_caldav_for_a_plain_address() {
    let (fake, _) = caldav(Memory::new());
    assert_eq!(Kind::of(&fake.origin), Kind::CalDav);
    let found = service::discover(&fake.origin, USER, PASSWORD).unwrap();
    assert_eq!(found.calendars.len(), 2);
}

#[test]
fn a_task_made_here_is_created_on_the_server() {
    let (fake, memory) = caldav(Memory::new());
    let mut server = Http::new(&format!("{}/dav/", fake.origin), USER, PASSWORD);
    let mut app = App::new();
    app.locals.push(Local {
        key: "k1".into(),
        calendar: "c1".into(),
        uid: "u7r2mx".into(),
        fields: task("日本国民は"),
    });
    let out = app.sync(&mut server);
    let href = format!("{TASKS}u7r2mx.ics");
    assert_eq!(out.items.len(), 1);
    assert_eq!(out.items[0].href, href);
    assert_eq!(out.items[0].key.as_deref(), Some("k1"));
    assert!(!out.items[0].etag.is_empty());
    assert_eq!(summary_on(&memory, &href), "日本国民は");
    let put = fake
        .requests()
        .into_iter()
        .find(|r| r.method == "PUT")
        .unwrap();
    assert_eq!(put.header("if-none-match"), Some("*"));
    assert_eq!(
        put.header("content-type"),
        Some("text/calendar; charset=utf-8")
    );
    assert!(app.token.is_some());
}

#[test]
fn server_tasks_come_in_and_edits_go_back_with_the_etag() {
    let (fake, memory) = caldav(Memory::new());
    let href = format!("{TASKS}r5.ics");
    memory.lock().edit(&href, &remote_ics("r5", "正当に選挙"));
    let mut server = Http::new(&format!("{}/dav/", fake.origin), USER, PASSWORD);
    let mut app = App::new();
    let out = app.sync(&mut server);
    assert_eq!(out.items.len(), 1);
    assert_eq!(out.items[0].base.summary, "正当に選挙");
    assert_eq!(out.items[0].key, None);
    app.items[0].key = Some("k9".into());
    app.locals.push(Local {
        key: "k9".into(),
        calendar: "c1".into(),
        uid: "r5".into(),
        fields: out.items[0].base.clone(),
    });
    let etag = app.items[0].etag.clone();
    app.locals[0].fields.summary = "された国会".into();
    app.sync(&mut server);
    assert_eq!(summary_on(&memory, &href), "された国会");
    let put = fake
        .requests()
        .into_iter()
        .find(|r| r.method == "PUT")
        .unwrap();
    assert_eq!(put.header("if-match"), Some(etag.as_str()));
    memory
        .lock()
        .edit(&href, &remote_ics("r5", "における代表者"));
    let out = app.sync(&mut server);
    assert_eq!(out.updates.len(), 1);
    assert_eq!(app.locals[0].fields.summary, "における代表者");
}

#[test]
fn server_deletions_come_in_as_deletes() {
    let (fake, memory) = caldav(Memory::new());
    let href = format!("{TASKS}d1.ics");
    memory.lock().edit(&href, &remote_ics("d1", "を通じて行動"));
    let mut server = Http::new(&format!("{}/dav/", fake.origin), USER, PASSWORD);
    let mut app = App::new();
    let out = app.sync(&mut server);
    app.items[0].key = Some("k1".into());
    app.locals.push(Local {
        key: "k1".into(),
        calendar: "c1".into(),
        uid: "d1".into(),
        fields: out.items[0].base.clone(),
    });
    memory.lock().remove(&href);
    let out = app.sync(&mut server);
    assert_eq!(out.deletes.len(), 1);
    assert_eq!(out.deletes[0].key, "k1");
    assert!(out.items.is_empty());
}

#[test]
fn a_task_moved_away_is_deleted_on_the_server() {
    let (fake, memory) = caldav(Memory::new());
    let mut server = Http::new(&format!("{}/dav/", fake.origin), USER, PASSWORD);
    let mut app = App::new();
    app.locals.push(Local {
        key: "k1".into(),
        calendar: "c1".into(),
        uid: "m3".into(),
        fields: task("われらとわれら"),
    });
    app.sync(&mut server);
    let href = format!("{TASKS}m3.ics");
    assert!(memory.lock().ics(&href).is_some());
    app.locals.clear();
    app.moved.insert("k1".into());
    let out = app.sync(&mut server);
    assert!(out.items.is_empty());
    assert!(memory.lock().ics(&href).is_none());
    assert!(fake
        .requests()
        .iter()
        .any(|r| r.method == "DELETE" && r.path == href));
}

#[test]
fn servers_without_sync_collection_are_listed_with_a_calendar_query() {
    let mut memory = Memory::new();
    memory.delta = false;
    let (fake, shared) = caldav(memory);
    let href = format!("{TASKS}f1.ics");
    shared
        .lock()
        .edit(&href, &remote_ics("f1", "の子孫のために"));
    let mut server = Http::new(&format!("{}/dav/", fake.origin), USER, PASSWORD);
    match server.changes(TASKS, None).unwrap() {
        Changes::Full { all } => {
            assert_eq!(
                all,
                [(href.clone(), shared.lock().objects[&href].0.clone())]
            )
        }
        other => panic!("{other:?}"),
    }
    let mut app = App::new();
    let out = app.sync(&mut server);
    assert_eq!(app.token, None);
    assert_eq!(out.items[0].base.summary, "の子孫のために");
}

#[test]
fn sync_tokens_give_only_what_changed() {
    let (fake, memory) = caldav(Memory::new());
    let (a, b) = (format!("{TASKS}a.ics"), format!("{TASKS}b.ics"));
    memory.lock().edit(&a, &remote_ics("a", "諸国民"));
    memory.lock().edit(&b, &remote_ics("b", "との協和"));
    let mut server = Http::new(&format!("{}/dav/", fake.origin), USER, PASSWORD);
    let token = match server.changes(TASKS, None).unwrap() {
        Changes::Reset { token, all } => {
            assert_eq!(all.len(), 2);
            token
        }
        other => panic!("{other:?}"),
    };
    memory.lock().edit(&a, &remote_ics("a", "による成果"));
    memory.lock().remove(&b);
    match server.changes(TASKS, Some(&token)).unwrap() {
        Changes::Delta {
            changed, removed, ..
        } => {
            assert_eq!(changed.iter().map(|c| &c.0).collect::<Vec<_>>(), [&a]);
            assert_eq!(removed, [b]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_expired_sync_token_starts_over() {
    let (fake, memory) = caldav(Memory::new());
    let a = format!("{TASKS}a.ics");
    memory.lock().edit(&a, &remote_ics("a", "わが国全土"));
    memory.lock().expired = true;
    let mut server = Http::new(&format!("{}/dav/", fake.origin), USER, PASSWORD);
    match server.changes(TASKS, Some("q2")).unwrap() {
        Changes::Reset { all, .. } => assert_eq!(all.len(), 1),
        other => panic!("{other:?}"),
    }
}

#[test]
fn get_put_and_delete_report_what_the_server_said() {
    let (fake, memory) = caldav(Memory::new());
    let href = format!("{TASKS}g1.ics");
    let mut server = Http::new(&format!("{}/dav/", fake.origin), USER, PASSWORD);
    assert_eq!(server.get(&href).unwrap(), None);
    let etag = server
        .put(&href, &remote_ics("g1", "自由のもたらす"), None)
        .unwrap()
        .unwrap();
    let got = server.get(&href).unwrap().unwrap();
    assert_eq!(got.etag, etag);
    assert_eq!(got.href, href);
    assert!(got.ics.contains("SUMMARY:自由のもたらす"));
    assert_eq!(
        server.put(&href, &remote_ics("g1", "恵沢"), None),
        Err(WriteError::Conflict)
    );
    let unquoted = etag.trim_matches('"').to_owned();
    assert!(server
        .put(&href, &remote_ics("g1", "恵沢"), Some(&unquoted))
        .is_ok());
    assert_eq!(
        server.put(&href, &remote_ics("g1", "確保"), Some(&etag)),
        Err(WriteError::Conflict)
    );
    server.delete(&href).unwrap();
    assert_eq!(server.get(&href).unwrap(), None);
    memory.lock().read_only = true;
    assert_eq!(
        server.put(&href, &remote_ics("g1", "確保"), None),
        Err(WriteError::Forbidden("国民の厳粛な信託".into()))
    );
    memory.lock().edit(&href, &remote_ics("g1", "確保"));
    assert_eq!(
        server.delete(&href),
        Err(WriteError::Forbidden(String::new()))
    );
}

#[test]
fn a_write_without_an_etag_reads_the_task_back() {
    let mut memory = Memory::new();
    memory.no_etag = true;
    let (fake, shared) = caldav(memory);
    let mut server = Http::new(&format!("{}/dav/", fake.origin), USER, PASSWORD);
    let mut app = App::new();
    app.locals.push(Local {
        key: "k1".into(),
        calendar: "c1".into(),
        uid: "n1".into(),
        fields: task("政府の行為"),
    });
    let out = app.sync(&mut server);
    let href = format!("{TASKS}n1.ics");
    assert_eq!(out.items[0].etag, shared.lock().objects[&href].0);
    assert!(fake
        .requests()
        .iter()
        .any(|r| r.method == "GET" && r.path == href));
}

#[test]
fn many_tasks_are_fetched_in_chunks_of_a_hundred() {
    let (fake, memory) = caldav(Memory::new());
    for i in 0..150 {
        memory.lock().edit(
            &format!("{TASKS}p{i}.ics"),
            &remote_ics(&format!("p{i}"), "戦争"),
        );
    }
    let mut server = Http::new(&format!("{}/dav/", fake.origin), USER, PASSWORD);
    let mut app = App::new();
    let out = app.sync(&mut server);
    assert_eq!(out.items.len(), 150);
    let multigets = fake
        .requests()
        .iter()
        .filter(|r| r.body.contains("calendar-multiget"))
        .count();
    assert_eq!(multigets, 2);
}

#[test]
fn connect_gives_a_caldav_server_for_a_plain_address() {
    let (fake, memory) = caldav(Memory::new());
    let href = format!("{TASKS}c1.ics");
    memory.lock().edit(&href, &remote_ics("c1", "惨禍"));
    let mut server = service::connect(&format!("{}/dav/", fake.origin), USER, PASSWORD);
    let got = server.get(&href).unwrap().unwrap();
    assert!(got.ics.contains("SUMMARY:惨禍"));
}
