//! Backlog のプロジェクトとの同期（[`Service`]）。
//!
//! プロジェクト 1 つを、ワークスペース 1 つにつなぐ。課題 1 件が 1 つのタスク。キーは個人設定の
//! 「API」で発行した API キー。
//!
//! - 件名・詳細・状態・優先度・開始日・期限日・予定時間・親課題・担当者・カテゴリーを同期する
//! - 担当者は 1 人なので、2 人目からと、プロジェクトのメンバーでない人はアプリだけの担当に残る
//! - プロジェクトにないカテゴリーは送らず、アプリだけのラベルとして残る
//! - 日付は日だけ、予定時間は時間で持つ。同じ日・同じ長さなら、アプリの書き方のまま

use std::collections::HashMap;

use jiff::tz::TimeZone;
use serde_json::{json, Map, Value};

use crate::bridge::{
    day, digest, duration_of, keep_finer, minutes_of, Bridge, Held, Remote, Service,
};
use crate::http::{Discovery, Found};
use crate::notion::{cancelled, priority_band, status_label, status_of_name};
pub use crate::rest::{Api, Transport};
use crate::{Attendee, Fields, WriteError};

/// アカウントの URL の前に付ける印。
pub const PREFIX: &str = "backlog+";
/// 担当者の URI の前に付ける印。
const USER: &str = "urn:backlog:user:";
/// 「完了」の状態の ID（どのプロジェクトでも同じで、消せない）。
const DONE: u64 = 4;
/// 完了理由の「対応済み」と「対応しない」。
const FIXED: u64 = 0;
const WONT_FIX: u64 = 1;
/// 一覧を 1 回で読む数（Backlog の上限）。
const PAGE: usize = 100;

/// アカウントの URL が Backlog か。
pub fn is_backlog(url: &str) -> bool {
    url.starts_with(PREFIX)
}

/// スペースの URL（`https://example.backlog.jp/`）から、アカウントの URL。
pub fn account_url(server: &str) -> String {
    let mut s = server.trim().to_owned();
    if !s.ends_with('/') {
        s.push('/');
    }
    format!("{PREFIX}{s}")
}

/// アカウントの URL から、スペースの URL。
fn server(url: &str) -> &str {
    url.strip_prefix(PREFIX).unwrap_or(url)
}

/// API キーで Backlog の API を呼ぶ入口。
pub fn api(url: &str, key: &str) -> Api {
    Api::new("Backlog", &format!("{}api/v2/", server(url)), Vec::new())
        .with_query("apiKey", key)
        .with_form()
}

fn errors_of(body: &Value) -> String {
    body["errors"]
        .as_array()
        .map(|e| {
            e.iter()
                .filter_map(|e| e["message"].as_str())
                .collect::<Vec<_>>()
                .join("、")
        })
        .unwrap_or_default()
}

/// 失敗の返事の文。
fn message(status: u16, body: &Value) -> String {
    let errors = errors_of(body);
    match status {
        401 => "Backlog の API キーが正しくありません".into(),
        403 => format!("Backlog で権限がありません。{errors}"),
        404 => "Backlog で見つかりません".into(),
        _ if errors.is_empty() => format!("Backlog がエラーを返しました（{status}）"),
        _ => format!("Backlog がエラーを返しました（{status}）。{errors}"),
    }
}

fn ok<T: Transport>(t: &mut T, path: &str) -> Result<Value, String> {
    let (status, value) = t.call("GET", path, None)?;
    if (200..300).contains(&status) {
        Ok(value)
    } else {
        Err(message(status, &value))
    }
}

fn write_error(status: u16, body: &Value) -> WriteError {
    match status {
        403 => WriteError::Forbidden(errors_of(body)),
        404 => WriteError::Gone,
        409 => WriteError::Conflict,
        _ => WriteError::Other(message(status, body)),
    }
}

fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

fn user_uri(id: u64) -> String {
    format!("{USER}{id}")
}

