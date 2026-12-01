//! Notion のデータベースとの同期（[`Service`]）。
//!
//! データベース 1 つを、ワークスペース 1 つにつなぐ。データベースの 1 行（ページ）が 1 つのタスク。
//! プロパティは、種類と名前で見分ける（タイトル、ステータス、日付、ユーザー、優先度のセレクト、
//! タグのマルチセレクト、説明のテキスト、進捗の数値、親のリレーション）。データベースにないものは
//! 送らず、アプリだけの値として残す。ページの本文は同期しない。
//!
//! トークンは Notion のインテグレーション（内部インテグレーションのシークレット）。
//! インテグレーションにつないだ（共有した）データベースだけが見える。

use std::collections::HashMap;

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde_json::{json, Map, Value};

use crate::bridge::{digest, Held, Remote, Service};
use crate::http::{Discovery, Found};
use crate::{Attendee, Fields, WriteError};

/// Notion の API。アカウントの URL にもする。
pub const BASE: &str = "https://api.notion.com/v1/";
const VERSION: &str = "2022-06-28";
/// 1 つのテキストに入れられる長さ。
const TEXT_CHUNK: usize = 2000;

/// アカウントの URL が Notion か。
pub fn is_notion(url: &str) -> bool {
    url.trim_end_matches('/') == BASE.trim_end_matches('/')
}

pub use crate::rest::{Api, Transport};

/// トークンで Notion の API を呼ぶ入口。
pub fn api(token: &str) -> Api {
    Api::new(
        "Notion",
        BASE,
        vec![
            ("Authorization", format!("Bearer {}", token.trim())),
            ("Notion-Version", VERSION.to_owned()),
        ],
    )
}

/// 失敗の返事の文。
fn message(status: u16, body: &Value) -> String {
    let text = body.get("message").and_then(Value::as_str).unwrap_or("");
    match status {
        401 => "Notion のトークンが正しくありません".into(),
        403 => format!("Notion で権限がありません。{text}"),
        404 => "Notion で見つかりません。インテグレーションにデータベースをつないでいるか確認してください".into(),
        _ if text.is_empty() => format!("Notion がエラーを返しました（{status}）"),
        _ => format!("Notion がエラーを返しました（{status}）。{text}"),
    }
}

fn ok<T: Transport>(
    t: &mut T,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let (status, value) = t.call(method, path, body)?;
    if (200..300).contains(&status) {
        Ok(value)
    } else {
        Err(message(status, &value))
    }
}

fn write_error(status: u16, body: &Value) -> WriteError {
    match status {
        403 => WriteError::Forbidden(
            body.get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
        ),
        404 => WriteError::Gone,
        409 => WriteError::Conflict,
        _ => WriteError::Other(message(status, body)),
    }
}

/// 一覧を、`next_cursor` をたどって全部読む。
fn paged<T: Transport>(
    t: &mut T,
    method: &str,
    path: &str,
    body: Value,
) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let (path, body) = if method == "GET" {
            let mut p = format!("{path}?page_size=100");
            if let Some(c) = &cursor {
                p.push_str(&format!("&start_cursor={c}"));
            }
            (p, None)
        } else {
            let mut b = body.clone();
            b["page_size"] = json!(100);
            if let Some(c) = &cursor {
                b["start_cursor"] = json!(c);
            }
            (path.to_owned(), Some(b))
        };
        let value = ok(t, method, &path, body.as_ref())?;
        if let Some(results) = value.get("results").and_then(Value::as_array) {
            out.extend(results.iter().cloned());
        }
        match value.get("next_cursor").and_then(Value::as_str) {
            Some(c) if value.get("has_more").and_then(Value::as_bool) == Some(true) => {
                cursor = Some(c.to_owned());
            }
            _ => return Ok(out),
        }
    }
}

/// リッチテキストの文字。
fn plain(rich: &Value) -> String {
    rich.as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("plain_text").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default()
}

