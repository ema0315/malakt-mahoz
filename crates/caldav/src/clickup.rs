//! ClickUp のリストとの同期（[`Service`]）。
//!
//! リスト 1 つを、ワークスペース 1 つにつなぐ。タスク 1 件が 1 つのタスク（サブタスクも同じリストに入る）。
//! トークンは ClickUp の「設定」→「アプリ」の個人用 API トークン（`pk_…`）。
//!
//! - 名前・説明・ステータス・優先度・開始日・期日・予想時間・親タスク・担当者・タグを同期する
//! - 担当者は、リストのメンバーだけを送る。いない人はアプリだけの担当に残る

use std::collections::HashMap;

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde_json::{json, Map, Value};

use crate::bridge::{digest, duration_of, minutes_of, Bridge, Held, Remote, Service};
use crate::http::{Discovery, Found};
use crate::notion::{cancelled, priority_band, status_label, status_of_name};
pub use crate::rest::{escape, Api, Transport};
use crate::{Attendee, Fields, WriteError};

/// ClickUp の API。アカウントの URL にもする。
pub const BASE: &str = "https://api.clickup.com/api/v2/";
/// 担当者の URI の前に付ける印（メールアドレスが分からない人）。
const USER: &str = "urn:clickup:user:";

/// アカウントの URL が ClickUp か。
pub fn is_clickup(url: &str) -> bool {
    url.trim_end_matches('/') == BASE.trim_end_matches('/')
}

/// トークンで ClickUp の API を呼ぶ入口。
pub fn api(token: &str) -> Api {
    Api::new(
        "ClickUp",
        BASE,
        vec![("Authorization", token.trim().to_owned())],
    )
}