fn user_id(a: &Attendee) -> Option<u64> {
    a.uri.strip_prefix(USER)?.parse().ok()
}

/// 優先度の ID から、2（高）・5（中）・9（低）。Backlog の優先度は 3 つで、ID は決まっている。
fn priority_of(id: u64, name: &str) -> u8 {
    match id {
        2 => 2,
        3 => 5,
        4 => 9,
        _ => match crate::notion::priority_of_name(name) {
            0 => 5,
            p => p,
        },
    }
}

fn priority_id(p: u8) -> u64 {
    match priority_band(p) {
        9 => 4,
        5 | 0 => 3,
        _ => 2,
    }
}

/// プロジェクトの、同期に使うもの。
#[derive(Debug, Clone, Default)]
struct Project {
    /// 状態（表示順）。
    statuses: Vec<(u64, String)>,
    /// 担当にできるメンバーの ID。
    users: Vec<u64>,
    /// カテゴリーの名前から ID。
    categories: HashMap<String, u64>,
    /// 課題を作るときの種別（いちばん前のもの）。
    issue_type: Option<u64>,
}

/// Backlog のプロジェクトとの同期。
pub struct Backlog<T> {
    t: T,
    /// スペースの URL（`/` で終わる）。課題の画面の URL に使う。
    base: String,
    projects: HashMap<String, Project>,
}

impl<T: Transport> Backlog<T> {
    /// `server` はスペースの URL（`https://example.backlog.jp/`）。
    pub fn new(t: T, server: &str) -> Self {
        let mut base = server.trim().to_owned();
        if !base.ends_with('/') {
            base.push('/');
        }
        Backlog {
            t,
            base,
            projects: HashMap::new(),
        }
    }

    pub fn transport(&mut self) -> &mut T {
        &mut self.t
    }

    /// プロジェクトの状態・メンバー・カテゴリー・種別を読む。`fresh` なら読み直す。
    fn load(&mut self, collection: &str, fresh: bool) -> Result<(), String> {
        if !fresh && self.projects.contains_key(collection) {
            return Ok(());
        }
        let at = |what: &str| format!("projects/{collection}/{what}");
        let mut statuses: Vec<(i64, u64, String)> = list(&ok(&mut self.t, &at("statuses"))?)
            .iter()
            .filter_map(|s| {
                Some((
                    s["displayOrder"].as_i64().unwrap_or(0),
                    s["id"].as_u64()?,
                    s["name"].as_str().unwrap_or("").to_owned(),
                ))
            })
            .collect();
        statuses.sort();
        let users = list(&ok(&mut self.t, &at("users"))?)
            .iter()
            .filter_map(|u| u["id"].as_u64())
            .collect();
        let categories = list(&ok(&mut self.t, &at("categories"))?)
            .iter()
            .filter_map(|c| Some((c["name"].as_str()?.to_owned(), c["id"].as_u64()?)))
            .collect();
        let mut types: Vec<(i64, u64)> = list(&ok(&mut self.t, &at("issueTypes"))?)
            .iter()
            .filter_map(|t| Some((t["displayOrder"].as_i64().unwrap_or(0), t["id"].as_u64()?)))
            .collect();
        types.sort();
        self.projects.insert(
            collection.to_owned(),
            Project {
                statuses: statuses.into_iter().map(|(_, id, n)| (id, n)).collect(),
                users,
                categories,
                issue_type: types.first().map(|(_, id)| *id),
            },
        );
        Ok(())
    }

    fn project(&self, collection: &str) -> Project {
        self.projects.get(collection).cloned().unwrap_or_default()
    }

