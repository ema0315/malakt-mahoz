use malakt_words::say;
use serde_json::Value;

#[cfg(feature = "desktop")]
use crate::forge::direct;
use crate::link::forge::{encode, Kind, Link, Service};
#[cfg(feature = "desktop")]
use crate::shell::Spec;
use crate::watch::{format_time, parse_time, Activity, Snapshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Garbled<'a> {
    NotJson(&'a str, &'a str),
    Empty(&'a str),
}

impl Garbled<'_> {
    pub fn headline(self) -> String {
        match self {
            Self::NotJson(service, e) => say!(
                "{service} の返事を JSON として読めませんでした: {e}",
                service,
                e
            ),
            Self::Empty(service) => say!("{service} の返事に中身がありませんでした", service),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        crate::brief(error).starts_with(&self.headline())
    }
}

impl Link {
    pub fn watchable(&self) -> bool {
        match (self.service, &self.kind) {
            (Service::Svn, _) | (Service::BitbucketServer, Kind::Issue(_)) => false,
            (_, Kind::Issue(_) | Kind::Pull(_)) => true,
            _ => false,
        }
    }

    fn watch_paths(&self) -> Vec<String> {
        match (self.service, &self.kind) {
            (Service::GitLab, Kind::Issue(n) | Kind::Pull(n)) => {
                let base = format!("projects/{}", encode(&self.parts.join("/")));
                let what = match self.kind {
                    Kind::Issue(_) => "issues",
                    _ => "merge_requests",
                };
                vec![
                    format!("{base}/{what}/{n}"),
                    format!("{base}/{what}/{n}/notes?sort=desc&per_page=100"),
                ]
            }
            (Service::Gitea, Kind::Issue(n) | Kind::Pull(n)) => {
                let base = format!("repos/{}", self.repo_path());
                let what = match self.kind {
                    Kind::Issue(_) => "issues",
                    _ => "pulls",
                };
                vec![
                    format!("{base}/{what}/{n}"),
                    format!("{base}/issues/{n}/comments"),
                ]
            }
            _ => Vec::new(),
        }
    }

    #[cfg(feature = "desktop")]
    pub fn watch_commands(&self, login: Option<&str>) -> Vec<Spec> {
        if !self.watchable() {
            return Vec::new();
        }
        match self.service {
            Service::GitLab => {
                let host = self.host().to_owned();
                let env = [("NO_PROMPT", "1"), ("GITLAB_HOST", host.as_str())];
                self.watch_paths()
                    .iter()
                    .map(|path| direct("glab", &["api", "--hostname", &host, path], &env))
                    .collect()
            }
            Service::Gitea => match login {
                Some(login) => self
                    .watch_paths()
                    .iter()
                    .map(|path| direct("tea", &["api", "--login", login, path], &[]))
                    .collect(),
                None => Vec::new(),
            },
            Service::Azure => self.commands(None),
            Service::Bitbucket | Service::BitbucketServer | Service::Svn => Vec::new(),
        }
    }

    pub fn watch_requests(&self) -> Vec<String> {
        if !self.watchable() {
            return Vec::new();
        }
        match self.service {
            Service::GitLab => self
                .watch_paths()
                .iter()
                .map(|path| format!("{}/api/v4/{path}", self.origin))
                .collect(),
            Service::Gitea => self
                .watch_paths()
                .iter()
                .map(|path| format!("{}/api/v1/{path}", self.origin))
                .collect(),
            Service::Bitbucket | Service::BitbucketServer => self.api_requests(),
            Service::Azure | Service::Svn => Vec::new(),
        }
    }

    pub fn watch_snapshot(&self, outputs: &[String]) -> Result<Snapshot, String> {
        let mut values = Vec::new();
        for output in outputs {
            let value: Value = serde_json::from_str(output.trim())
                .map_err(|e| Garbled::NotJson(self.service.name(), &e.to_string()).headline())?;
            values.push(value);
        }
        let main = values
            .first()
            .filter(|v| v.is_object())
            .ok_or_else(|| Garbled::Empty(self.service.name()).headline())?;
        let extra = values.get(1).unwrap_or(&Value::Null);
        let pull = matches!(self.kind, Kind::Pull(_));
        let (title, state, mut events) = match self.service {
            Service::GitLab => gitlab(main, extra, pull),
            Service::Gitea => gitea(main, extra, pull),
            Service::Bitbucket => bitbucket(main, extra, pull),
            Service::BitbucketServer => bitbucket_server(main, extra),
            Service::Azure if pull => azure_pull(main, extra),
            Service::Azure => azure_work_item(main),
            Service::Svn => return Err(say!("Subversion のリンクは定期チェックで見ません").into()),
        };
        events.retain(|e| !e.at.is_empty());
        events.sort_by(|a, b| a.at.cmp(&b.at));
        Ok(Snapshot {
            title,
            state,
            events,
        })
    }
}

fn text(v: &Value, keys: &[&str]) -> String {
    let mut v = v;
    for key in keys {
        match v.get(key) {
            Some(next) => v = next,
            None => return String::new(),
        }
    }
    v.as_str().unwrap_or_default().to_owned()
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool) == Some(true)
}