/// 文字をリッチテキストにする（1 つの長さに上限があるので分ける）。
fn rich(text: &str) -> Value {
    let chars: Vec<char> = text.chars().collect();
    let parts: Vec<Value> = chars
        .chunks(TEXT_CHUNK)
        .map(|c| json!({"type": "text", "text": {"content": c.iter().collect::<String>()}}))
        .collect();
    Value::Array(parts)
}

/// 名前が、どれかの言葉と同じか（大文字小文字と空白を無視）。
fn named(name: &str, words: &[&str]) -> bool {
    let n: String = name
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
        .collect::<String>()
        .to_lowercase();
    words.iter().any(|w| {
        let w: String = w
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
            .collect::<String>()
            .to_lowercase();
        n == w
    })
}

const STATUS_NAMES: &[&str] = &["Status", "ステータス", "状態", "進捗状況"];
const DONE_NAMES: &[&str] = &[
    "Done",
    "Completed",
    "Complete",
    "完了",
    "済",
    "済み",
    "Checkbox",
];
const DUE_NAMES: &[&str] = &[
    "Due",
    "Due date",
    "Deadline",
    "期限",
    "期日",
    "締め切り",
    "締切",
    "Date",
    "日付",
    "日時",
];
const START_NAMES: &[&str] = &["Start", "Start date", "開始", "開始日"];
const PEOPLE_NAMES: &[&str] = &["Assignee", "Assignees", "Assign", "Owner", "担当", "担当者"];
const PRIORITY_NAMES: &[&str] = &["Priority", "優先度", "重要度"];
const TAG_NAMES: &[&str] = &[
    "Tags",
    "Tag",
    "タグ",
    "カテゴリ",
    "カテゴリー",
    "Category",
    "Labels",
    "ラベル",
];
const BODY_NAMES: &[&str] = &[
    "Description",
    "説明",
    "Notes",
    "Note",
    "メモ",
    "詳細",
    "内容",
];
const PERCENT_NAMES: &[&str] = &["Progress", "進捗", "進捗率", "Percent"];
const PARENT_NAMES: &[&str] = &[
    "Parent item",
    "Parent",
    "Parent task",
    "親",
    "親タスク",
    "親アイテム",
];

pub(crate) fn has_word(name: &str, words: &[&str]) -> bool {
    let n = name.to_lowercase();
    words.iter().any(|w| n.contains(w))
}

/// ステータスの選択肢の名前が「中止」か。
pub(crate) fn cancelled(name: &str) -> bool {
    has_word(
        name,
        &[
            "cancel",
            "中止",
            "キャンセル",
            "取り下げ",
            "却下",
            "won't",
            "wont",
        ],
    )
}

/// セレクトの選択肢の名前から状態を読む（ステータスの種類でないとき）。
pub(crate) fn status_of_name(name: &str) -> &'static str {
    if cancelled(name) {
        "CANCELLED"
    } else if has_word(
        name,
        &[
            "done", "complete", "closed", "完了", "済", "終了", "resolved",
        ],
    ) {
        "COMPLETED"
    } else if has_word(
        name,
        &[
            "progress",
            "doing",
            "進行",
            "対応中",
            "作業中",
            "review",
            "レビュー",
            "wip",
        ],
    ) {
        "IN-PROCESS"
    } else {
        "NEEDS-ACTION"
    }
}

/// 優先度の選択肢の名前から、1（高）・5（中）・9（低）。分からなければ 0。
pub(crate) fn priority_of_name(name: &str) -> u8 {
    if has_word(
        name,
        &["urgent", "highest", "critical", "緊急", "最高", "至急"],
    ) {
        1
    } else if has_word(name, &["high", "高", "p1", "重要"]) {
        2
    } else if has_word(name, &["medium", "normal", "mid", "中", "普通", "p2"]) {
        5
    } else if has_word(name, &["low", "低", "p3", "p4", "lowest"]) {
        9
    } else {
        0
    }
}