    /// 課題の状態を、タスクの状態にする。「完了」は完了（完了理由が「対応しない」などなら中止）、
    /// いちばん前の状態（「未対応」）は未着手、ほかは進行中。
    fn status_of(&self, collection: &str, issue: &Value) -> &'static str {
        let id = issue["status"]["id"].as_u64().unwrap_or(0);
        if id == DONE {
            let reason = issue["resolution"]["id"].as_u64();
            let name = issue["resolution"]["name"].as_str().unwrap_or("");
            return if reason.is_some_and(|r| r != FIXED) || cancelled(name) {
                "CANCELLED"
            } else {
                "COMPLETED"
            };
        }
        let project = self.projects.get(collection);
        match project.and_then(|p| p.statuses.iter().find(|(s, _)| *s != DONE)) {
            Some((first, _)) if *first == id => "NEEDS-ACTION",
            Some(_) => "IN-PROCESS",
            None => status_of_name(issue["status"]["name"].as_str().unwrap_or("")),
        }
    }

    /// タスクの状態に当たる状態の ID。
    fn status_id(&self, collection: &str, status: &str) -> Result<u64, WriteError> {
        let project = self.project(collection);
        let open: Vec<&(u64, String)> = project
            .statuses
            .iter()
            .filter(|(id, _)| *id != DONE)
            .collect();
        let found = match status {
            "COMPLETED" | "CANCELLED" => Some(DONE),
            "IN-PROCESS" => open
                .iter()
                .skip(1)
                .find(|(_, n)| status_of_name(n) == "IN-PROCESS")
                .or(open.get(1))
                .map(|(id, _)| *id),
            _ => open.first().map(|(id, _)| *id),
        };
        found.ok_or_else(|| {
            WriteError::Other(format!(
                "Backlog のプロジェクトに、状態「{}」に当たるものがありません",
                status_label(status)
            ))
        })
    }

    /// 課題を、タスクにする。
    fn remote(&self, collection: &str, issue: &Value) -> Option<Remote> {
        let id = issue["id"].as_u64()?.to_string();
        let mut f = Fields::empty();
        f.summary = issue["summary"].as_str().unwrap_or("").to_owned();
        f.body = issue["description"]
            .as_str()
            .unwrap_or("")
            .replace("\r\n", "\n")
            .trim_end()
            .to_owned();
        f.url = issue["issueKey"]
            .as_str()
            .map(|k| format!("{}view/{k}", self.base));
        f.status = self.status_of(collection, issue).to_owned();
        f.priority = priority_of(
            issue["priority"]["id"].as_u64().unwrap_or(0),
            issue["priority"]["name"].as_str().unwrap_or(""),
        );
        f.start = issue["startDate"].as_str().map(|d| day(d).to_owned());
        f.due = issue["dueDate"].as_str().map(|d| day(d).to_owned());
        f.parent = issue["parentIssueId"].as_u64().map(|p| p.to_string());
        f.estimate = issue["estimatedHours"]
            .as_f64()
            .filter(|h| *h > 0.0)
            .map(|h| duration_of((h * 60.0).round() as u64));
        f.categories = list(&issue["category"])
            .iter()
            .filter_map(|c| c["name"].as_str().map(str::to_owned))
            .collect();
        if let Some(a) = issue["assignee"]["id"].as_u64() {
            f.attendees.push(Attendee {
                uri: user_uri(a),
                name: issue["assignee"]["name"].as_str().unwrap_or("").to_owned(),
                role: "R".into(),
                done: false,
            });
        }
        f.settle();
        let updated = issue["updated"].as_str().unwrap_or("");
        let etag = format!(
            "{updated}-{}",
            digest(&serde_json::to_string(&f).unwrap_or_default())
        );
        Some(Remote {
            id,
            etag,
            fields: f,
        })
    }

    /// プロジェクトのメンバーで、担当にできる人の ID。
    fn assignee(&self, collection: &str, f: &Fields) -> Option<u64> {
        let users = &self.projects.get(collection)?.users;
        f.attendees
            .iter()
            .filter_map(user_id)
            .find(|id| users.contains(id))
    }

    /// プロジェクトにあるカテゴリーの ID（名前の順）。
    fn category_ids(&self, collection: &str, f: &Fields) -> Vec<u64> {
        let Some(p) = self.projects.get(collection) else {
            return Vec::new();
        };
        let mut ids: Vec<u64> = f
            .categories
            .iter()
            .filter_map(|c| p.categories.get(c).copied())
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// `old` から `new` で変わった項目。`old` が `None`（新しく作る）なら、値のあるもの全部。
    /// 状態は作るときには送れないので、ここには入れない（[`Backlog::status_change`]）。
    fn changes(&self, collection: &str, old: Option<&Fields>, new: &Fields) -> Map<String, Value> {
        let mut out = Map::new();
        let changed = |pick: &dyn Fn(&Fields) -> String| match old {
            Some(o) => pick(o) != pick(new),
            None => !pick(new).is_empty() && pick(new) != pick(&Fields::empty()),
        };
        if old.is_none() || changed(&|f| f.summary.clone()) {
            out.insert("summary".into(), json!(new.summary));
        }
        if changed(&|f| f.body.clone()) {
            out.insert("description".into(), json!(new.body));
        }
        if old.is_none() || changed(&|f| priority_id(f.priority).to_string()) {
            out.insert("priorityId".into(), json!(priority_id(new.priority)));
        }
        let start = |f: &Fields| {
            f.start
                .as_deref()
                .map(|d| day(d).to_owned())
                .unwrap_or_default()
        };
        if changed(&start) {
            out.insert("startDate".into(), json!(start(new)));
        }
        let due = |f: &Fields| {
            f.due
                .as_deref()
                .map(|d| day(d).to_owned())
                .unwrap_or_default()
        };
        if changed(&due) {
            out.insert("dueDate".into(), json!(due(new)));
        }
        let minutes = |f: &Fields| {
            f.estimate
                .as_deref()
                .and_then(minutes_of)
                .unwrap_or(0)
                .to_string()
        };
        if changed(&minutes) {
            let m = new.estimate.as_deref().and_then(minutes_of).unwrap_or(0);
            let hours = (m as f64 / 60.0 * 100.0).round() / 100.0;
            out.insert(
                "estimatedHours".into(),
                if m == 0 { json!("") } else { json!(hours) },
            );
        }
        if changed(&|f| f.parent.clone().unwrap_or_default()) {
            match new.parent.as_deref() {
                None => {
                    out.insert("parentIssueId".into(), json!(""));
                }
                Some(p) => {
                    // まだ Backlog にない親（このアプリで作ったばかり）は、次の同期でつなぐ
                    if let Ok(id) = p.parse::<u64>() {
                        out.insert("parentIssueId".into(), json!(id));
                    }
                }
            }
        }
        let categories = |f: &Fields| format!("{:?}", self.category_ids(collection, f));
        if changed(&categories) && !(old.is_none() && self.category_ids(collection, new).is_empty())
        {
            out.insert(
                "categoryId[]".into(),
                json!(self.category_ids(collection, new)),
            );
        }
        let now = self.assignee(collection, new);
        let before = old.and_then(|o| self.assignee(collection, o));
        if now != before && !(old.is_none() && now.is_none()) {
            out.insert(
                "assigneeId".into(),
                now.map_or_else(|| json!(""), |id| json!(id)),
            );
        }
        out
    }

    /// 状態を変えるときに送るもの。中止は「完了」と完了理由「対応しない」。
    fn status_change(
        &self,
        collection: &str,
        old: &str,
        new: &str,
        out: &mut Map<String, Value>,
    ) -> Result<(), WriteError> {
        if old == new {
            return Ok(());
        }
        out.insert("statusId".into(), json!(self.status_id(collection, new)?));
        match new {
            "CANCELLED" => {
                out.insert("resolutionId".into(), json!(WONT_FIX));
            }
            "COMPLETED" if old == "CANCELLED" => {
                out.insert("resolutionId".into(), json!(FIXED));
            }
            _ => {}
        }
        Ok(())
    }

    fn issue(&mut self, id: &str) -> Result<Option<Value>, String> {
        let (status, v) = self.t.call("GET", &format!("issues/{id}"), None)?;
        match status {
            404 => Ok(None),
            200..=299 => Ok(Some(v)),
            _ => Err(message(status, &v)),
        }
    }

    fn patch(&mut self, id: &str, changes: Map<String, Value>) -> Result<Value, WriteError> {
        let (status, v) = self
            .t
            .call(
                "PATCH",
                &format!("issues/{id}"),
                Some(&Value::Object(changes)),
            )
            .map_err(WriteError::Other)?;
        if (200..300).contains(&status) {
            Ok(v)
        } else {
            Err(write_error(status, &v))
        }
    }

    /// 課題が、このプロジェクトのものか（ほかへ移したら、ここにはない）。
    fn in_project(issue: &Value, collection: &str) -> bool {
        issue["projectId"]
            .as_u64()
            .is_some_and(|p| p.to_string() == collection)
    }
}

