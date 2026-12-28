use malakt_words::say;
use serde_json::Value;

use crate::link::github::{Kind, Link};
#[cfg(feature = "desktop")]
use crate::shell::Spec;

const MAX_BODY_CHARS: usize = 800;
pub const MAX_EVENTS_CHARS: usize = 6000;

const ISSUE_FIELDS: &str = "title,state,closedAt,comments,url";
const PULL_FIELDS: &str =
    "title,state,isDraft,reviewDecision,mergedAt,closedAt,comments,reviews,commits,url";

#[cfg(feature = "desktop")]
pub fn commands(link: &Link) -> Vec<Spec> {
    let spec = |args: Vec<String>| {
        let mut spec = Spec::direct("gh", args);
        spec.env = crate::github::quiet_env();
        spec
    };
    questions(link).into_iter().map(spec).collect()
}

#[cfg(feature = "desktop")]
pub fn head_command(repo: &str, branch: &str) -> Spec {
    let mut spec = Spec::direct("gh", malakt_core::routine::head_args(repo, branch));
    spec.env = crate::github::quiet_env();
    spec
}

pub fn questions(link: &Link) -> Vec<Vec<String>> {
    let slug = format!("{}/{}", link.owner, link.repo);
    let (view, fields, number) = match &link.kind {
        Kind::Issue(n) => ("issue", ISSUE_FIELDS, *n),
        Kind::Pull(n) => ("pr", PULL_FIELDS, *n),
        _ => return Vec::new(),
    };
    let mut asked = vec![vec![
        view.into(),
        "view".into(),
        number.to_string(),
        "-R".into(),
        slug.clone(),
        "--json".into(),
        fields.into(),
    ]];
    if matches!(link.kind, Kind::Pull(_)) {
        asked.push(vec![
            "api".into(),
            format!(
                "repos/{slug}/pulls/{number}/comments?per_page=100&sort=created&direction=desc"
            ),
        ]);
    }
    asked
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mark {
    pub at: String,
    pub state: String,
}

impl Mark {
    pub fn to_json(&self) -> Value {
        serde_json::json!({"at": self.at, "state": self.state})
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            at: value.get("at")?.as_str()?.to_owned(),
            state: value.get("state")?.as_str()?.to_owned(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub at: String,
    pub who: String,
    pub what: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub title: String,
    pub state: String,
    pub events: Vec<Activity>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub title: String,
    pub state: String,
    pub was: Option<String>,
    pub events: Vec<Activity>,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn login(v: &Value, key: &str) -> String {
    v.get(key).map(|a| text(a, "login")).unwrap_or_default()
}

fn review_label(state: &str) -> Option<&'static str> {
    Some(match state {
        "APPROVED" => "レビュー（承認）",
        "CHANGES_REQUESTED" => "レビュー（修正の依頼）",
        "COMMENTED" => "レビュー（コメント）",
        "DISMISSED" => "レビュー（取り下げ）",
        _ => return None,
    })
}

fn state_label(kind: &Kind, v: &Value) -> String {
    let state = text(v, "state");
    match kind {
        Kind::Pull(_) => {
            let mut label = match state.as_str() {
                "MERGED" => "マージ済み".to_owned(),
                "CLOSED" => "クローズ".to_owned(),
                _ => "オープン".to_owned(),
            };
            if state == "OPEN" {
                if v.get("isDraft").and_then(Value::as_bool) == Some(true) {
                    label.push_str("・下書き");
                }
                match text(v, "reviewDecision").as_str() {
                    "APPROVED" => label.push_str("・承認済み"),
                    "CHANGES_REQUESTED" => label.push_str("・修正の依頼あり"),
                    "REVIEW_REQUIRED" => label.push_str("・レビュー待ち"),
                    _ => {}
                }
            }
            label
        }
        _ => match state.as_str() {
            "CLOSED" => "クローズ".to_owned(),
            _ => "オープン".to_owned(),
        },
    }
}

pub fn read(link: &Link, outputs: &[String]) -> Result<Snapshot, String> {
    let view = outputs
        .first()
        .ok_or_else(|| say!("gh の出力がありません").to_owned())?;
    let v: Value = serde_json::from_str(view.trim())
        .map_err(|e| say!("gh の出力を JSON として読めませんでした: {e}", e))?;
    if !v.is_object() {
        return Err(say!("gh の出力が JSON のオブジェクトではありませんでした").into());
    }
    let mut events = Vec::new();
    let list = |key: &str| {
        v.get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    for c in list("comments") {
        events.push(Activity {
            at: text(&c, "createdAt"),
            who: login(&c, "author"),
            what: "コメント".into(),
            body: text(&c, "body"),
        });
    }
    for r in list("reviews") {
        let Some(what) = review_label(&text(&r, "state")) else {
            continue;
        };
        events.push(Activity {
            at: text(&r, "submittedAt"),
            who: login(&r, "author"),
            what: what.into(),
            body: text(&r, "body"),
        });
    }
    for c in list("commits") {
        let who = c
            .get("authors")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .map(|a| {
                let login = text(a, "login");
                if login.is_empty() {
                    text(a, "name")
                } else {
                    login
                }
            })
            .unwrap_or_default();
        events.push(Activity {
            at: text(&c, "committedDate"),
            who,
            what: "コミット".into(),
            body: text(&c, "messageHeadline"),
        });
    }
    if let Some(inline) = outputs.get(1) {
        let comments: Value = serde_json::from_str(inline.trim()).map_err(|e| {
            say!(
                "コードへのコメント（gh api）の出力を JSON として読めませんでした: {e}",
                e
            )
        })?;
        let comments = comments.as_array().ok_or_else(|| {
            say!("コードへのコメント（gh api）の出力が一覧ではありませんでした").to_owned()
        })?;
        for c in comments {
            let path = text(c, "path");
            let line = c
                .get("line")
                .and_then(Value::as_u64)
                .or_else(|| c.get("original_line").and_then(Value::as_u64));
            let place = match line {
                Some(line) => format!("{path}:{line}"),
                None => path,
            };
            events.push(Activity {
                at: text(c, "created_at"),
                who: login(c, "user"),
                what: format!("コードへのコメント（{place}）"),
                body: text(c, "body"),
            });
        }
    }
    for (key, what) in [("mergedAt", "マージ"), ("closedAt", "クローズ")] {
        let at = text(&v, key);
        if at.is_empty() || (key == "closedAt" && !text(&v, "mergedAt").is_empty()) {
            continue;
        }
        events.push(Activity {
            at,
            who: String::new(),
            what: what.into(),
            body: String::new(),
        });
    }
    events.retain(|e| parse_time(&e.at).is_some());
    events.sort_by(|a, b| a.at.cmp(&b.at));
    Ok(Snapshot {
        title: text(&v, "title"),
        state: state_label(&link.kind, &v),
        events,
    })
}

impl Snapshot {
    pub fn mark(&self) -> Mark {
        Mark {
            at: self.events.last().map(|e| e.at.clone()).unwrap_or_default(),
            state: self.state.clone(),
        }
    }

    pub fn since(&self, mark: &Mark) -> Option<Progress> {
        let events: Vec<Activity> = self
            .events
            .iter()
            .filter(|e| e.at > mark.at)
            .cloned()
            .collect();
        let was = (self.state != mark.state).then(|| mark.state.clone());
        if events.is_empty() && was.is_none() {
            return None;
        }
        Some(Progress {
            title: self.title.clone(),
            state: self.state.clone(),
            was,
            events,
        })
    }

    pub fn after(&self, after: Option<i64>) -> Option<Progress> {
        let after = after?;
        self.since(&Mark {
            at: format_time(after),
            state: self.state.clone(),
        })
    }
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head}…")
}

impl Progress {
    pub fn describe(&self, me: Option<&str>, time: impl Fn(i64) -> String) -> String {
        let mut out = format!("題: {}\n状態: {}", self.title, self.state);
        if let Some(was) = &self.was {
            out.push_str(&format!("（前回のチェックでは {was}）"));
        }
        out.push('\n');
        if self.events.is_empty() {
            return out;
        }
        let lines: Vec<String> = self
            .events
            .iter()
            .map(|e| {
                let when = parse_time(&e.at).map(&time).unwrap_or_default();
                let who = match (e.who.as_str(), me) {
                    ("", _) => String::new(),
                    (who, Some(me)) if who.eq_ignore_ascii_case(me) => format!("自分（@{who}）の"),
                    (who, _) => format!("@{who} の"),
                };
                let body = clip(&e.body, MAX_BODY_CHARS);
                let mut line = format!("- {when} {who}{}", e.what);
                if !body.is_empty() {
                    line.push_str(&format!(": {}", body.replace('\n', "\n  ")));
                }
                line
            })
            .collect();
        let mut size = 0;
        let mut keep = lines.len();
        for line in lines.iter().rev() {
            size += line.chars().count() + 1;
            if size > MAX_EVENTS_CHARS && keep < lines.len() {
                break;
            }
            keep -= 1;
        }
        let dropped = keep;
        out.push_str("前回のチェックからの動き（古い順）:\n");
        if dropped > 0 {
            out.push_str(&format!("（古い {dropped} 件は省略）\n"));
        }
        for line in &lines[dropped..] {
            out.push_str(line);
            out.push('\n');
        }
        out
    }
}

pub fn parse_time(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        rest = frac.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let offset = match rest {
        "Z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let (oh, om) = rest[1..].split_once(':')?;
            sign * (oh.parse::<i64>().ok()? * 3600 + om.parse::<i64>().ok()? * 60)
        }
    };
    Some(days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + sec - offset)
}

pub fn format_time(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pull() -> Link {
        Link {
            owner: "o".into(),
            repo: "r".into(),
            kind: Kind::Pull(7),
        }
    }

    fn issue() -> Link {
        Link {
            owner: "o".into(),
            repo: "r".into(),
            kind: Kind::Issue(3),
        }
    }

    fn pull_json() -> String {
        json!({
            "title": "当時は何という",
            "state": "OPEN",
            "isDraft": false,
            "reviewDecision": "CHANGES_REQUESTED",
            "mergedAt": null,
            "closedAt": null,
            "comments": [
                {"author": {"login": "epjomkef"}, "body": "番獰悪な種", "createdAt": "2026-11-25T02:00:00Z"},
            ],
            "reviews": [
                {"author": {"login": "qm9z4s7s"}, "state": "CHANGES_REQUESTED", "body": "ワフワした感じがあった", "submittedAt": "2026-11-25T01:00:00Z"},
                {"author": {"login": "qm9z4s7s"}, "state": "PENDING", "body": "た時ばか", "submittedAt": ""},
            ],
            "commits": [
                {"messageHeadline": "あったそうだ", "committedDate": "2026-11-25T03:00:00Z", "authors": [{"login": "epjomkef", "name": "Epjomkef"}]},
            ],
        })
        .to_string()
    }

    fn inline_json() -> String {
        json!([
            {"user": {"login": "qm9z4s7s"}, "body": "吾輩は None いじめじめした", "created_at": "2026-11-25T01:00:30Z", "path": "src/login.rs", "line": 12},
        ])
        .to_string()
    }

    #[test]
    fn commands_read_issues_and_pulls_with_gh() {
        let specs = commands(&pull());
        assert_eq!(specs.len(), 2);
        assert_eq!(
            specs[0].args,
            ["pr", "view", "7", "-R", "o/r", "--json", PULL_FIELDS]
        );
        assert_eq!(
            specs[1].args,
            [
                "api",
                "repos/o/r/pulls/7/comments?per_page=100&sort=created&direction=desc"
            ]
        );
        let specs = commands(&issue());
        assert_eq!(specs.len(), 1);
        assert_eq!(
            specs[0].args,
            ["issue", "view", "3", "-R", "o/r", "--json", ISSUE_FIELDS]
        );
        for spec in specs {
            assert_eq!(spec.program, "gh");
            assert!(spec
                .env
                .contains(&("GH_PROMPT_DISABLED".into(), "1".into())));
        }
        let repo = Link {
            kind: Kind::Repo,
            ..issue()
        };
        assert!(commands(&repo).is_empty());
    }

    #[test]
    fn reviews_comments_and_commits_are_read_in_order() {
        let snap = read(&pull(), &[pull_json(), inline_json()]).unwrap();
        assert_eq!(snap.title, "当時は何という");
        assert_eq!(snap.state, "オープン・修正の依頼あり");
        let whats: Vec<(&str, &str)> = snap
            .events
            .iter()
            .map(|e| (e.who.as_str(), e.what.as_str()))
            .collect();
        assert_eq!(
            whats,
            [
                ("qm9z4s7s", "レビュー（修正の依頼）"),
                ("qm9z4s7s", "コードへのコメント（src/login.rs:12）"),
                ("epjomkef", "コメント"),
                ("epjomkef", "コミット"),
            ]
        );
        assert_eq!(snap.mark().at, "2026-11-25T03:00:00Z");
    }

    #[test]
    fn an_outdated_code_comment_shows_its_original_line() {
        let inline = json!([
            {"user": {"login": "w3nd8rqa"}, "body": "我々を捕えて煮", "created_at": "2026-11-25T01:00:30Z",
             "path": "src/k4tz.rs", "line": null, "original_line": 27},
        ])
        .to_string();
        let snap = read(&pull(), &[pull_json(), inline]).unwrap();
        let comment = snap.events.iter().find(|e| e.who == "w3nd8rqa").unwrap();
        assert_eq!(comment.what, "コードへのコメント（src/k4tz.rs:27）");
    }

    #[test]
    fn only_new_activity_and_state_changes_are_progress() {
        let snap = read(&pull(), &[pull_json(), inline_json()]).unwrap();
        assert_eq!(snap.since(&snap.mark()), None);
        let mark = Mark {
            at: "2026-11-25T01:30:00Z".into(),
            state: snap.state.clone(),
        };
        let progress = snap.since(&mark).unwrap();
        assert_eq!(progress.was, None);
        assert_eq!(progress.events.len(), 2);
        assert_eq!(progress.events[0].body, "番獰悪な種");
        let merged = json!({"title": "t", "state": "MERGED", "mergedAt": "2026-11-26T00:00:00Z", "closedAt": "2026-11-26T00:00:00Z"});
        let snap = read(&pull(), &[merged.to_string(), "[]".into()]).unwrap();
        assert_eq!(snap.state, "マージ済み");
        let progress = snap
            .since(&Mark {
                at: "2026-11-26T00:00:00Z".into(),
                state: "オープン".into(),
            })
            .unwrap();
        assert_eq!(progress.was.as_deref(), Some("オープン"));
        assert!(progress.events.is_empty());
        assert_eq!(snap.events.len(), 1);
        assert_eq!(snap.events[0].what, "マージ");
    }

    #[test]
    fn a_new_link_reports_activity_after_the_last_check() {
        let snap = read(&pull(), &[pull_json(), inline_json()]).unwrap();
        assert_eq!(snap.after(None), None);
        let after = parse_time("2026-11-25T02:30:00Z").unwrap();
        let progress = snap.after(Some(after)).unwrap();
        assert_eq!(progress.events.len(), 1);
        assert_eq!(progress.events[0].what, "コミット");
    }

    #[test]
    fn my_own_activity_is_marked_as_mine() {
        let snap = read(&pull(), &[pull_json(), inline_json()]).unwrap();
        let progress = snap.since(&Mark::default()).unwrap();
        let text = progress.describe(Some("Qm9z4S7s"), |secs| format!("t{secs}"));
        assert!(text.starts_with("題: 当時は何という\n状態: オープン・修正の依頼あり"));
        assert!(text.contains("自分（@qm9z4s7s）のレビュー（修正の依頼）: ワフワした感じがあった"));
        assert!(text.contains("自分（@qm9z4s7s）のコードへのコメント（src/login.rs:12）"));
        assert!(text.contains("@epjomkef のコメント: 番獰悪な種"));
        assert!(text.contains(&format!("t{}", parse_time("2026-11-25T02:00:00Z").unwrap())));
        assert!(!text.contains("た時ばか"));
        let text = progress.describe(None, |_| String::new());
        assert!(text.contains("@qm9z4s7s のレビュー") && !text.contains("自分"));
    }

    #[test]
    fn long_activity_drops_the_oldest_first() {
        let comments: Vec<Value> = (0..40)
            .map(|i| {
                json!({"author": {"login": "a"}, "body": format!("{i:02}{}", "あ".repeat(500)),
                       "createdAt": format!("2026-11-25T00:{i:02}:00Z")})
            })
            .collect();
        let v = json!({"title": "t", "state": "OPEN", "comments": comments});
        let snap = read(&issue(), &[v.to_string()]).unwrap();
        let text = snap
            .since(&Mark::default())
            .unwrap()
            .describe(None, |_| String::new());
        assert!(text.chars().count() < MAX_EVENTS_CHARS + 200);
        assert!(text.contains("件は省略"));
        assert!(text.contains("39あ") && !text.contains("- @a のコメント: 00"));
        assert!(!text.contains(&"あ".repeat(MAX_BODY_CHARS + 1)));
    }

    #[test]
    fn broken_output_is_an_error() {
        assert!(read(&issue(), &[]).is_err());
        assert!(read(&issue(), &["not json".into()]).is_err());
        assert!(read(&issue(), &["[1]".into()]).is_err());
        assert!(read(&pull(), &[pull_json(), "{}".into()]).is_err());
        let snap = read(&issue(), &[r#"{"title":"t","state":"CLOSED"}"#.into()]).unwrap();
        assert_eq!(snap.state, "クローズ");
        assert!(snap.events.is_empty());
    }

    #[test]
    fn marks_round_trip_and_old_values_are_new_links() {
        let mark = Mark {
            at: "2026-11-25T03:00:00Z".into(),
            state: "オープン".into(),
        };
        assert_eq!(Mark::from_json(&mark.to_json()), Some(mark));
        assert_eq!(Mark::from_json(&json!("0123456789abcdef")), None);
    }

    #[test]
    fn times_are_parsed_and_formatted() {
        for (s, secs) in [
            ("1970-01-01T00:00:00Z", 0),
            ("2026-11-25T10:00:00Z", 1_795_600_800),
            ("2026-11-25T19:00:00+09:00", 1_795_600_800),
            ("2026-11-25T10:00:00.123Z", 1_795_600_800),
            ("2024-02-29T23:59:59Z", 1_709_251_199),
        ] {
            assert_eq!(parse_time(s), Some(secs), "{s}");
        }
        for s in [
            "",
            "2026-11-25",
            "2026-13-01T00:00:00Z",
            "2026-11-25 10:00:00Z",
            "ある名",
        ] {
            assert_eq!(parse_time(s), None, "{s}");
        }
        for secs in [0, 1_795_600_800, 1_709_251_199] {
            assert_eq!(parse_time(&format_time(secs)), Some(secs));
        }
        assert_eq!(format_time(1_795_600_800), "2026-11-25T10:00:00Z");
    }

    #[test]
    fn every_review_kind_is_named() {
        let reviews: Vec<Value> = ["APPROVED", "CHANGES_REQUESTED", "COMMENTED", "DISMISSED"]
            .iter()
            .enumerate()
            .map(|(i, state)| {
                json!({"author": {"login": "w2pz8kxe"}, "state": state, "body": "",
                       "submittedAt": format!("2026-11-25T0{i}:00:00Z")})
            })
            .collect();
        let v = json!({"title": "t", "state": "OPEN", "reviews": reviews});
        let snap = read(&pull(), &[v.to_string(), "[]".into()]).unwrap();
        let whats: Vec<&str> = snap.events.iter().map(|e| e.what.as_str()).collect();
        assert_eq!(
            whats,
            [
                "レビュー（承認）",
                "レビュー（修正の依頼）",
                "レビュー（コメント）",
                "レビュー（取り下げ）",
            ]
        );
    }

    #[test]
    fn a_pull_state_carries_draft_and_review_decision() {
        let state = |v: Value| read(&pull(), &[v.to_string(), "[]".into()]).unwrap().state;
        assert_eq!(
            state(json!({"title": "t", "state": "OPEN", "isDraft": true})),
            "オープン・下書き"
        );
        assert_eq!(
            state(json!({"title": "t", "state": "OPEN", "reviewDecision": "APPROVED"})),
            "オープン・承認済み"
        );
        assert_eq!(
            state(json!({"title": "t", "state": "OPEN", "reviewDecision": "REVIEW_REQUIRED"})),
            "オープン・レビュー待ち"
        );
        assert_eq!(state(json!({"title": "t", "state": "OPEN"})), "オープン");
        assert_eq!(
            state(json!({"title": "t", "state": "CLOSED", "closedAt": "2026-11-26T00:00:00Z"})),
            "クローズ"
        );
        let open = read(
            &issue(),
            &[json!({"title": "t", "state": "OPEN"}).to_string()],
        )
        .unwrap();
        assert_eq!(open.state, "オープン");
    }

    #[test]
    fn a_closed_pull_reports_its_close() {
        let v = json!({"title": "t", "state": "CLOSED", "closedAt": "2026-11-26T00:00:00Z"});
        let snap = read(&pull(), &[v.to_string(), "[]".into()]).unwrap();
        assert_eq!(snap.events.len(), 1);
        assert_eq!(snap.events[0].what, "クローズ");
        assert_eq!(snap.events[0].who, "");
    }

    #[test]
    fn commits_without_a_login_show_the_author_name() {
        let v = json!({"title": "t", "state": "OPEN", "commits": [
            {"messageHeadline": "h", "committedDate": "2026-11-25T03:00:00Z", "authors": [{"login": "", "name": "r8jx2nqd"}]},
        ]});
        let snap = read(&pull(), &[v.to_string(), "[]".into()]).unwrap();
        assert_eq!(snap.events[0].who, "r8jx2nqd");
    }

    #[test]
    fn code_comments_on_old_lines_and_whole_files_name_their_place() {
        let inline = json!([
            {"user": {"login": "a"}, "body": "b", "created_at": "2026-11-25T01:00:00Z", "path": "src/f7mq.rs", "original_line": 4},
            {"user": {"login": "a"}, "body": "b", "created_at": "2026-11-25T02:00:00Z", "path": "src/k2wz.rs"},
        ]);
        let v = json!({"title": "t", "state": "OPEN"});
        let snap = read(&pull(), &[v.to_string(), inline.to_string()]).unwrap();
        let whats: Vec<&str> = snap.events.iter().map(|e| e.what.as_str()).collect();
        assert_eq!(
            whats,
            [
                "コードへのコメント（src/f7mq.rs:4）",
                "コードへのコメント（src/k2wz.rs）",
            ]
        );
    }

    #[test]
    fn a_state_change_alone_is_described_without_a_list() {
        let v = json!({"title": "t", "state": "MERGED"});
        let snap = read(&pull(), &[v.to_string(), "[]".into()]).unwrap();
        let progress = snap
            .since(&Mark {
                at: String::new(),
                state: "オープン".into(),
            })
            .unwrap();
        assert_eq!(
            progress.describe(None, |_| String::new()),
            "題: t\n状態: マージ済み（前回のチェックでは オープン）\n"
        );
    }

    #[test]
    fn times_west_of_utc_are_read() {
        assert_eq!(
            parse_time("2026-11-25T05:00:00-05:00"),
            parse_time("2026-11-25T10:00:00Z")
        );
    }
}