/// 優先度の数（0〜9）を、選択肢の近いものの印にする。
/// アプリの優先度は高・中・低・なしの 4 つ（高は 1〜4）なので、最高（緊急）と高は同じに数える。
pub(crate) fn priority_band(p: u8) -> u8 {
    match p {
        0 => 0,
        1..=4 => 2,
        5 => 5,
        _ => 9,
    }
}

#[derive(Debug, Clone)]
enum StatusProp {
    /// ステータス。グループ（未着手・進行中・完了）ごとの選択肢の名前。
    Status {
        name: String,
        groups: [Vec<String>; 3],
    },
    Select {
        name: String,
        options: Vec<String>,
    },
    Checkbox(String),
}

/// データベースのプロパティのうち、同期に使うもの。
#[derive(Debug, Clone, Default)]
struct Schema {
    title: String,
    status: Option<StatusProp>,
    start: Option<String>,
    due: Option<String>,
    people: Option<String>,
    priority: Option<(String, Vec<String>)>,
    tags: Option<String>,
    body: Option<String>,
    /// 名前と、パーセントの形（0〜1）か。
    percent: Option<(String, bool)>,
    parent: Option<String>,
}

impl Schema {
    fn read(db: &Value) -> Result<Schema, String> {
        let id = db.get("id").and_then(Value::as_str).unwrap_or_default();
        let props = db
            .get("properties")
            .and_then(Value::as_object)
            .ok_or("Notion のデータベースのプロパティを読めませんでした")?;
        // 名前の順にして、どの PC でも同じものを選ぶ
        let mut list: Vec<(&String, &Value)> = props.iter().collect();
        list.sort_by(|a, b| a.0.cmp(b.0));
        let of = |kind: &str| -> Vec<(&String, &Value)> {
            list.iter()
                .filter(|(_, p)| p.get("type").and_then(Value::as_str) == Some(kind))
                .copied()
                .collect()
        };
        let pick = |kind: &str, words: &[&str], any: bool| -> Option<String> {
            let all = of(kind);
            all.iter()
                .find(|(n, _)| named(n, words))
                .or(if any && all.len() == 1 {
                    all.first()
                } else {
                    None
                })
                .map(|(n, _)| (*n).clone())
        };
        let title = of("title")
            .first()
            .map(|(n, _)| (*n).clone())
            .ok_or("Notion のデータベースにタイトルのプロパティがありません")?;
        let status = if let Some((n, p)) = of("status")
            .into_iter()
            .find(|(n, _)| named(n, STATUS_NAMES))
            .or_else(|| of("status").into_iter().next())
        {
            let options: HashMap<String, String> = p["status"]["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|o| {
                    Some((o["id"].as_str()?.to_owned(), o["name"].as_str()?.to_owned()))
                })
                .collect();
            let mut groups: [Vec<String>; 3] = Default::default();
            for (i, g) in p["status"]["groups"]
                .as_array()
                .into_iter()
                .flatten()
                .take(3)
                .enumerate()
            {
                groups[i] = g["option_ids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|id| options.get(id.as_str()?).cloned())
                    .collect();
            }
            Some(StatusProp::Status {
                name: n.clone(),
                groups,
            })
        } else if let Some(n) = pick("checkbox", DONE_NAMES, true) {
            Some(StatusProp::Checkbox(n))
        } else {
            pick("select", STATUS_NAMES, false).map(|n| StatusProp::Select {
                options: options_of(&props[&n], "select"),
                name: n,
            })
        };
        let start = pick("date", START_NAMES, false);
        let dates = of("date");
        let other: Vec<&(&String, &Value)> = dates
            .iter()
            .filter(|(n, _)| start.as_deref() != Some(n.as_str()))
            .collect();
        let due = other
            .iter()
            .find(|(n, _)| named(n, DUE_NAMES))
            .or_else(|| (other.len() == 1).then(|| &other[0]))
            .map(|(n, _)| (*n).clone());
        let priority = pick("select", PRIORITY_NAMES, false).map(|n| {
            let options = options_of(&props[&n], "select");
            (n, options)
        });
        let percent = pick("number", PERCENT_NAMES, false).map(|n| {
            let pct = props[&n]["number"]["format"].as_str() == Some("percent");
            (n, pct)
        });
        let parent = of("relation")
            .into_iter()
            .find(|(n, p)| {
                named(n, PARENT_NAMES)
                    && p["relation"]["database_id"]
                        .as_str()
                        .is_some_and(|d| same_id(d, id))
            })
            .map(|(n, _)| n.clone());
        Ok(Schema {
            title,
            status,
            start,
            due,
            people: pick("people", PEOPLE_NAMES, true),
            priority,
            tags: pick("multi_select", TAG_NAMES, true),
            body: pick("rich_text", BODY_NAMES, false),
            percent,
            parent,
        })
    }