impl<T: Transport> Service for Backlog<T> {
    fn list(&mut self, collection: &str) -> Result<Vec<Remote>, String> {
        // 状態・メンバー・カテゴリーは、同期のたびに読み直す（足したときなど）
        self.load(collection, true)?;
        let mut issues = Vec::new();
        loop {
            let page = list(&ok(
                &mut self.t,
                &format!(
                    "issues?projectId[]={collection}&count={PAGE}&offset={}&sort=created&order=asc",
                    issues.len()
                ),
            )?);
            let n = page.len();
            issues.extend(page);
            if n < PAGE {
                break;
            }
        }
        Ok(issues
            .iter()
            .filter(|i| Self::in_project(i, collection))
            .filter_map(|i| self.remote(collection, i))
            .collect())
    }

    fn get(&mut self, collection: &str, id: &str) -> Result<Option<Remote>, String> {
        self.load(collection, false)?;
        Ok(self
            .issue(id)?
            .filter(|i| Self::in_project(i, collection))
            .and_then(|i| self.remote(collection, &i)))
    }

    fn create(&mut self, collection: &str, fields: &Fields) -> Result<Remote, WriteError> {
        self.load(collection, false).map_err(WriteError::Other)?;
        let mut issue = self.changes(collection, None, fields);
        // 状態は作ったあとで変える。先に変えられるか確かめ、だめなら何も作らない
        let mut status = Map::new();
        self.status_change(collection, "NEEDS-ACTION", &fields.status, &mut status)?;
        let issue_type = self.project(collection).issue_type.ok_or_else(|| {
            WriteError::Other("Backlog のプロジェクトに課題の種別がありません".into())
        })?;
        issue.insert(
            "projectId".into(),
            collection
                .parse::<u64>()
                .map_or_else(|_| json!(collection), |id| json!(id)),
        );
        issue.insert("issueTypeId".into(), json!(issue_type));
        let (code, v) = self
            .t
            .call("POST", "issues", Some(&Value::Object(issue)))
            .map_err(WriteError::Other)?;
        if !(200..300).contains(&code) {
            return Err(write_error(code, &v));
        }
        let made = v["id"]
            .as_u64()
            .map(|i| i.to_string())
            .ok_or_else(|| WriteError::Other("Backlog で作った課題を読めませんでした".into()))?;
        let v = if status.is_empty() {
            v
        } else {
            match self.patch(&made, status) {
                Ok(v) => v,
                // 状態を変えられなければ、作った課題も消して、何も作らなかったことにする
                Err(e) => {
                    let (code, body) = self
                        .t
                        .call("DELETE", &format!("issues/{made}"), None)
                        .map_err(WriteError::Other)?;
                    return Err(if (200..300).contains(&code) {
                        e
                    } else {
                        WriteError::Other(format!(
                            "{e}（作った課題も消せませんでした。{}）",
                            message(code, &body)
                        ))
                    });
                }
            }
        };
        self.remote(collection, &v)
            .ok_or_else(|| WriteError::Other("Backlog で作った課題を読めませんでした".into()))
    }

