//! Redmine のプロジェクトとの同期（[`Service`]）。
//!
//! プロジェクト 1 つを、ワークスペース 1 つにつなぐ。チケット 1 件が 1 つのタスク（サブプロジェクトの
//! チケットは、サブプロジェクトの側に入る）。キーは個人設定の「API アクセスキー」で、管理の設定で
//! REST API を有効にしておく。
//!
//! - 題名・説明・ステータス・優先度・開始日・期日・進捗率・予定工数・親チケット・担当者を同期する
//! - Redmine の担当者は 1 人なので、2 人目からと、プロジェクトのメンバーでない人はアプリだけの担当に残る
//! - タグ（ラベル）は同期せず、アプリだけの値として残る
//! - 日付は日だけ、工数は時間で持つ。同じ日・同じ長さなら、アプリの書き方（時刻や日の単位）のまま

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
pub const PREFIX: &str = "redmine+";
/// 担当者の URI の前に付ける印。
const USER: &str = "urn:redmine:user:";

/// アカウントの URL が Redmine か。
pub fn is_redmine(url: &str) -> bool {
    url.starts_with(PREFIX)
}

/// サーバーの URL（`https://redmine.example.com/`）から、アカウントの URL。
pub fn account_url(server: &str) -> String {
    let mut s = server.trim().to_owned();
    if !s.ends_with('/') {
        s.push('/');
    }
    format!("{PREFIX}{s}")
}

/// アカウントの URL から、サーバーの URL。
fn server(url: &str) -> &str {
    url.strip_prefix(PREFIX).unwrap_or(url)
}

/// API キーで Redmine の API を呼ぶ入口。
pub fn api(url: &str, key: &str) -> Api {
    Api::new(
        "Redmine",
        server(url),
        vec![("X-Redmine-API-Key", key.trim().to_owned())],
    )
}

fn errors_of(body: &Value) -> String {
    body["errors"]
        .as_array()
        .map(|e| {
            e.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("、")
        })
        .unwrap_or_default()
}