    fn held(&self) -> Held {
        Held {
            summary: true,
            body: self.body.is_some(),
            url: true,
            status: self.status.is_some(),
            priority: self.priority.is_some(),
            percent: self.percent.is_some(),
            start: self.start.is_some(),
            due: self.due.is_some(),
            categories: self.tags.is_some(),
            parent: self.parent.is_some(),
            attendees: self.people.is_some(),
            estimate: false,
        }
    }
}

fn options_of(prop: &Value, kind: &str) -> Vec<String> {
    prop[kind]["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o["name"].as_str().map(str::to_owned))
        .collect()
}

/// ハイフンのあるなしを無視して、同じ ID か。
fn same_id(a: &str, b: &str) -> bool {
    let clean = |s: &str| s.replace('-', "").to_ascii_lowercase();
    clean(a) == clean(b)
}

/// Notion の日付（`2024-05-01` か `2024-05-01T10:00:00.000+09:00`）を、
/// `YYYY-MM-DD` か `YYYY-MM-DD HH:MM`（`zone` の時刻）にする。
fn read_date(v: &str, zone: &TimeZone) -> Option<String> {
    let v = v.trim();
    if v.len() == 10 {
        return Some(v.to_owned());
    }
    if let Ok(t) = v.parse::<Timestamp>() {
        return Some(
            t.to_zoned_datetime(zone.clone())
                .strftime("%Y-%m-%d %H:%M")
                .to_string(),
        );
    }
    // 時刻帯のない時刻
    let dt = DateTime::strptime("%Y-%m-%dT%H:%M", v.get(..16)?).ok()?;
    Some(dt.strftime("%Y-%m-%d %H:%M").to_string())
}

/// `YYYY-MM-DD` か `YYYY-MM-DD HH:MM` を、Notion の日付にする。
fn write_date(v: &str, zone: &TimeZone) -> Option<String> {
    match v.split_once(' ') {
        None => Some(v.to_owned()),
        Some(_) => {
            let dt = DateTime::strptime("%Y-%m-%d %H:%M", v).ok()?;
            let z = dt.to_zoned_datetime(zone.clone()).ok()?;
            Some(z.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string())
        }
    }
}

/// 担当者の URI。メールアドレスが分かれば `mailto:`、分からなければ Notion のユーザーの ID。
fn user_uri(user: &Value) -> Option<(String, String)> {
    let id = user.get("id").and_then(Value::as_str)?;
    let name = user
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let uri = match user["person"]["email"].as_str() {
        Some(e) if !e.is_empty() => format!("mailto:{}", e.to_lowercase()),
        _ => format!("urn:notion:user:{id}"),
    };
    Some((uri, name))
}

/// Notion のデータベースとの同期。
pub struct Notion<T> {
    t: T,
    zone: TimeZone,
    schemas: HashMap<String, Schema>,
    /// メールアドレスから、Notion のユーザーの ID。担当者を送るときに初めて読む。
    users: Option<HashMap<String, String>>,
}

impl<T: Transport> Notion<T> {
    pub fn new(t: T, zone: TimeZone) -> Self {
        Notion {
            t,
            zone,
            schemas: HashMap::new(),
            users: None,
        }
    }

    pub fn transport(&mut self) -> &mut T {
        &mut self.t
    }

    fn schema(&mut self, collection: &str) -> Result<Schema, String> {
        if let Some(s) = self.schemas.get(collection) {
            return Ok(s.clone());
        }
        let db = ok(&mut self.t, "GET", &format!("databases/{collection}"), None)?;
        let schema = Schema::read(&db)?;
        self.schemas.insert(collection.to_owned(), schema.clone());
        Ok(schema)
    }

    /// ページを、タスクにする。
    fn remote(&self, schema: &Schema, page: &Value) -> Option<Remote> {
        let id = page.get("id").and_then(Value::as_str)?.to_owned();
        let props = page.get("properties").cloned().unwrap_or(Value::Null);
        let prop = |name: &Option<String>| -> Option<&Value> { name.as_ref().map(|n| &props[n]) };
        let mut f = Fields::empty();
        f.summary = plain(&props[&schema.title]["title"]);
        f.url = page.get("url").and_then(Value::as_str).map(str::to_owned);
        if let Some(v) = prop(&schema.body) {
            f.body = plain(&v["rich_text"])
                .replace("\r\n", "\n")
                .trim_end()
                .to_owned();
        }
        f.status = match &schema.status {
            Some(StatusProp::Status { name, groups }) => {
                let option = props[name]["status"]["name"].as_str().unwrap_or("");
                let group = groups.iter().position(|g| g.iter().any(|o| o == option));
                match group {
                    Some(2) if cancelled(option) => "CANCELLED",
                    Some(2) => "COMPLETED",
                    Some(1) => "IN-PROCESS",
                    Some(_) => "NEEDS-ACTION",
                    None if option.is_empty() => "NEEDS-ACTION",
                    None => status_of_name(option),
                }
            }
            Some(StatusProp::Select { name, .. }) => {
                status_of_name(props[name]["select"]["name"].as_str().unwrap_or(""))
            }
            Some(StatusProp::Checkbox(name)) if props[name]["checkbox"].as_bool() == Some(true) => {
                "COMPLETED"
            }
            Some(StatusProp::Checkbox(_)) | None => "NEEDS-ACTION",
        }
        .to_owned();
        if let Some((name, _)) = &schema.priority {
            f.priority = props[name]["select"]["name"]
                .as_str()
                .map(priority_of_name)
                .unwrap_or(0);
        }
        if let Some((name, pct)) = &schema.percent {
            if let Some(n) = props[name]["number"].as_f64() {
                let n = if *pct { n * 100.0 } else { n };
                f.percent = n.round().clamp(0.0, 100.0) as u8;
            }
        }
        if let Some(v) = prop(&schema.start) {
            f.start = v["date"]["start"]
                .as_str()
                .and_then(|d| read_date(d, &self.zone));
        }
        if let Some(v) = prop(&schema.due) {
            f.due = v["date"]["start"]
                .as_str()
                .and_then(|d| read_date(d, &self.zone));
        }
        if let Some(v) = prop(&schema.tags) {
            f.categories = v["multi_select"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|o| o["name"].as_str().map(str::to_owned))
                .collect();
        }
        if let Some(v) = prop(&schema.parent) {
            f.parent = v["relation"]
                .as_array()
                .and_then(|r| r.first())
                .and_then(|r| r["id"].as_str())
                .map(str::to_owned);
        }
        if let Some(v) = prop(&schema.people) {
            f.attendees = v["people"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(user_uri)
                .map(|(uri, name)| Attendee {
                    uri,
                    name,
                    role: "R".into(),
                    done: false,
                })
                .collect();
        }
        f.settle();
        let edited = page
            .get("last_edited_time")
            .and_then(Value::as_str)
            .unwrap_or("");
        let etag = format!("{edited}-{}", digest(&props.to_string()));
        Some(Remote {
            id,
            etag,
            fields: f,
        })
    }

    /// Notion のユーザーを読む（メールアドレスから ID）。読んだら、この同期の間は読み直さない。
    fn load_users(&mut self) -> Result<(), String> {
        if self.users.is_none() {
            let all = paged(&mut self.t, "GET", "users", Value::Null)?;
            self.users = Some(
                all.iter()
                    .filter_map(|u| {
                        let e = u["person"]["email"].as_str()?;
                        Some((e.to_lowercase(), u["id"].as_str()?.to_owned()))
                    })
                    .collect(),
            );
        }
        Ok(())
    }

    /// 担当者の URI を、Notion のユーザーの ID にする。Notion にいない人は送らない。
    fn user_ids(&mut self, attendees: &[Attendee]) -> Result<Vec<String>, String> {
        self.load_users()?;
        Ok(attendees.iter().filter_map(|a| self.user_id(a)).collect())
    }

    fn user_id(&self, a: &Attendee) -> Option<String> {
        if let Some(id) = a.uri.strip_prefix("urn:notion:user:") {
            return Some(id.to_owned());
        }
        let email = a.uri.strip_prefix("mailto:")?.to_lowercase();
        self.users.as_ref()?.get(&email).cloned()
    }

    /// `old` から `new` で変わった項目のプロパティ。`old` が `None` なら、値のあるもの全部。
    fn properties(
        &mut self,
        schema: &Schema,
        old: Option<&Fields>,
        new: &Fields,
    ) -> Result<Map<String, Value>, WriteError> {
        let mut out = Map::new();
        let changed = |pick: fn(&Fields) -> String| match old {
            Some(o) => pick(o) != pick(new),
            None => true,
        };
        if changed(|f| f.summary.clone()) {
            out.insert(schema.title.clone(), json!({"title": rich(&new.summary)}));
        }
        if let Some(name) = &schema.body {
            if changed(|f| f.body.clone()) {
                out.insert(name.clone(), json!({"rich_text": rich(&new.body)}));
            }
        }
        if let Some(status) = &schema.status {
            if changed(|f| f.status.clone()) {
                let value = match status {
                    StatusProp::Checkbox(name) => {
                        Some((name, json!({"checkbox": new.status == "COMPLETED"})))
                    }
                    StatusProp::Status { name, groups } => {
                        let option = match new.status.as_str() {
                            "IN-PROCESS" => groups[1].first(),
                            "COMPLETED" => groups[2]
                                .iter()
                                .find(|o| !cancelled(o))
                                .or(groups[2].first()),
                            "CANCELLED" => groups[2]
                                .iter()
                                .find(|o| cancelled(o))
                                .or(groups[2].first()),
                            _ => groups[0].first(),
                        };
                        option.map(|o| (name, json!({"status": {"name": o}})))
                    }
                    StatusProp::Select { name, options } => options
                        .iter()
                        .find(|o| status_of_name(o) == new.status)
                        .map(|o| (name, json!({"select": {"name": o}}))),
                };
                match value {
                    Some((name, v)) => {
                        out.insert(name.clone(), v);
                    }
                    None => {
                        return Err(WriteError::Other(format!(
                            "Notion のデータベースに、状態「{}」に当たる選択肢がありません",
                            status_label(&new.status)
                        )))
                    }
                }
            }
        }
        if let Some((name, options)) = &schema.priority {
            if changed(|f| priority_band(f.priority).to_string()) {
                if new.priority == 0 {
                    out.insert(name.clone(), json!({"select": null}));
                } else {
                    let band = priority_band(new.priority);
                    // 高は「高」「High」を先に選び、なければ「緊急」など
                    let option = options
                        .iter()
                        .find(|o| priority_of_name(o) == band)
                        .or_else(|| {
                            options
                                .iter()
                                .find(|o| priority_band(priority_of_name(o)) == band)
                        })
                        .ok_or_else(|| {
                            WriteError::Other(
                                "Notion のデータベースに、この優先度に当たる選択肢がありません"
                                    .into(),
                            )
                        })?;
                    out.insert(name.clone(), json!({"select": {"name": option}}));
                }
            }
        }
        if let Some((name, pct)) = &schema.percent {
            if changed(|f| f.percent.to_string()) {
                let v = if *pct {
                    json!(f64::from(new.percent) / 100.0)
                } else {
                    json!(new.percent)
                };
                out.insert(name.clone(), json!({"number": v}));
            }
        }
        for (prop, pick) in [
            (
                &schema.start,
                (|f: &Fields| f.start.clone()) as fn(&Fields) -> Option<String>,
            ),
            (&schema.due, |f: &Fields| f.due.clone()),
        ] {
            let Some(name) = prop else { continue };
            if old.is_some_and(|o| pick(o) == pick(new)) || (old.is_none() && pick(new).is_none()) {
                continue;
            }
            let value = match pick(new) {
                Some(d) => {
                    let start = write_date(&d, &self.zone).ok_or_else(|| {
                        WriteError::Other(format!("日付 {d} を Notion の形にできませんでした"))
                    })?;
                    json!({"date": {"start": start}})
                }
                None => json!({"date": null}),
            };
            out.insert(name.clone(), value);
        }
        if let Some(name) = &schema.tags {
            if changed(|f| f.categories.join("\u{1f}")) {
                let tags: Vec<Value> = new
                    .categories
                    .iter()
                    .map(|c| json!({"name": c.replace(',', " ")}))
                    .collect();
                out.insert(name.clone(), json!({"multi_select": tags}));
            }
        }
        if let Some(name) = &schema.parent {
            if changed(|f| f.parent.clone().unwrap_or_default()) {
                // まだ Notion にない親（このアプリで作ったばかり）は、次の同期でつなぐ
                let rel: Vec<Value> = new
                    .parent
                    .iter()
                    .filter(|p| p.replace('-', "").len() == 32)
                    .map(|p| json!({"id": p}))
                    .collect();
                if !(rel.is_empty() && new.parent.is_some()) {
                    out.insert(name.clone(), json!({"relation": rel}));
                }
            }
        }
        if let Some(name) = &schema.people {
            let uris = |f: &Fields| -> String {
                f.attendees
                    .iter()
                    .map(|a| a.uri.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            if old.is_none_or(|o| uris(o) != uris(new))
                && !(old.is_none() && new.attendees.is_empty())
            {
                let ids = self.user_ids(&new.attendees).map_err(WriteError::Other)?;
                let people: Vec<Value> = ids
                    .iter()
                    .map(|id| json!({"object": "user", "id": id}))
                    .collect();
                out.insert(name.clone(), json!({"people": people}));
            }
        }
        Ok(out)
    }

    fn page(&mut self, id: &str) -> Result<Option<Value>, String> {
        let (status, page) = self.t.call("GET", &format!("pages/{id}"), None)?;
        if status == 404 {
            return Ok(None);
        }
        if !(200..300).contains(&status) {
            return Err(message(status, &page));
        }
        let gone =
            page["archived"].as_bool() == Some(true) || page["in_trash"].as_bool() == Some(true);
        Ok((!gone).then_some(page))
    }
}

pub(crate) fn status_label(status: &str) -> &'static str {
    match status {
        "IN-PROCESS" => "進行中",
        "COMPLETED" => "完了",
        "CANCELLED" => "中止",
        _ => "未着手",
    }
}

impl<T: Transport> Service for Notion<T> {
    fn list(&mut self, collection: &str) -> Result<Vec<Remote>, String> {
        // データベースの形は、同期のたびに読み直す（プロパティを足したときなど）
        self.schemas.remove(collection);
        let schema = self.schema(collection)?;
        // Notion にいない担当者を見分けるのに使う
        if schema.people.is_some() {
            self.users = None;
            self.load_users()?;
        }
        let pages = paged(
            &mut self.t,
            "POST",
            &format!("databases/{collection}/query"),
            json!({}),
        )?;
        Ok(pages
            .iter()
            .filter_map(|p| self.remote(&schema, p))
            .collect())
    }

    fn get(&mut self, collection: &str, id: &str) -> Result<Option<Remote>, String> {
        let schema = self.schema(collection)?;
        Ok(self.page(id)?.and_then(|p| self.remote(&schema, &p)))
    }

    fn create(&mut self, collection: &str, fields: &Fields) -> Result<Remote, WriteError> {
        let schema = self.schema(collection).map_err(WriteError::Other)?;
        let props = self.properties(&schema, None, fields)?;
        let body = json!({"parent": {"database_id": collection}, "properties": props});
        let (status, page) = self
            .t
            .call("POST", "pages", Some(&body))
            .map_err(WriteError::Other)?;
        if !(200..300).contains(&status) {
            return Err(write_error(status, &page));
        }
        self.remote(&schema, &page)
            .ok_or_else(|| WriteError::Other("Notion で作ったページを読めませんでした".into()))
    }

    fn update(
        &mut self,
        collection: &str,
        id: &str,
        etag: &str,
        fields: &Fields,
    ) -> Result<Remote, WriteError> {
        let schema = self.schema(collection).map_err(WriteError::Other)?;
        let page = self
            .page(id)
            .map_err(WriteError::Other)?
            .ok_or(WriteError::Gone)?;
        let current = self
            .remote(&schema, &page)
            .ok_or_else(|| WriteError::Other("Notion のページを読めませんでした".into()))?;
        if current.etag != etag {
            return Err(WriteError::Conflict);
        }
        let props = self.properties(&schema, Some(&current.fields), fields)?;
        if props.is_empty() {
            return Ok(current);
        }
        let body = json!({"properties": props});
        let (status, page) = self
            .t
            .call("PATCH", &format!("pages/{id}"), Some(&body))
            .map_err(WriteError::Other)?;
        if !(200..300).contains(&status) {
            return Err(write_error(status, &page));
        }
        self.remote(&schema, &page)
            .ok_or_else(|| WriteError::Other("Notion で書いたページを読めませんでした".into()))
    }

    fn delete(&mut self, _collection: &str, id: &str) -> Result<(), WriteError> {
        let (status, page) = self
            .t
            .call(
                "PATCH",
                &format!("pages/{id}"),
                Some(&json!({"archived": true})),
            )
            .map_err(WriteError::Other)?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(write_error(status, &page))
        }
    }

    fn held(&self, collection: &str) -> Held {
        self.schemas
            .get(collection)
            .map(Schema::held)
            .unwrap_or_default()
    }

    fn holds_attendee(&self, attendee: &Attendee) -> bool {
        self.user_id(attendee).is_some()
    }
}

/// トークンで Notion につなぐ。時刻はこの PC の時刻帯で読み書きする。
pub fn connect(token: &str) -> crate::bridge::Bridge<Notion<Api>> {
    let zone = TimeZone::system();
    crate::bridge::Bridge::new(Notion::new(api(token), zone.clone()), zone)
}

/// トークンで Notion を調べ、インテグレーションにつないだデータベースを並べる。
pub fn discover<T: Transport>(t: &mut T) -> Result<Discovery, String> {
    let me = ok(t, "GET", "users/me", None)?;
    let workspace = me["bot"]["workspace_name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .or(me["name"].as_str())
        .unwrap_or("Notion")
        .to_owned();
    let found = paged(
        t,
        "POST",
        "search",
        json!({"filter": {"property": "object", "value": "database"}}),
    )?;
    let mut calendars: Vec<Found> = found
        .iter()
        .filter(|d| d["archived"].as_bool() != Some(true) && d["in_trash"].as_bool() != Some(true))
        .filter_map(|d| {
            let id = d["id"].as_str()?;
            let name = plain(&d["title"]);
            Some(Found {
                href: format!("{id}/"),
                name: if name.trim().is_empty() {
                    "（名前のないデータベース）".into()
                } else {
                    name
                },
                read_only: false,
            })
        })
        .collect();
    calendars.sort_by(|a, b| a.name.cmp(&b.name).then(a.href.cmp(&b.href)));
    Ok(Discovery {
        base: BASE.into(),
        addresses: Vec::new(),
        calendars,
        user: Some(workspace),
    })
}

#[cfg(test)]
mod tests;