    fn update(
        &mut self,
        collection: &str,
        id: &str,
        etag: &str,
        fields: &Fields,
    ) -> Result<Remote, WriteError> {
        self.load(collection, false).map_err(WriteError::Other)?;
        let issue = self
            .issue(id)
            .map_err(WriteError::Other)?
            .filter(|i| Self::in_project(i, collection))
            .ok_or(WriteError::Gone)?;
        let current = self
            .remote(collection, &issue)
            .ok_or_else(|| WriteError::Other("Backlog の課題を読めませんでした".into()))?;
        if current.etag != etag {
            return Err(WriteError::Conflict);
        }
        let mut changes = self.changes(collection, Some(&current.fields), fields);
        self.status_change(
            collection,
            &current.fields.status,
            &fields.status,
            &mut changes,
        )?;
        if changes.is_empty() {
            return Ok(current);
        }
        let v = self.patch(id, changes)?;
        self.remote(collection, &v)
            .ok_or_else(|| WriteError::Other("Backlog で書いた課題を読めませんでした".into()))
    }

    fn delete(&mut self, _collection: &str, id: &str) -> Result<(), WriteError> {
        let (status, v) = self
            .t
            .call("DELETE", &format!("issues/{id}"), None)
            .map_err(WriteError::Other)?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(write_error(status, &v))
        }
    }

    fn held(&self, _collection: &str) -> Held {
        Held {
            summary: true,
            body: true,
            url: true,
            status: true,
            priority: true,
            percent: false,
            start: true,
            due: true,
            categories: true,
            parent: true,
            attendees: true,
            estimate: true,
        }
    }

    fn holds_attendee(&self, attendee: &Attendee) -> bool {
        user_id(attendee).is_some_and(|id| self.projects.values().any(|p| p.users.contains(&id)))
    }

    fn settle(&self, collection: &str, fresh: &mut Fields, known: &Fields) {
        keep_finer(fresh, known);
        let Some(project) = self.projects.get(collection) else {
            return;
        };
        // プロジェクトにないカテゴリーは、アプリだけのラベルとして残す
        for c in &known.categories {
            if !project.categories.contains_key(c) && !fresh.categories.contains(c) {
                fresh.categories.push(c.clone());
            }
        }
        // 担当者は 1 人。2 人目からは、アプリだけの担当に残す
        let first = self.assignee(collection, known);
        for a in &known.attendees {
            let held = user_id(a).is_some_and(|id| project.users.contains(&id));
            if held && user_id(a) != first && !fresh.attendees.iter().any(|f| f.uri == a.uri) {
                fresh.attendees.push(a.clone());
            }
        }
    }
}