fn at(raw: &str) -> String {
    parse_time(raw).map(format_time).unwrap_or_default()
}

fn at_millis(v: &Value) -> String {
    v.as_i64()
        .map(|ms| format_time(ms.div_euclid(1000)))
        .unwrap_or_default()
}

fn items(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(items) => items.clone(),
        _ => v
            .get("values")
            .or_else(|| v.get("value"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    }
}

fn event(at: String, who: String, what: impl Into<String>, body: String) -> Activity {
    Activity {
        at,
        who,
        what: what.into(),
        body,
    }
}

fn open_label(draft: bool) -> String {
    if draft {
        "オープン・下書き".into()
    } else {
        "オープン".into()
    }
}

fn place(path: &str, line: Option<u64>) -> String {
    match line {
        Some(line) => format!("{path}:{line}"),
        None => path.to_owned(),
    }
}

fn closing(events: &mut Vec<Activity>, merged_at: &str, closed_at: &str) {
    if !merged_at.is_empty() {
        events.push(event(at(merged_at), String::new(), "マージ", String::new()));
    } else if !closed_at.is_empty() {
        events.push(event(
            at(closed_at),
            String::new(),
            "クローズ",
            String::new(),
        ));
    }
}

fn gitlab(main: &Value, notes: &Value, pull: bool) -> (String, String, Vec<Activity>) {
    let state = match text(main, &["state"]).as_str() {
        "merged" => "マージ済み".to_owned(),
        "closed" => "クローズ".to_owned(),
        "locked" => "ロック".to_owned(),
        _ => open_label(pull && (flag(main, "draft") || flag(main, "work_in_progress"))),
    };
    let events = items(notes)
        .iter()
        .map(|n| {
            let what = if flag(n, "system") {
                "記録".to_owned()
            } else if text(n, &["type"]) == "DiffNote" {
                let path = text(n, &["position", "new_path"]);
                let line = n.get("position").and_then(|p| {
                    p.get("new_line")
                        .and_then(Value::as_u64)
                        .or_else(|| p.get("old_line").and_then(Value::as_u64))
                });
                format!("コードへのコメント（{}）", place(&path, line))
            } else {
                "コメント".to_owned()
            };
            event(
                at(&text(n, &["created_at"])),
                text(n, &["author", "username"]),
                what,
                text(n, &["body"]),
            )
        })
        .collect();
    (text(main, &["title"]), state, events)
}

fn gitea(main: &Value, comments: &Value, pull: bool) -> (String, String, Vec<Activity>) {
    let merged = pull && flag(main, "merged");
    let state = if merged {
        "マージ済み".to_owned()
    } else if text(main, &["state"]) == "closed" {
        "クローズ".to_owned()
    } else {
        open_label(pull && flag(main, "draft"))
    };
    let mut events: Vec<Activity> = items(comments)
        .iter()
        .map(|c| {
            event(
                at(&text(c, &["created_at"])),
                text(c, &["user", "login"]),
                "コメント",
                text(c, &["body"]),
            )
        })
        .collect();
    let merged_at = if merged {
        text(main, &["merged_at"])
    } else {
        String::new()
    };
    closing(&mut events, &merged_at, &text(main, &["closed_at"]));
    (text(main, &["title"]), state, events)
}

fn bitbucket(main: &Value, comments: &Value, pull: bool) -> (String, String, Vec<Activity>) {
    let raw = text(main, &["state"]);
    let state = if pull {
        match raw.as_str() {
            "MERGED" => "マージ済み".to_owned(),
            "DECLINED" => "クローズ（却下）".to_owned(),
            "SUPERSEDED" => "クローズ（置き換え）".to_owned(),
            _ => open_label(flag(main, "draft")),
        }
    } else {
        match raw.as_str() {
            "new" => "新規".to_owned(),
            "open" => "オープン".to_owned(),
            "resolved" => "解決済み".to_owned(),
            "on hold" => "保留".to_owned(),
            "invalid" => "無効".to_owned(),
            "duplicate" => "重複".to_owned(),
            "wontfix" => "対応しない".to_owned(),
            "closed" => "クローズ".to_owned(),
            _ => raw,
        }
    };
    let events = items(comments)
        .iter()
        .filter(|c| !flag(c, "deleted"))
        .map(|c| {
            let what = match c.get("inline") {
                Some(inline) if inline.is_object() => {
                    let line = inline
                        .get("to")
                        .filter(|v| !v.is_null())
                        .or_else(|| inline.get("from"))
                        .and_then(Value::as_u64);
                    format!(
                        "コードへのコメント（{}）",
                        place(&text(inline, &["path"]), line)
                    )
                }
                _ => "コメント".to_owned(),
            };
            event(
                at(&text(c, &["created_on"])),
                text(c, &["user", "display_name"]),
                what,
                text(c, &["content", "raw"]),
            )
        })
        .collect();
    (text(main, &["title"]), state, events)
}

fn bitbucket_server(main: &Value, activities: &Value) -> (String, String, Vec<Activity>) {
    let state = match text(main, &["state"]).as_str() {
        "MERGED" => "マージ済み".to_owned(),
        "DECLINED" => "クローズ（却下）".to_owned(),
        _ => open_label(flag(main, "draft")),
    };
    let events = items(activities)
        .iter()
        .filter_map(|a| {
            let what = match text(a, &["action"]).as_str() {
                "COMMENTED" => match a.get("commentAnchor") {
                    Some(anchor) if anchor.is_object() => format!(
                        "コードへのコメント（{}）",
                        place(
                            &text(anchor, &["path"]),
                            anchor.get("line").and_then(Value::as_u64)
                        )
                    ),
                    _ => "コメント".to_owned(),
                },
                "APPROVED" => "レビュー（承認）".to_owned(),
                "UNAPPROVED" => "レビュー（承認の取り消し）".to_owned(),
                "REVIEWED" => "レビュー（修正の依頼）".to_owned(),
                "RESCOPED" => "コミット".to_owned(),
                "MERGED" => "マージ".to_owned(),
                "DECLINED" => "却下".to_owned(),
                "REOPENED" => "再オープン".to_owned(),
                _ => return None,
            };
            Some(event(
                at_millis(a.get("createdDate").unwrap_or(&Value::Null)),
                text(a, &["user", "displayName"]),
                what,
                text(a, &["comment", "text"]),
            ))
        })
        .collect();
    (text(main, &["title"]), state, events)
}

fn azure_pull(main: &Value, threads: &Value) -> (String, String, Vec<Activity>) {
    let status = text(main, &["status"]);
    let state = match status.as_str() {
        "completed" => "マージ済み".to_owned(),
        "abandoned" => "クローズ（破棄）".to_owned(),
        _ => open_label(flag(main, "isDraft")),
    };
    let mut events = Vec::new();
    for thread in items(threads) {
        if flag(&thread, "isDeleted") {
            continue;
        }
        let file = thread.get("threadContext").and_then(|c| {
            let path = text(c, &["filePath"]);
            let line = c
                .get("rightFileStart")
                .and_then(|s| s.get("line"))
                .and_then(Value::as_u64)
                .or_else(|| {
                    c.get("leftFileStart")
                        .and_then(|s| s.get("line"))
                        .and_then(Value::as_u64)
                });
            (!path.is_empty()).then(|| place(path.trim_start_matches('/'), line))
        });
        let comments = thread
            .get("comments")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for c in comments.iter().filter(|c| !flag(c, "isDeleted")) {
            let what = if text(c, &["commentType"]) == "system" {
                "記録".to_owned()
            } else {
                match &file {
                    Some(place) => format!("コードへのコメント（{place}）"),
                    None => "コメント".to_owned(),
                }
            };
            events.push(event(
                at(&text(c, &["publishedDate"])),
                text(c, &["author", "displayName"]),
                what,
                text(c, &["content"]),
            ));
        }
    }
    let closed = text(main, &["closedDate"]);
    match status.as_str() {
        "completed" => closing(&mut events, &closed, ""),
        "abandoned" => closing(&mut events, "", &closed),
        _ => {}
    }
    (text(main, &["title"]), state, events)
}

fn azure_work_item(main: &Value) -> (String, String, Vec<Activity>) {
    let fields = main.get("fields").unwrap_or(&Value::Null);
    let field = |key: &str| text(fields, &[key]);
    let who = match fields.get("System.ChangedBy") {
        Some(Value::String(who)) => who.split(" <").next().unwrap_or_default().to_owned(),
        Some(who) => text(who, &["displayName"]),
        None => String::new(),
    };
    let events = vec![event(
        at(&field("System.ChangedDate")),
        who,
        "更新",
        strip_tags(&field("System.History")),
    )];
    (field("System.Title"), field("System.State"), events)
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::forge::parse_link;
    use crate::watch::Mark;

    fn link(url: &str) -> Link {
        parse_link(url).unwrap_or_else(|| panic!("{url}"))
    }

    fn snapshot(url: &str, outputs: &[Value]) -> Snapshot {
        let outputs: Vec<String> = outputs.iter().map(Value::to_string).collect();
        link(url).watch_snapshot(&outputs).unwrap()
    }

    fn whats(s: &Snapshot) -> Vec<String> {
        s.events
            .iter()
            .map(|e| format!("{} {} {}: {}", e.at, e.who, e.what, e.body))
            .collect()
    }

    #[test]
    fn only_issues_pulls_and_work_items_are_watched() {
        for url in [
            "https://gitlab.com/g/p/-/issues/1",
            "https://gitlab.com/g/p/-/merge_requests/2",
            "https://codeberg.org/o/r/issues/5",
            "https://codeberg.org/o/r/pulls/6",
            "https://bitbucket.org/ws/r/issues/3",
            "https://bitbucket.org/ws/r/pull-requests/4",
            "https://git.ij8nrifm.example/projects/P/repos/r/pull-requests/9",
            "https://dev.azure.com/org/proj/_workitems/edit/7",
            "https://dev.azure.com/org/proj/_git/repo/pullrequest/8",
        ] {
            assert!(link(url).watchable(), "{url}");
        }
        for url in [
            "https://gitlab.com/g/p",
            "https://gitlab.com/g/p/-/blob/main/a.rs",
            "https://codeberg.org/o/r/commit/0123456789abcdef0123456789abcdef01234567",
            "svn://svn.ij8nrifm.example/repo/trunk",
        ] {
            let link = link(url);
            assert!(!link.watchable(), "{url}");
            assert!(link.watch_commands(Some("cb")).is_empty(), "{url}");
            assert!(link.watch_requests().is_empty(), "{url}");
        }
    }

    #[test]
    fn each_service_is_read_as_json() {
        let displays = |url: &str, login: Option<&str>| -> Vec<String> {
            link(url)
                .watch_commands(login)
                .into_iter()
                .map(|s| s.display)
                .collect()
        };
        assert_eq!(
            displays("https://gitlab.ij8nrifm.example/g/sub/p/-/merge_requests/2", None),
            vec![
                "glab api --hostname gitlab.ij8nrifm.example projects/g%2Fsub%2Fp/merge_requests/2",
                "glab api --hostname gitlab.ij8nrifm.example projects/g%2Fsub%2Fp/merge_requests/2/notes?sort=desc&per_page=100",
            ]
        );
        let gitlab =
            link("https://gitlab.ij8nrifm.example/g/sub/p/-/issues/1").watch_commands(None);
        assert!(gitlab[0]
            .env
            .contains(&("GITLAB_HOST".into(), "gitlab.ij8nrifm.example".into())));
        assert_eq!(
            displays("https://codeberg.org/o/r/pulls/6", Some("cb")),
            vec![
                "tea api --login cb repos/o/r/pulls/6",
                "tea api --login cb repos/o/r/issues/6/comments",
            ]
        );
        assert!(displays("https://codeberg.org/o/r/pulls/6", None).is_empty());
        assert_eq!(
            link("https://codeberg.org/o/r/pulls/6").watch_requests(),
            vec![
                "https://codeberg.org/api/v1/repos/o/r/pulls/6",
                "https://codeberg.org/api/v1/repos/o/r/issues/6/comments",
            ]
        );
        assert_eq!(
            link("https://gitlab.com/g/p/-/issues/1").watch_requests(),
            vec![
                "https://gitlab.com/api/v4/projects/g%2Fp/issues/1",
                "https://gitlab.com/api/v4/projects/g%2Fp/issues/1/notes?sort=desc&per_page=100",
            ]
        );
        assert_eq!(
            link("https://bitbucket.org/ws/r/pull-requests/4").watch_requests(),
            vec![
                "https://api.bitbucket.org/2.0/repositories/ws/r/pullrequests/4",
                "https://api.bitbucket.org/2.0/repositories/ws/r/pullrequests/4/comments?pagelen=100&sort=-created_on",
            ]
        );
        assert!(displays("https://bitbucket.org/ws/r/pull-requests/4", None).is_empty());
        let azure = displays(
            "https://dev.azure.com/org/proj/_git/repo/pullrequest/8",
            None,
        );
        assert_eq!(azure.len(), 2);
        assert!(azure[0].starts_with("az repos pr show --id 8"), "{azure:?}");
        assert!(azure[1].contains("pullRequestThreads"), "{azure:?}");
        assert!(azure.iter().all(|d| d.contains("--output json")));
        let item = displays("https://dev.azure.com/org/proj/_workitems/edit/7", None);
        assert!(
            item[0].starts_with("az boards work-item show --id 7"),
            "{item:?}"
        );
    }

    #[test]
    fn gitlab_notes_become_activities() {
        let s = snapshot(
            "https://gitlab.com/g/p/-/merge_requests/2",
            &[
                json!({"title": "当時は何という", "state": "opened", "draft": true}),
                json!([
                    {"author": {"username": "epjomkef"}, "created_at": "2026-11-25T10:00:00.000Z", "body": "ーニャー", "system": false},
                    {"author": {"username": "hiuc3lgt"}, "created_at": "2026-11-25T09:00:00.000+09:00", "body": "added 1 commit", "system": true},
                    {"author": {"username": "epjomkef"}, "created_at": "2026-11-25T11:00:00Z", "body": "None は記憶して", "system": false,
                     "type": "DiffNote", "position": {"new_path": "src/a.rs", "new_line": 12}},
                ]),
            ],
        );
        assert_eq!(s.title, "当時は何という");
        assert_eq!(s.state, "オープン・下書き");
        assert_eq!(
            whats(&s),
            vec![
                "2026-11-25T00:00:00Z hiuc3lgt 記録: added 1 commit",
                "2026-11-25T10:00:00Z epjomkef コメント: ーニャー",
                "2026-11-25T11:00:00Z epjomkef コードへのコメント（src/a.rs:12）: None は記憶して",
            ]
        );
        let merged = snapshot(
            "https://gitlab.com/g/p/-/merge_requests/2",
            &[json!({"title": "t", "state": "merged"}), json!([])],
        );
        assert_eq!(merged.state, "マージ済み");
        let closed = snapshot(
            "https://gitlab.com/g/p/-/issues/1",
            &[json!({"title": "t", "state": "closed"}), json!([])],
        );
        assert_eq!(closed.state, "クローズ");
    }

    #[test]
    fn a_gitlab_comment_on_a_removed_line_shows_its_old_line() {
        let s = snapshot(
            "https://gitlab.com/v8kq2t/n4hw7c/-/merge_requests/2",
            &[
                json!({"title": "t", "state": "opened"}),
                json!([
                    {"author": {"username": "b6tyq0ze"}, "created_at": "2026-11-25T11:00:00Z", "body": "かしその当", "system": false,
                     "type": "DiffNote", "position": {"new_path": "src/r2vh.rs", "new_line": null, "old_line": 41}},
                ]),
            ],
        );
        assert_eq!(
            whats(&s),
            vec!["2026-11-25T11:00:00Z b6tyq0ze コードへのコメント（src/r2vh.rs:41）: かしその当"]
        );
    }

    #[test]
    fn gitea_comments_and_merges_become_activities() {
        let s = snapshot(
            "https://codeberg.org/o/r/pulls/6",
            &[
                json!({"title": "れは", "state": "closed", "merged": true,
                       "merged_at": "2026-11-26T00:00:00+09:00", "closed_at": "2026-11-26T00:00:00+09:00"}),
                json!([{"user": {"login": "zk89v9qz"}, "created_at": "2026-11-25T12:00:00Z", "body": "LGTM"}]),
            ],
        );
        assert_eq!(s.state, "マージ済み");
        assert_eq!(
            whats(&s),
            vec![
                "2026-11-25T12:00:00Z zk89v9qz コメント: LGTM",
                "2026-11-25T15:00:00Z  マージ: ",
            ]
        );
        let issue = snapshot(
            "https://codeberg.org/o/r/issues/5",
            &[
                json!({"title": "ある吾", "state": "closed", "closed_at": "2026-11-26T00:00:00Z"}),
                json!([]),
            ],
        );
        assert_eq!(issue.state, "クローズ");
        assert_eq!(whats(&issue), vec!["2026-11-26T00:00:00Z  クローズ: "]);
    }

    #[test]
    fn bitbucket_comments_become_activities() {
        let s = snapshot(
            "https://bitbucket.org/ws/r/pull-requests/4",
            &[
                json!({"title": "れは", "state": "DECLINED"}),
                json!({"values": [
                    {"user": {"display_name": "Hiuc3lgt"}, "created_on": "2026-11-30T01:00:00.123456+00:00", "content": {"raw": "いいね"}},
                    {"user": {"display_name": "Hiuc3lgt"}, "created_on": "2026-11-30T02:00:00+00:00", "content": {"raw": "ニャー"}, "deleted": true},
                    {"user": {"display_name": "Y882874c"}, "created_on": "2026-11-30T03:00:00+00:00", "content": {"raw": "ここ"},
                     "inline": {"path": "a.py", "to": null, "from": 4}},
                ]}),
            ],
        );
        assert_eq!(s.state, "クローズ（却下）");
        assert_eq!(
            whats(&s),
            vec![
                "2026-11-30T01:00:00Z Hiuc3lgt コメント: いいね",
                "2026-11-30T03:00:00Z Y882874c コードへのコメント（a.py:4）: ここ",
            ]
        );
        let issue = snapshot(
            "https://bitbucket.org/ws/r/issues/3",
            &[
                json!({"title": "t", "state": "resolved"}),
                json!({"values": []}),
            ],
        );
        assert_eq!(issue.state, "解決済み");
    }

    #[test]
    fn bitbucket_server_activities_become_activities() {
        let s = snapshot(
            "https://git.ij8nrifm.example/projects/P/repos/r/pull-requests/9",
            &[
                json!({"title": "れは", "state": "OPEN", "draft": false}),
                json!({"values": [
                    {"action": "APPROVED", "createdDate": 1_764_464_400_000_i64, "user": {"displayName": "Quiwsfox"}},
                    {"action": "COMMENTED", "createdDate": 1_764_460_800_000_i64, "user": {"displayName": "Quiwsfox"},
                     "comment": {"text": "という話であ"}, "commentAnchor": {"path": "b.rs", "line": 3}},
                    {"action": "UPDATED", "createdDate": 1_764_457_200_000_i64, "user": {"displayName": "Quiwsfox"}},
                ]}),
            ],
        );
        assert_eq!(s.state, "オープン");
        assert_eq!(
            whats(&s),
            vec![
                "2025-11-30T00:00:00Z Quiwsfox コードへのコメント（b.rs:3）: という話であ",
                "2025-11-30T01:00:00Z Quiwsfox レビュー（承認）: ",
            ]
        );
    }

    #[test]
    fn an_azure_comment_on_a_removed_line_shows_its_left_line() {
        let s = snapshot(
            "https://dev.azure.com/z5rm1x/c9pd3k/_git/h2ye6w/pullrequest/8",
            &[
                json!({"title": "t", "status": "active"}),
                json!({"value": [
                    {"threadContext": {"filePath": "/src/m5je.rs", "rightFileStart": null, "leftFileStart": {"line": 19}},
                     "comments": [{"author": {"displayName": "Jx7cv2nd"}, "publishedDate": "2026-11-25T00:00:00Z",
                                   "content": "かもあとで", "commentType": "text"}]},
                ]}),
            ],
        );
        assert_eq!(
            whats(&s),
            vec!["2026-11-25T00:00:00Z Jx7cv2nd コードへのコメント（src/m5je.rs:19）: かもあとで"]
        );
    }

    #[test]
    fn azure_threads_and_work_items_become_activities() {
        let s = snapshot(
            "https://dev.azure.com/org/proj/_git/repo/pullrequest/8",
            &[
                json!({"title": "れは", "status": "completed", "closedDate": "2026-11-27T00:00:00.1234567Z"}),
                json!({"value": [
                    {"comments": [{"author": {"displayName": "Nm1ppzxp"}, "publishedDate": "2026-11-26T00:00:00Z",
                                   "content": "Nm1ppzxp voted 10", "commentType": "system"}]},
                    {"threadContext": {"filePath": "/src/c.rs", "rightFileStart": {"line": 7}},
                     "comments": [{"author": {"displayName": "Nm1ppzxp"}, "publishedDate": "2026-11-25T00:00:00Z",
                                   "content": "ある名前はま", "commentType": "text"}]},
                    {"isDeleted": true, "comments": [{"author": {"displayName": "Nm1ppzxp"},
                     "publishedDate": "2026-11-25T01:00:00Z", "content": "ニャー", "commentType": "text"}]},
                ]}),
            ],
        );
        assert_eq!(s.state, "マージ済み");
        assert_eq!(
            whats(&s),
            vec![
                "2026-11-25T00:00:00Z Nm1ppzxp コードへのコメント（src/c.rs:7）: ある名前はま",
                "2026-11-26T00:00:00Z Nm1ppzxp 記録: Nm1ppzxp voted 10",
                "2026-11-27T00:00:00Z  マージ: ",
            ]
        );
        let item = snapshot(
            "https://dev.azure.com/org/proj/_workitems/edit/7",
            &[json!({"fields": {
                "System.Title": "というもの", "System.State": "Resolved",
                "System.ChangedDate": "2026-11-28T09:30:00.5Z",
                "System.ChangedBy": {"displayName": "Nm1ppzxp G2pqglnh"},
                "System.History": "<div>も思わなか&nbsp;確認してください</div>",
            }})],
        );
        assert_eq!(item.title, "というもの");
        assert_eq!(item.state, "Resolved");
        assert_eq!(
            whats(&item),
            vec!["2026-11-28T09:30:00Z Nm1ppzxp G2pqglnh 更新: も思わなか 確認してください"]
        );
    }

    #[test]
    fn progress_is_taken_since_the_last_mark() {
        let url = "https://gitlab.com/g/p/-/issues/1";
        let first = snapshot(
            url,
            &[
                json!({"title": "t", "state": "opened"}),
                json!([{"author": {"username": "a"}, "created_at": "2026-11-25T10:00:00Z", "body": "前から"}]),
            ],
        );
        let mark = first.mark();
        assert_eq!(
            mark,
            Mark {
                at: "2026-11-25T10:00:00Z".into(),
                state: "オープン".into()
            }
        );
        assert_eq!(first.since(&mark), None);
        let next = snapshot(
            url,
            &[
                json!({"title": "t", "state": "closed"}),
                json!([
                    {"author": {"username": "a"}, "created_at": "2026-11-25T10:00:00Z", "body": "前から"},
                    {"author": {"username": "b"}, "created_at": "2026-11-26T10:00:00.000Z", "body": "ーニャー"},
                ]),
            ],
        );
        let progress = next.since(&mark).unwrap();
        assert_eq!(progress.was.as_deref(), Some("オープン"));
        assert_eq!(progress.events.len(), 1);
        assert_eq!(progress.events[0].body, "ーニャー");
    }

    #[test]
    fn unreadable_replies_are_errors() {
        let link = link("https://gitlab.com/g/p/-/issues/1");
        let err = link.watch_snapshot(&["<html>".into()]).unwrap_err();
        assert!(Garbled::NotJson("GitLab", "").shows(&err), "{err}");
        let err = link.watch_snapshot(&["[]".into()]).unwrap_err();
        assert!(Garbled::Empty("GitLab").shows(&err), "{err}");
        assert!(link.watch_snapshot(&[]).is_err());
    }

    #[test]
    fn gitlab_states_and_code_comments_on_old_lines_are_named() {
        let state = |url: &str, v: Value| snapshot(url, &[v, json!([])]).state;
        let mr = "https://gitlab.v8rm3kqz.example/x4bn/q9cz/-/merge_requests/2";
        assert_eq!(
            state(mr, json!({"title": "t", "state": "locked"})),
            "ロック"
        );
        assert_eq!(
            state(mr, json!({"title": "t", "state": "closed"})),
            "クローズ"
        );
        assert_eq!(
            state(
                mr,
                json!({"title": "t", "state": "opened", "work_in_progress": true})
            ),
            "オープン・下書き"
        );
        assert_eq!(
            state(
                "https://gitlab.v8rm3kqz.example/x4bn/q9cz/-/issues/1",
                json!({"title": "t", "state": "opened"})
            ),
            "オープン"
        );
        let notes = json!([
            {"type": "DiffNote", "created_at": "2026-11-25T01:00:00Z", "author": {"username": "h8xv"},
             "position": {"new_path": "src/q2.rs", "old_line": 9}, "body": "b"},
        ]);
        let s = snapshot(mr, &[json!({"title": "t", "state": "opened"}), notes]);
        assert_eq!(s.events[0].what, "コードへのコメント（src/q2.rs:9）");
    }

    #[test]
    fn gitea_states_follow_merge_close_and_draft() {
        let pull = "https://gitea.h2pw6tne.example/f6jd/u1ks/pulls/6";
        let state = |url: &str, v: Value| snapshot(url, &[v, json!([])]).state;
        assert_eq!(
            state(pull, json!({"title": "t", "state": "open", "draft": true})),
            "オープン・下書き"
        );
        assert_eq!(
            state(
                pull,
                json!({"title": "t", "state": "closed", "merged": false})
            ),
            "クローズ"
        );
        let closed = snapshot(
            "https://gitea.h2pw6tne.example/f6jd/u1ks/issues/5",
            &[
                json!({"title": "t", "state": "closed", "closed_at": "2026-11-26T00:00:00Z"}),
                json!([]),
            ],
        );
        assert_eq!(closed.state, "クローズ");
        assert_eq!(whats(&closed), ["2026-11-26T00:00:00Z  クローズ: "]);
    }

    #[test]
    fn bitbucket_pull_and_issue_states_are_named() {
        let pull = "https://bitbucket.org/t5vm/e2ho/pull-requests/4";
        let issue = "https://bitbucket.org/t5vm/e2ho/issues/3";
        let state = |url: &str, raw: &str| {
            snapshot(
                url,
                &[json!({"title": "t", "state": raw}), json!({"values": []})],
            )
            .state
        };
        let pulls: Vec<String> = ["MERGED", "DECLINED", "SUPERSEDED", "OPEN"]
            .iter()
            .map(|raw| state(pull, raw))
            .collect();
        assert_eq!(
            pulls,
            [
                "マージ済み",
                "クローズ（却下）",
                "クローズ（置き換え）",
                "オープン"
            ]
        );
        let issues: Vec<String> = [
            "new",
            "open",
            "resolved",
            "on hold",
            "invalid",
            "duplicate",
            "wontfix",
            "closed",
            "x4bq",
        ]
        .iter()
        .map(|raw| state(issue, raw))
        .collect();
        assert_eq!(
            issues,
            [
                "新規",
                "オープン",
                "解決済み",
                "保留",
                "無効",
                "重複",
                "対応しない",
                "クローズ",
                "x4bq",
            ]
        );
    }

    #[test]
    fn bitbucket_server_activity_is_named_by_its_action() {
        let url = "https://git.ij8nrifm.example/projects/P/repos/r/pull-requests/9";
        let activity = |i: i64, action: &str| {
            json!({"action": action, "createdDate": 1_795_600_800_000_i64 + i * 1000,
                   "user": {"displayName": "f3kd"}, "comment": {"text": ""}})
        };
        let activities = json!({"values": [
            activity(0, "COMMENTED"),
            activity(1, "APPROVED"),
            activity(2, "UNAPPROVED"),
            activity(3, "REVIEWED"),
            activity(4, "RESCOPED"),
            activity(5, "MERGED"),
            activity(6, "DECLINED"),
            activity(7, "REOPENED"),
            activity(8, "UPDATED"),
        ]});
        let s = snapshot(url, &[json!({"title": "t", "state": "MERGED"}), activities]);
        assert_eq!(s.state, "マージ済み");
        let names: Vec<&str> = s.events.iter().map(|e| e.what.as_str()).collect();
        assert_eq!(
            names,
            [
                "コメント",
                "レビュー（承認）",
                "レビュー（承認の取り消し）",
                "レビュー（修正の依頼）",
                "コミット",
                "マージ",
                "却下",
                "再オープン",
            ]
        );
        let declined = snapshot(
            url,
            &[
                json!({"title": "t", "state": "DECLINED"}),
                json!({"values": []}),
            ],
        );
        assert_eq!(declined.state, "クローズ（却下）");
    }

    #[test]
    fn an_abandoned_azure_pull_is_closed_and_left_side_comments_name_their_line() {
        let url = "https://dev.azure.com/n7cy/k0lx/_git/b3rg/pullrequest/8";
        let threads = json!({"value": [
            {"threadContext": {"filePath": "/src/z1.rs", "leftFileStart": {"line": 3}},
             "comments": [{"publishedDate": "2026-11-25T01:00:00Z", "author": {"displayName": "m6"}, "content": "c"}]},
        ]});
        let s = snapshot(
            url,
            &[
                json!({"title": "t", "status": "abandoned", "closedDate": "2026-11-26T00:00:00Z"}),
                threads,
            ],
        );
        assert_eq!(s.state, "クローズ（破棄）");
        assert_eq!(
            whats(&s),
            [
                "2026-11-25T01:00:00Z m6 コードへのコメント（src/z1.rs:3）: c",
                "2026-11-26T00:00:00Z  クローズ: ",
            ]
        );
    }

    #[test]
    fn an_azure_work_item_names_who_changed_it_from_the_text_form() {
        let s = snapshot(
            "https://dev.azure.com/n7cy/k0lx/_workitems/edit/7",
            &[json!({"fields": {
                "System.Title": "t",
                "System.State": "Active",
                "System.ChangedDate": "2026-11-25T01:00:00Z",
                "System.ChangedBy": "p9vs <p9vs@q7xk2mvp.example>",
                "System.History": "<div>h&amp;k</div>",
            }})],
        );
        assert_eq!(s.state, "Active");
        assert_eq!(whats(&s), ["2026-11-25T01:00:00Z p9vs 更新: h&k"]);
    }
}