/// 失敗の返事の文。
fn message(status: u16, body: &Value) -> String {
    let text = body["err"].as_str().unwrap_or("");
    match status {
        401 => "ClickUp のトークンが正しくありません".into(),
        403 => format!("ClickUp で権限がありません。{text}"),
        404 => "ClickUp で見つかりません".into(),
        _ if text.is_empty() => format!("ClickUp がエラーを返しました（{status}）"),
        _ => format!("ClickUp がエラーを返しました（{status}）。{text}"),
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

fn send<T: Transport>(
    t: &mut T,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, WriteError> {
    let (status, v) = t.call(method, path, body).map_err(WriteError::Other)?;
    match status {
        200..=299 => Ok(v),
        403 => Err(WriteError::Forbidden(
            v["err"].as_str().unwrap_or("").to_owned(),
        )),
        404 => Err(WriteError::Gone),
        _ => Err(WriteError::Other(message(status, &v))),
    }
}

fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

/// 担当者の URI。メールアドレスが分かれば `mailto:`、分からなければ ClickUp のユーザーの ID。
fn user_uri(user: &Value) -> Option<(String, String)> {
    let id = user["id"].as_u64()?;
    let name = user["username"].as_str().unwrap_or("").to_owned();
    let uri = match user["email"].as_str() {
        Some(e) if !e.is_empty() => format!("mailto:{}", e.to_lowercase()),
        _ => format!("{USER}{id}"),
    };
    Some((uri, name))
}

/// 優先度（1 Urgent・2 High・3 Normal・4 Low）から、1・2・5・9。なしは 0。
fn priority_of(p: &Value) -> u8 {
    let id = p["id"]
        .as_str()
        .and_then(|s| s.parse::<u8>().ok())
        .or(p["id"].as_u64().map(|n| n as u8));
    match id {
        Some(1) => 1,
        Some(2) => 2,
        Some(3) => 5,
        Some(4) => 9,
        _ => 0,
    }
}

fn priority_value(p: u8) -> Value {
    match priority_band(p) {
        0 => Value::Null,
        5 => json!(3),
        9 => json!(4),
        // 高は High（Urgent は ClickUp でだけ選ぶ）
        _ => json!(2),
    }
}

/// リストのステータス（並び順）。種類は `open`・`custom`・`done`・`closed`。
#[derive(Debug, Clone)]
struct Status {
    name: String,
    kind: String,
}

/// ClickUp のリストとの同期。
pub struct ClickUp<T> {
    t: T,
    zone: TimeZone,
    statuses: HashMap<String, Vec<Status>>,
    /// リストのメンバー（URI から ID）。
    members: HashMap<String, HashMap<String, u64>>,
}

impl<T: Transport> ClickUp<T> {
    pub fn new(t: T, zone: TimeZone) -> Self {
        ClickUp {
            t,
            zone,
            statuses: HashMap::new(),
            members: HashMap::new(),
        }
    }

    pub fn transport(&mut self) -> &mut T {
        &mut self.t
    }

    /// リストのステータスとメンバーを読む。`fresh` なら読み直す。
    fn load(&mut self, collection: &str, fresh: bool) -> Result<(), String> {
        if !fresh && self.statuses.contains_key(collection) {
            return Ok(());
        }
        let l = ok(&mut self.t, &format!("list/{collection}"))?;
        let mut statuses: Vec<(i64, Status)> = list(&l["statuses"])
            .iter()
            .filter_map(|s| {
                Some((
                    s["orderindex"].as_i64().unwrap_or(0),
                    Status {
                        name: s["status"].as_str()?.to_owned(),
                        kind: s["type"].as_str().unwrap_or("custom").to_owned(),
                    },
                ))
            })
            .collect();
        statuses.sort_by_key(|(o, _)| *o);
        let m = ok(&mut self.t, &format!("list/{collection}/member"))?;
        let members = list(&m["members"])
            .iter()
            .filter_map(|u| Some((user_uri(u)?.0, u["id"].as_u64()?)))
            .collect();
        self.statuses.insert(
            collection.to_owned(),
            statuses.into_iter().map(|(_, s)| s).collect(),
        );
        self.members.insert(collection.to_owned(), members);
        Ok(())
    }

    /// ステータスを、タスクの状態にする。
    fn status_of(status: &Value) -> &'static str {
        let name = status["status"].as_str().unwrap_or("");
        match status["type"].as_str().unwrap_or("") {
            "closed" | "done" if cancelled(name) => "CANCELLED",
            "closed" | "done" => "COMPLETED",
            "open" => "NEEDS-ACTION",
            "custom" => "IN-PROCESS",
            _ => status_of_name(name),
        }
    }

    /// タスクの状態に当たるステータスの名前。
    fn status_name(&self, collection: &str, status: &str) -> Result<String, WriteError> {
        let all = self
            .statuses
            .get(collection)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let of = |kinds: &[&str]| -> Vec<&Status> {
            all.iter()
                .filter(|s| kinds.contains(&s.kind.as_str()))
                .collect()
        };
        let found = match status {
            "IN-PROCESS" => {
                let custom = of(&["custom"]);
                custom
                    .iter()
                    .find(|s| status_of_name(&s.name) == "IN-PROCESS")
                    .or(custom.first())
                    .copied()
            }
            "COMPLETED" => {
                let done = of(&["done", "closed"]);
                done.iter()
                    .find(|s| !cancelled(&s.name))
                    .or(done.first())
                    .copied()
            }
            "CANCELLED" => {
                let done = of(&["closed", "done"]);
                done.iter()
                    .find(|s| cancelled(&s.name))
                    .or(of(&["closed"]).first())
                    .or(done.first())
                    .copied()
            }
            _ => of(&["open"]).first().copied(),
        };
        found.map(|s| s.name.clone()).ok_or_else(|| {
            WriteError::Other(format!(
                "ClickUp のリストに、状態「{}」に当たるステータスがありません",
                status_label(status)
            ))
        })
    }

    /// ミリ秒の時刻を、`YYYY-MM-DD` か `YYYY-MM-DD HH:MM`（`zone` の時刻）にする。
    fn read_date(&self, ms: &Value, with_time: &Value) -> Option<String> {
        let ms = ms
            .as_str()
            .and_then(|s| s.parse::<i64>().ok())
            .or(ms.as_i64())?;
        let t = Timestamp::from_millisecond(ms).ok()?;
        let z = t.to_zoned_datetime(self.zone.clone());
        let format = if with_time.as_bool() == Some(true) {
            "%Y-%m-%d %H:%M"
        } else {
            "%Y-%m-%d"
        };
        Some(z.strftime(format).to_string())
    }

    /// `YYYY-MM-DD` か `YYYY-MM-DD HH:MM` を、ミリ秒の時刻と、時刻があるかにする。
    fn write_date(&self, v: &str) -> Option<(i64, bool)> {
        let (dt, time) = match v.split_once(' ') {
            Some(_) => (DateTime::strptime("%Y-%m-%d %H:%M", v).ok()?, true),
            None => (DateTime::from(v.parse::<Date>().ok()?), false),
        };
        let z = dt.to_zoned_datetime(self.zone.clone()).ok()?;
        Some((z.timestamp().as_millisecond(), time))
    }

    /// タスクを、アプリのタスクにする。
    fn remote(&self, task: &Value) -> Option<Remote> {
        let id = task["id"].as_str()?.to_owned();
        let mut f = Fields::empty();
        f.summary = task["name"].as_str().unwrap_or("").to_owned();
        f.body = task["description"]
            .as_str()
            .or(task["text_content"].as_str())
            .unwrap_or("")
            .replace("\r\n", "\n")
            .trim_end()
            .to_owned();
        f.url = task["url"].as_str().map(str::to_owned);
        f.status = Self::status_of(&task["status"]).to_owned();
        f.priority = priority_of(&task["priority"]);
        f.start = self.read_date(&task["start_date"], &task["start_date_time"]);
        f.due = self.read_date(&task["due_date"], &task["due_date_time"]);
        f.parent = task["parent"].as_str().map(str::to_owned);
        f.estimate = task["time_estimate"]
            .as_i64()
            .or(task["time_estimate"].as_str().and_then(|s| s.parse().ok()))
            .filter(|ms| *ms > 0)
            .map(|ms| duration_of((ms as u64).div_ceil(60_000)));
        f.categories = list(&task["tags"])
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect();
        f.attendees = list(&task["assignees"])
            .iter()
            .filter_map(user_uri)
            .map(|(uri, name)| Attendee {
                uri,
                name,
                role: "R".into(),
                done: false,
            })
            .collect();
        f.settle();
        let updated = task["date_updated"].as_str().unwrap_or("");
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

    /// リストのメンバーにいる担当者の ID。
    fn assignees(&self, collection: &str, f: &Fields) -> Vec<u64> {
        let Some(members) = self.members.get(collection) else {
            return Vec::new();
        };
        let mut ids: Vec<u64> = f
            .attendees
            .iter()
            .filter_map(|a| {
                members.get(&a.uri).copied().or_else(|| {
                    let id = a.uri.strip_prefix(USER)?.parse().ok()?;
                    members.values().any(|m| *m == id).then_some(id)
                })
            })
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// `old` から `new` で変わった項目（タグを除く）。`old` が `None`（新しく作る）なら、値のあるもの全部。
    fn changes(
        &self,
        collection: &str,
        old: Option<&Fields>,
        new: &Fields,
    ) -> Result<Map<String, Value>, WriteError> {
        let mut out = Map::new();
        let changed = |pick: &dyn Fn(&Fields) -> String| match old {
            Some(o) => pick(o) != pick(new),
            None => !pick(new).is_empty() && pick(new) != pick(&Fields::empty()),
        };
        if old.is_none() || changed(&|f| f.summary.clone()) {
            out.insert("name".into(), json!(new.summary));
        }
        if changed(&|f| f.body.clone()) {
            out.insert("description".into(), json!(new.body));
        }
        if changed(&|f| f.status.clone()) {
            out.insert(
                "status".into(),
                json!(self.status_name(collection, &new.status)?),
            );
        }
        if changed(&|f| priority_band(f.priority).to_string()) {
            out.insert("priority".into(), priority_value(new.priority));
        }
        for (key, pick) in [
            (
                "start_date",
                (|f: &Fields| f.start.clone()) as fn(&Fields) -> Option<String>,
            ),
            ("due_date", |f: &Fields| f.due.clone()),
        ] {
            if !changed(&|f| pick(f).unwrap_or_default()) {
                continue;
            }
            match pick(new) {
                Some(d) => {
                    let (ms, time) = self.write_date(&d).ok_or_else(|| {
                        WriteError::Other(format!("日付 {d} を ClickUp の形にできませんでした"))
                    })?;
                    out.insert(key.into(), json!(ms));
                    out.insert(format!("{key}_time"), json!(time));
                }
                None => {
                    out.insert(key.into(), Value::Null);
                }
            }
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
            out.insert(
                "time_estimate".into(),
                if m == 0 {
                    Value::Null
                } else {
                    json!(m * 60_000)
                },
            );
        }
        if changed(&|f| f.parent.clone().unwrap_or_default()) {
            // ClickUp のサブタスクは、ふつうのタスクに戻せない。親を付け替えるときだけ送る
            if let Some(p) = new.parent.as_deref() {
                out.insert("parent".into(), json!(p));
            }
        }
        let now = self.assignees(collection, new);
        match old {
            None if !now.is_empty() => {
                out.insert("assignees".into(), json!(now));
            }
            None => {}
            Some(o) => {
                let before = self.assignees(collection, o);
                let add: Vec<u64> = now
                    .iter()
                    .filter(|i| !before.contains(i))
                    .copied()
                    .collect();
                let rem: Vec<u64> = before
                    .iter()
                    .filter(|i| !now.contains(i))
                    .copied()
                    .collect();
                if !add.is_empty() || !rem.is_empty() {
                    out.insert("assignees".into(), json!({"add": add, "rem": rem}));
                }
            }
        }
        Ok(out)
    }

    fn task(&mut self, id: &str) -> Result<Option<Value>, String> {
        let (status, v) = self.t.call("GET", &format!("task/{id}"), None)?;
        match status {
            404 => Ok(None),
            200..=299 => Ok(Some(v)),
            _ => Err(message(status, &v)),
        }
    }

    /// タスクが、このリストのものか（ほかへ移したら、ここにはない）。
    fn in_list(task: &Value, collection: &str) -> bool {
        task["list"]["id"].as_str() == Some(collection)
    }
}

impl<T: Transport> Service for ClickUp<T> {
    fn list(&mut self, collection: &str) -> Result<Vec<Remote>, String> {
        // ステータスとメンバーは、同期のたびに読み直す（足したときなど）
        self.load(collection, true)?;
        let mut tasks = Vec::new();
        for page in 0.. {
            let v = ok(
                &mut self.t,
                &format!("list/{collection}/task?page={page}&include_closed=true&subtasks=true"),
            )?;
            let got = list(&v["tasks"]);
            let empty = got.is_empty();
            tasks.extend(got);
            if empty || v["last_page"].as_bool() != Some(false) {
                break;
            }
        }
        Ok(tasks
            .iter()
            .filter(|t| Self::in_list(t, collection))
            .filter_map(|t| self.remote(t))
            .collect())
    }

    fn get(&mut self, collection: &str, id: &str) -> Result<Option<Remote>, String> {
        Ok(self
            .task(id)?
            .filter(|t| Self::in_list(t, collection))
            .and_then(|t| self.remote(&t)))
    }

    fn create(&mut self, collection: &str, fields: &Fields) -> Result<Remote, WriteError> {
        self.load(collection, false).map_err(WriteError::Other)?;
        let mut body = self.changes(collection, None, fields)?;
        if !fields.categories.is_empty() {
            body.insert("tags".into(), json!(fields.categories));
        }
        let v = send(
            &mut self.t,
            "POST",
            &format!("list/{collection}/task"),
            Some(&Value::Object(body)),
        )?;
        self.remote(&v)
            .ok_or_else(|| WriteError::Other("ClickUp で作ったタスクを読めませんでした".into()))
    }

    fn update(
        &mut self,
        collection: &str,
        id: &str,
        etag: &str,
        fields: &Fields,
    ) -> Result<Remote, WriteError> {
        self.load(collection, false).map_err(WriteError::Other)?;
        let task = self
            .task(id)
            .map_err(WriteError::Other)?
            .filter(|t| Self::in_list(t, collection))
            .ok_or(WriteError::Gone)?;
        let current = self
            .remote(&task)
            .ok_or_else(|| WriteError::Other("ClickUp のタスクを読めませんでした".into()))?;
        if current.etag != etag {
            return Err(WriteError::Conflict);
        }
        let changes = self.changes(collection, Some(&current.fields), fields)?;
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let add: Vec<&String> = fields
            .categories
            .iter()
            .filter(|c| !current.fields.categories.iter().any(|o| same(o, c)))
            .collect();
        let rem: Vec<&String> = current
            .fields
            .categories
            .iter()
            .filter(|o| !fields.categories.iter().any(|c| same(o, c)))
            .collect();
        if changes.is_empty() && add.is_empty() && rem.is_empty() {
            return Ok(current);
        }
        if !changes.is_empty() {
            send(
                &mut self.t,
                "PUT",
                &format!("task/{id}"),
                Some(&Value::Object(changes)),
            )?;
        }
        for tag in add {
            send(
                &mut self.t,
                "POST",
                &format!("task/{id}/tag/{}", escape(tag)),
                None,
            )?;
        }
        for tag in rem {
            send(
                &mut self.t,
                "DELETE",
                &format!("task/{id}/tag/{}", escape(tag)),
                None,
            )?;
        }
        let task = self
            .task(id)
            .map_err(WriteError::Other)?
            .ok_or(WriteError::Gone)?;
        self.remote(&task)
            .ok_or_else(|| WriteError::Other("ClickUp で書いたタスクを読めませんでした".into()))
    }

    fn delete(&mut self, _collection: &str, id: &str) -> Result<(), WriteError> {
        send(&mut self.t, "DELETE", &format!("task/{id}"), None).map(|_| ())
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
        self.members.values().any(|m| {
            m.contains_key(&attendee.uri)
                || attendee
                    .uri
                    .strip_prefix(USER)
                    .and_then(|i| i.parse::<u64>().ok())
                    .is_some_and(|id| m.values().any(|v| *v == id))
        })
    }

    fn settle(&self, _collection: &str, fresh: &mut Fields, known: &Fields) {
        // 予想時間は分で持つ。同じ長さなら、アプリの単位（日など）のまま
        if fresh.estimate.as_deref().and_then(minutes_of)
            == known.estimate.as_deref().and_then(minutes_of)
        {
            fresh.estimate = known.estimate.clone();
        }
        // タグは小文字になることがある。同じタグなら、アプリの書き方のまま
        for c in &mut fresh.categories {
            if let Some(k) = known
                .categories
                .iter()
                .find(|k| k.to_lowercase() == c.to_lowercase())
            {
                *c = k.clone();
            }
        }
    }
}

/// トークンで ClickUp につなぐ。時刻はこの PC の時刻帯で読み書きする。
pub fn connect(token: &str) -> Bridge<ClickUp<Api>> {
    let zone = TimeZone::system();
    Bridge::new(ClickUp::new(api(token), zone.clone()), zone)
}

/// トークンで ClickUp を調べ、見えるリストを「スペース / フォルダー / リスト」の名前で並べる。
pub fn discover<T: Transport>(t: &mut T) -> Result<Discovery, String> {
    let me = ok(t, "user")?;
    let me = &me["user"];
    let name = me["username"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .or(me["email"].as_str())
        .ok_or("ClickUp のユーザーを読めませんでした")?
        .to_owned();
    let mut addresses = Vec::new();
    if let Some(e) = me["email"].as_str().filter(|e| !e.is_empty()) {
        addresses.push(format!("mailto:{}", e.to_lowercase()));
    }
    if let Some(id) = me["id"].as_u64() {
        addresses.push(format!("{USER}{id}"));
    }
    let teams = list(&ok(t, "team")?["teams"]);
    let several = teams.len() > 1;
    let mut calendars = Vec::new();
    for team in &teams {
        let Some(team_id) = team["id"].as_str() else {
            continue;
        };
        let team_name = team["name"].as_str().unwrap_or("");
        let spaces = list(&ok(t, &format!("team/{team_id}/space?archived=false"))?["spaces"]);
        for space in &spaces {
            let Some(space_id) = space["id"].as_str() else {
                continue;
            };
            let mut prefix = String::new();
            if several {
                prefix.push_str(&format!("{team_name} / "));
            }
            prefix.push_str(space["name"].as_str().unwrap_or(""));
            let mut add = |l: &Value, path: &str| {
                if let Some(id) = l["id"].as_str() {
                    calendars.push(Found {
                        href: format!("{id}/"),
                        name: format!("{path} / {}", l["name"].as_str().unwrap_or("")),
                        read_only: false,
                    });
                }
            };
            for folder in
                list(&ok(t, &format!("space/{space_id}/folder?archived=false"))?["folders"])
            {
                let path = format!("{prefix} / {}", folder["name"].as_str().unwrap_or(""));
                for l in list(&folder["lists"]) {
                    add(&l, &path);
                }
            }
            for l in list(&ok(t, &format!("space/{space_id}/list?archived=false"))?["lists"]) {
                add(&l, &prefix);
            }
        }
    }
    Ok(Discovery {
        base: BASE.into(),
        addresses,
        calendars,
        user: Some(name),
    })
}

#[cfg(test)]
mod tests;