/// API キーで Backlog につなぐ。`url` はアカウントの URL（`backlog+https://…`）。
pub fn connect(url: &str, key: &str) -> Bridge<Backlog<Api>> {
    Bridge::new(Backlog::new(api(url, key), server(url)), TimeZone::system())
}

/// API キーで Backlog を調べ、参加しているプロジェクトを並べる。`url` はアカウントの URL。
pub fn discover<T: Transport>(url: &str, t: &mut T) -> Result<Discovery, String> {
    let me = ok(t, "users/myself")?;
    let login = me["userId"]
        .as_str()
        .or(me["name"].as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or("Backlog のユーザーを読めませんでした")?
        .to_owned();
    let mut addresses = Vec::new();
    if let Some(id) = me["id"].as_u64() {
        addresses.push(user_uri(id));
    }
    if let Some(mail) = me["mailAddress"].as_str().filter(|m| !m.is_empty()) {
        addresses.push(format!("mailto:{}", mail.to_lowercase()));
    }
    let calendars = list(&ok(t, "projects?archived=false")?)
        .iter()
        .filter_map(|p| {
            Some(Found {
                href: format!("{}/", p["id"].as_u64()?),
                name: p["name"].as_str().unwrap_or("").to_owned(),
                read_only: false,
            })
        })
        .collect();
    Ok(Discovery {
        base: url.to_owned(),
        addresses,
        calendars,
        user: Some(login),
    })
}

#[cfg(test)]
mod tests;