/// 失敗の返事の文。
fn message(status: u16, body: &Value) -> String {
    let errors = errors_of(body);
    match status {
        401 => "Redmine の API キーが正しくありません".into(),
        403 => "Redmine で権限がありません。管理の設定で REST API が有効か、プロジェクトのロールを確認してください".into(),
        404 => "Redmine で見つかりません".into(),
        422 => format!("Redmine が受け付けませんでした。{errors}"),
        _ if errors.is_empty() => format!("Redmine がエラーを返しました（{status}）"),
        _ => format!("Redmine がエラーを返しました（{status}）。{errors}"),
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

/// 一覧を、`offset` をたどって全部読む。`key` は返事の中の一覧の名前。
fn paged<T: Transport>(t: &mut T, path: &str, key: &str) -> Result<Vec<Value>, String> {
    let sep = if path.contains('?') { '&' } else { '?' };
    let mut out = Vec::new();
    loop {
        let value = ok(t, &format!("{path}{sep}limit=100&offset={}", out.len()))?;
        let page = value[key].as_array().cloned().unwrap_or_default();
        let total = value["total_count"].as_u64().unwrap_or(0) as usize;
        let empty = page.is_empty();
        out.extend(page);
        if empty || out.len() >= total {
            return Ok(out);
        }
    }
}

fn user_uri(id: u64) -> String {
    format!("{USER}{id}")
}

fn user_id(a: &Attendee) -> Option<u64> {
    a.uri.strip_prefix(USER)?.parse().ok()
}

#[derive(Debug, Clone)]
struct Status {
    id: u64,
    name: String,
    closed: bool,
}

/// 優先度（位置の順、低い方から）と、標準の位置。
#[derive(Debug, Clone, Default)]
struct Priorities {
    all: Vec<(u64, String)>,
    default: usize,
}

impl Priorities {
    /// 位置から、1（最高）・2（高）・5（中）・9（低）。
    fn band_at(&self, i: usize) -> u8 {
        let d = self.default;
        if i < d {
            9
        } else if i == d {
            5
        } else if i == d + 1 {
            2
        } else {
            1
        }
    }

    fn read(&self, id: u64, name: &str) -> u8 {
        match self.all.iter().position(|(p, _)| *p == id) {
            Some(i) => self.band_at(i),
            None => match crate::notion::priority_of_name(name) {
                0 => 5,
                p => p,
            },
        }
    }

    /// 優先度の数（1〜9）に近いものの ID。
    fn id_for(&self, p: u8) -> Option<u64> {
        let last = self.all.len().checked_sub(1)?;
        let d = self.default.min(last);
        let i = match priority_band(p) {
            9 => d.saturating_sub(1),
            5 => d,
            // 高は、標準の 1 つ上
            _ => (d + 1).min(last),
        };
        Some(self.all[i].0)
    }
}

/// Redmine のプロジェクトとの同期。
pub struct Redmine<T> {
    t: T,
    /// サーバーの URL（`/` で終わる）。チケットの画面の URL に使う。
    base: String,
    statuses: Option<Vec<Status>>,
    priorities: Option<Priorities>,
    /// プロジェクトごとの、担当にできるメンバーの ID。
    members: HashMap<String, Vec<u64>>,
}

impl<T: Transport> Redmine<T> {
    /// `server` はサーバーの URL（`https://redmine.example.com/`）。
    pub fn new(t: T, server: &str) -> Self {
        let mut base = server.trim().to_owned();
        if !base.ends_with('/') {
            base.push('/');
        }
        Redmine {
            t,
            base,
            statuses: None,
            priorities: None,
            members: HashMap::new(),
        }
    }

    pub fn transport(&mut self) -> &mut T {
        &mut self.t
    }

    /// ステータスと優先度を読む。`fresh` なら読み直す。
    fn load(&mut self, fresh: bool) -> Result<(), String> {
        if fresh || self.statuses.is_none() {
            let v = ok(&mut self.t, "issue_statuses.json")?;
            self.statuses = Some(
                v["issue_statuses"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| {
                        Some(Status {
                            id: s["id"].as_u64()?,
                            name: s["name"].as_str().unwrap_or("").to_owned(),
                            closed: s["is_closed"].as_bool() == Some(true),
                        })
                    })
                    .collect(),
            );
        }
        if fresh || self.priorities.is_none() {
            let v = ok(&mut self.t, "enumerations/issue_priorities.json")?;
            let list: Vec<&Value> = v["issue_priorities"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["active"].as_bool() != Some(false))
                .collect();
            let all: Vec<(u64, String)> = list
                .iter()
                .filter_map(|p| {
                    Some((
                        p["id"].as_u64()?,
                        p["name"].as_str().unwrap_or("").to_owned(),
                    ))
                })
                .collect();
            let default = list
                .iter()
                .position(|p| p["is_default"].as_bool() == Some(true))
                .unwrap_or(all.len() / 2);
            self.priorities = Some(Priorities { all, default });
        }
        Ok(())
    }

    fn load_members(&mut self, collection: &str, fresh: bool) -> Result<(), String> {
        if fresh || !self.members.contains_key(collection) {
            let all = paged(
                &mut self.t,
                &format!("projects/{collection}/memberships.json"),
                "memberships",
            )?;
            let ids = all
                .iter()
                .filter_map(|m| m["user"]["id"].as_u64())
                .collect();
            self.members.insert(collection.to_owned(), ids);
        }
        Ok(())
    }

    /// チケットの状態を、タスクの状態にする。未完了のステータスのうち、いちばん前のものが未着手。
    fn status_of(&self, status: &Value) -> &'static str {
        let id = status["id"].as_u64().unwrap_or(0);
        let name = status["name"].as_str().unwrap_or("");
        let known = self
            .statuses
            .as_ref()
            .and_then(|all| Some((all, all.iter().find(|s| s.id == id)?)));
        let closed = status["is_closed"]
            .as_bool()
            .or(known.map(|(_, s)| s.closed));
        match closed {
            Some(true) if cancelled(name) => "CANCELLED",
            Some(true) => "COMPLETED",
            Some(false) => match known {
                Some((all, _)) if all.iter().find(|s| !s.closed).map(|s| s.id) == Some(id) => {
                    "NEEDS-ACTION"
                }
                Some(_) => "IN-PROCESS",
                None => status_of_name(name),
            },
            None => status_of_name(name),
        }
    }

    /// タスクの状態に当たるステータスの ID。
    fn status_id(&self, status: &str) -> Result<u64, WriteError> {
        let all = self.statuses.as_deref().unwrap_or_default();
        let open: Vec<&Status> = all.iter().filter(|s| !s.closed).collect();
        let closed: Vec<&Status> = all.iter().filter(|s| s.closed).collect();
        let found = match status {
            "IN-PROCESS" => open
                .iter()
                .skip(1)
                .find(|s| status_of_name(&s.name) == "IN-PROCESS")
                .or(open.get(1))
                .or(open.first()),
            "COMPLETED" => closed
                .iter()
                .find(|s| !cancelled(&s.name))
                .or(closed.first()),
            "CANCELLED" => closed
                .iter()
                .find(|s| cancelled(&s.name))
                .or(closed.first()),
            _ => open.first(),
        };
        found.map(|s| s.id).ok_or_else(|| {
            WriteError::Other(format!(
                "Redmine に、状態「{}」に当たるステータスがありません",
                status_label(status)
            ))
        })
    }

    /// チケットを、タスクにする。
    fn remote(&self, issue: &Value) -> Option<Remote> {
        let id = issue["id"].as_u64()?.to_string();
        let mut f = Fields::empty();
        f.summary = issue["subject"].as_str().unwrap_or("").to_owned();
        f.body = issue["description"]
            .as_str()
            .unwrap_or("")
            .replace("\r\n", "\n")
            .trim_end()
            .to_owned();
        f.url = Some(format!("{}issues/{id}", self.base));
        f.status = self.status_of(&issue["status"]).to_owned();
        f.priority = self.priorities.as_ref().map_or(5, |p| {
            p.read(
                issue["priority"]["id"].as_u64().unwrap_or(0),
                issue["priority"]["name"].as_str().unwrap_or(""),
            )
        });
        f.percent = issue["done_ratio"].as_u64().unwrap_or(0).min(100) as u8;
        f.start = issue["start_date"].as_str().map(|d| day(d).to_owned());
        f.due = issue["due_date"].as_str().map(|d| day(d).to_owned());
        f.parent = issue["parent"]["id"].as_u64().map(|p| p.to_string());
        f.estimate = issue["estimated_hours"]
            .as_f64()
            .filter(|h| *h > 0.0)
            .map(|h| duration_of((h * 60.0).round() as u64));
        if let Some(a) = issue["assigned_to"]["id"].as_u64() {
            f.attendees.push(Attendee {
                uri: user_uri(a),
                name: issue["assigned_to"]["name"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned(),
                role: "R".into(),
                done: false,
            });
        }
        f.settle();
        let updated = issue["updated_on"].as_str().unwrap_or("");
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
        let members = self.members.get(collection)?;
        f.attendees
            .iter()
            .filter_map(user_id)
            .find(|id| members.contains(id))
    }

    /// `old` から `new` で変わった項目。`old` が `None`（新しく作る）なら、値のあるもの全部。
    fn changes(
        &self,
        collection: &str,
        old: Option<&Fields>,
        new: &Fields,
    ) -> Result<Map<String, Value>, WriteError> {
        let mut out = Map::new();
        let changed = |pick: fn(&Fields) -> String| match old {
            Some(o) => pick(o) != pick(new),
            None => !pick(new).is_empty() && pick(new) != pick(&Fields::empty()),
        };
        if old.is_none() || changed(|f| f.summary.clone()) {
            out.insert("subject".into(), json!(new.summary));
        }
        if changed(|f| f.body.clone()) {
            out.insert("description".into(), json!(new.body));
        }
        if changed(|f| f.status.clone()) {
            out.insert("status_id".into(), json!(self.status_id(&new.status)?));
        }
        if changed(|f| priority_band(f.priority).to_string()) && new.priority != 0 {
            if let Some(id) = self
                .priorities
                .as_ref()
                .and_then(|p| p.id_for(new.priority))
            {
                out.insert("priority_id".into(), json!(id));
            }
        }
        if changed(|f| f.percent.to_string()) {
            out.insert("done_ratio".into(), json!(new.percent));
        }
        for (key, pick) in [
            (
                "start_date",
                (|f: &Fields| {
                    f.start
                        .as_deref()
                        .map(|d| day(d).to_owned())
                        .unwrap_or_default()
                }) as fn(&Fields) -> String,
            ),
            ("due_date", |f: &Fields| {
                f.due
                    .as_deref()
                    .map(|d| day(d).to_owned())
                    .unwrap_or_default()
            }),
        ] {
            if changed(pick) {
                out.insert(key.into(), json!(pick(new)));
            }
        }
        let minutes = |f: &Fields| {
            f.estimate
                .as_deref()
                .and_then(minutes_of)
                .unwrap_or(0)
                .to_string()
        };
        if changed(minutes) {
            let m = new.estimate.as_deref().and_then(minutes_of).unwrap_or(0);
            let hours = (m as f64 / 60.0 * 100.0).round() / 100.0;
            out.insert(
                "estimated_hours".into(),
                if m == 0 { json!("") } else { json!(hours) },
            );
        }
        if changed(|f| f.parent.clone().unwrap_or_default()) {
            match new.parent.as_deref() {
                None => {
                    out.insert("parent_issue_id".into(), json!(""));
                }
                Some(p) => {
                    // まだ Redmine にない親（このアプリで作ったばかり）は、次の同期でつなぐ
                    if let Ok(id) = p.parse::<u64>() {
                        out.insert("parent_issue_id".into(), json!(id));
                    }
                }
            }
        }
        let now = self.assignee(collection, new);
        let before = old.and_then(|o| self.assignee(collection, o));
        if now != before && !(old.is_none() && now.is_none()) {
            out.insert(
                "assigned_to_id".into(),
                now.map_or_else(|| json!(""), |id| json!(id)),
            );
        }
        Ok(out)
    }

    fn issue(&mut self, id: &str) -> Result<Option<Value>, String> {
        let (status, v) = self.t.call("GET", &format!("issues/{id}.json"), None)?;
        match status {
            404 => Ok(None),
            200..=299 => Ok(Some(v["issue"].clone())),
            _ => Err(message(status, &v)),
        }
    }

    /// チケットが、このプロジェクトのものか（ほかへ移したら、ここにはない）。
    fn in_project(issue: &Value, collection: &str) -> bool {
        issue["project"]["id"]
            .as_u64()
            .is_some_and(|p| p.to_string() == collection)
    }
}

impl<T: Transport> Service for Redmine<T> {
    fn list(&mut self, collection: &str) -> Result<Vec<Remote>, String> {
        // ステータス・優先度・メンバーは、同期のたびに読み直す（足したときなど）
        self.load(true)?;
        self.load_members(collection, true)?;
        let issues = paged(
            &mut self.t,
            &format!("issues.json?project_id={collection}&subproject_id=!*&status_id=*&sort=id"),
            "issues",
        )?;
        Ok(issues
            .iter()
            .filter(|i| Self::in_project(i, collection))
            .filter_map(|i| self.remote(i))
            .collect())
    }

    fn get(&mut self, collection: &str, id: &str) -> Result<Option<Remote>, String> {
        self.load(false)?;
        Ok(self
            .issue(id)?
            .filter(|i| Self::in_project(i, collection))
            .and_then(|i| self.remote(&i)))
    }

    fn create(&mut self, collection: &str, fields: &Fields) -> Result<Remote, WriteError> {
        self.load(false).map_err(WriteError::Other)?;
        self.load_members(collection, false)
            .map_err(WriteError::Other)?;
        let mut issue = self.changes(collection, None, fields)?;
        issue.insert(
            "project_id".into(),
            collection
                .parse::<u64>()
                .map_or_else(|_| json!(collection), |id| json!(id)),
        );
        let (status, v) = self
            .t
            .call("POST", "issues.json", Some(&json!({ "issue": issue })))
            .map_err(WriteError::Other)?;
        if !(200..300).contains(&status) {
            return Err(write_error(status, &v));
        }
        self.remote(&v["issue"])
            .ok_or_else(|| WriteError::Other("Redmine で作ったチケットを読めませんでした".into()))
    }

    fn update(
        &mut self,
        collection: &str,
        id: &str,
        etag: &str,
        fields: &Fields,
    ) -> Result<Remote, WriteError> {
        self.load(false).map_err(WriteError::Other)?;
        self.load_members(collection, false)
            .map_err(WriteError::Other)?;
        let issue = self
            .issue(id)
            .map_err(WriteError::Other)?
            .filter(|i| Self::in_project(i, collection))
            .ok_or(WriteError::Gone)?;
        let current = self
            .remote(&issue)
            .ok_or_else(|| WriteError::Other("Redmine のチケットを読めませんでした".into()))?;
        if current.etag != etag {
            return Err(WriteError::Conflict);
        }
        let changes = self.changes(collection, Some(&current.fields), fields)?;
        if changes.is_empty() {
            return Ok(current);
        }
        let (status, v) = self
            .t
            .call(
                "PUT",
                &format!("issues/{id}.json"),
                Some(&json!({ "issue": changes })),
            )
            .map_err(WriteError::Other)?;
        if !(200..300).contains(&status) {
            return Err(write_error(status, &v));
        }
        let issue = self
            .issue(id)
            .map_err(WriteError::Other)?
            .ok_or(WriteError::Gone)?;
        self.remote(&issue)
            .ok_or_else(|| WriteError::Other("Redmine で書いたチケットを読めませんでした".into()))
    }

    fn delete(&mut self, _collection: &str, id: &str) -> Result<(), WriteError> {
        let (status, v) = self
            .t
            .call("DELETE", &format!("issues/{id}.json"), None)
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
            percent: true,
            start: true,
            due: true,
            categories: false,
            parent: true,
            attendees: true,
            estimate: true,
        }
    }

    fn holds_attendee(&self, attendee: &Attendee) -> bool {
        user_id(attendee).is_some_and(|id| self.members.values().any(|m| m.contains(&id)))
    }

    fn settle(&self, collection: &str, fresh: &mut Fields, known: &Fields) {
        keep_finer(fresh, known);
        // 担当者は 1 人。2 人目からは、アプリだけの担当に残す
        let first = self.assignee(collection, known);
        for a in &known.attendees {
            let held = user_id(a).is_some_and(|id| {
                self.members
                    .get(collection)
                    .is_some_and(|m| m.contains(&id))
            });
            if held && user_id(a) != first && !fresh.attendees.iter().any(|f| f.uri == a.uri) {
                fresh.attendees.push(a.clone());
            }
        }
    }
}

/// API キーで Redmine につなぐ。`url` はアカウントの URL（`redmine+https://…`）。
pub fn connect(url: &str, key: &str) -> Bridge<Redmine<Api>> {
    Bridge::new(Redmine::new(api(url, key), server(url)), TimeZone::system())
}

/// API キーで Redmine を調べ、見えるプロジェクトを並べる。`url` はアカウントの URL。
pub fn discover<T: Transport>(url: &str, t: &mut T) -> Result<Discovery, String> {
    let me = ok(t, "users/current.json")?;
    let me = &me["user"];
    let login = me["login"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("Redmine のユーザーを読めませんでした")?
        .to_owned();
    let mut addresses = Vec::new();
    if let Some(id) = me["id"].as_u64() {
        addresses.push(user_uri(id));
    }
    if let Some(mail) = me["mail"].as_str().filter(|m| !m.is_empty()) {
        addresses.push(format!("mailto:{}", mail.to_lowercase()));
    }
    let projects = paged(t, "projects.json", "projects")?;
    let names: HashMap<u64, (String, Option<u64>)> = projects
        .iter()
        .filter_map(|p| {
            Some((
                p["id"].as_u64()?,
                (
                    p["name"].as_str().unwrap_or("").to_owned(),
                    p["parent"]["id"].as_u64(),
                ),
            ))
        })
        .collect();
    let full_name = |id: u64| {
        let mut parts = Vec::new();
        let mut at = Some(id);
        while let Some(i) = at {
            let Some((name, parent)) = names.get(&i) else {
                break;
            };
            parts.push(name.clone());
            // 親をたどる（壊れたデータで回り続けないよう、数で止める）
            at = parent.filter(|_| parts.len() < 16);
        }
        parts.reverse();
        parts.join(" » ")
    };
    let calendars = projects
        .iter()
        .filter_map(|p| {
            let id = p["id"].as_u64()?;
            Some(Found {
                href: format!("{id}/"),
                name: full_name(id),
                // 終了したプロジェクトは読むだけ
                read_only: p["status"].as_u64() == Some(5),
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
