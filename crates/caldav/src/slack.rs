//! Slack リストとの同期（[`Service`]）。
//!
//! Slack の Lists API を Slack CLI（`slack-cli api`）で呼ぶ。トークンは CLI が環境変数から読み、
//! このアプリは持たない。リスト 1 つを、ワークスペース 1 つにつなぐ。項目 1 つが 1 つのタスク。
//! アカウントの URL は `https://slack.com/api/?lists=F…,F…`（同期するリストの ID）。
//!
//! 列は種類と名前で使い分ける。
//!
//! - 名前の列（いちばん左の列）がタスクの名前、ほかの文字の列（説明・メモなど）が説明
//! - 完了のチェック（ToDo の列）と、「ステータス」「状態」の選択肢の列が状態
//! - 「優先度」の選択肢の列が優先度、「タグ」「カテゴリ」の選択肢の列がラベル
//! - 担当（ToDo の列か、人の列）、期限（ToDo の列か、日付の列）、「開始」の日付の列
//!
//! リストにない列の項目、選択肢にないラベル、Slack にいない担当者は、アプリだけに残る。

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::{json, Map, Value};

use crate::bridge::{day, digest, keep_finer, Bridge, Held, Remote, Service};
use crate::http::{Discovery, Found};
use crate::notion::{has_word, priority_band, priority_of_name, status_label, status_of_name};
use crate::{Attendee, Fields, WriteError};

/// アカウントの URL の前の部分。
pub const BASE: &str = "https://slack.com/api/";
/// 担当者の URI の前に付ける印（メールアドレスが分からない人）。
const USER: &str = "urn:slack:user:";
/// 一覧を 1 回に読む数。
const PAGE: &str = "1000";

/// Slack CLI の `api` を呼ぶもの。`args` の値は文字のまま（配列は JSON の文字）渡す。
/// 答え（標準出力）を返す。
pub trait Cli {
    fn call(&mut self, method: &str, args: &[(&str, String)]) -> Result<String, String>;
}

impl Cli for Box<dyn Cli + Send> {
    fn call(&mut self, method: &str, args: &[(&str, String)]) -> Result<String, String> {
        (**self).call(method, args)
    }
}

/// アプリが Slack CLI を呼ぶ方法を入れる所。
static CLI: OnceLock<fn() -> Box<dyn Cli + Send>> = OnceLock::new();

/// Slack CLI を呼ぶ方法を入れる。アプリの起動で 1 回。
pub fn install(make: fn() -> Box<dyn Cli + Send>) {
    // 2 回目は同じものなので、入れ直さなくてよい
    let _ = CLI.set(make);
}

/// 入れていないときの代わり。どの呼び出しも失敗にする。
struct Missing;

impl Cli for Missing {
    fn call(&mut self, _: &str, _: &[(&str, String)]) -> Result<String, String> {
        Err("Slack CLI を呼べません".into())
    }
}

fn cli() -> Box<dyn Cli + Send> {
    match CLI.get() {
        Some(make) => make(),
        None => Box::new(Missing),
    }
}

/// アカウントの URL が Slack か。
pub fn is_slack(url: &str) -> bool {
    url.starts_with(BASE)
}

/// 同期するリストの ID から、アカウントの URL。
pub fn account_url(lists: &[String]) -> String {
    format!("{BASE}?lists={}", lists.join(","))
}

/// アカウントの URL の、同期するリストの ID。
pub fn lists_of(url: &str) -> Vec<String> {
    url.split_once("?lists=")
        .map(|(_, l)| {
            l.split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn is_list_id(s: &str) -> bool {
    s.len() >= 9
        && s.starts_with('F')
        && s.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// 入れたリストの URL（`https://<ワークスペース>.slack.com/lists/<チーム>/<リスト>`）か ID から、
/// リストの ID。空白・カンマ・改行で区切れば、いくつでも。
pub fn list_ids(input: &str) -> Result<Vec<String>, String> {
    let mut ids: Vec<String> = Vec::new();
    let mut wrong = Vec::new();
    for part in input
        .split(|c: char| c.is_whitespace() || c == ',' || c == '、')
        .filter(|p| !p.is_empty())
    {
        let id = if is_list_id(part) {
            Some(part.to_owned())
        } else {
            part.split_once("://")
                .filter(|(_, rest)| {
                    rest.split('/')
                        .next()
                        .is_some_and(|h| h.ends_with(".slack.com"))
                })
                .and_then(|(_, rest)| {
                    let mut parts = rest.split(['/', '?', '#']).skip(1);
                    (parts.next()? == "lists").then_some(())?;
                    parts.next()?;
                    parts.next().filter(|id| is_list_id(id)).map(str::to_owned)
                })
        };
        match id {
            Some(id) if !ids.contains(&id) => ids.push(id),
            Some(_) => {}
            None => wrong.push(part.to_owned()),
        }
    }
    if !wrong.is_empty() {
        return Err(format!(
            "Slack リストの URL ではありません: {}",
            wrong.join("・")
        ));
    }
    if ids.is_empty() {
        return Err("Slack リストの URL を入れてください".into());
    }
    Ok(ids)
}

/// Slack が断った呼び出し。
struct Refused {
    code: String,
    text: String,
}

impl From<Refused> for String {
    fn from(r: Refused) -> String {
        r.text
    }
}

impl From<Refused> for WriteError {
    fn from(r: Refused) -> WriteError {
        match r.code.as_str() {
            "record_not_found" | "row_not_found" | "record_deleted" => WriteError::Gone,
            // リストやその列が書けない。トークンの権限が足りないときは、直せば書けるので失敗にする
            "permission_denied" | "restricted_action" | "uneditable_column" => {
                WriteError::Forbidden(r.code)
            }
            _ => WriteError::Other(r.text),
        }
    }
}

/// Slack の断りの理由を、出す文にする。
fn message(code: &str, needed: &str) -> String {
    match code {
        "not_authed" | "invalid_auth" | "token_revoked" | "token_expired" | "account_inactive" => {
            format!("Slack CLI のトークンが使えません（{code}）")
        }
        "missing_scope" => {
            format!("Slack CLI のトークンに {needed} の権限がありません（missing_scope）")
        }
        "list_not_found" => "Slack リストが見つかりません（list_not_found）".into(),
        "ratelimited" => "Slack への呼び出しが多すぎました。少し待ってから同期してください".into(),
        _ => format!("Slack が断りました（{code}）"),
    }
}

/// 呼んで、答えの JSON を読む。`ok` が `true` でなければ、断った理由を返す。
fn call<C: Cli>(cli: &mut C, method: &str, args: &[(&str, String)]) -> Result<Value, Refused> {
    let fail = |text: String| Refused {
        code: String::new(),
        text,
    };
    let out = cli.call(method, args).map_err(fail)?;
    // シェルの設定が何か書いていても、`{` から `}` までを読む
    let json = match (out.find('{'), out.rfind('}')) {
        (Some(s), Some(e)) if s < e => &out[s..=e],
        _ => return Err(fail("Slack CLI の答えを読めませんでした".into())),
    };
    let v: Value = serde_json::from_str(json)
        .map_err(|_| fail("Slack CLI の答えを読めませんでした".into()))?;
    if v["ok"].as_bool() == Some(true) {
        return Ok(v);
    }
    let code = v["error"].as_str().unwrap_or("理由なし").to_owned();
    let needed = if method.starts_with("users.") {
        "users:read"
    } else if matches!(
        method,
        "slackLists.items.create" | "slackLists.items.update" | "slackLists.items.delete"
    ) {
        "lists:write"
    } else {
        "lists:read"
    };
    Err(Refused {
        text: message(&code, needed),
        code,
    })
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or("").to_owned()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// リッチテキストの文字。段落ごとに改行で区切る。
fn plain(rich: &Value) -> String {
    fn walk(v: &Value, out: &mut String) {
        match v {
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => {
                let kind = o.get("type").and_then(Value::as_str).unwrap_or("");
                match kind {
                    "text" => out.push_str(o.get("text").and_then(Value::as_str).unwrap_or("")),
                    "link" => out.push_str(
                        o.get("text")
                            .and_then(Value::as_str)
                            .or(o.get("url").and_then(Value::as_str))
                            .unwrap_or(""),
                    ),
                    _ => {
                        let start = out.len();
                        if let Some(e) = o.get("elements") {
                            walk(e, out);
                        }
                        let block = matches!(
                            kind,
                            "rich_text_section" | "rich_text_preformatted" | "rich_text_quote"
                        );
                        if block && out.len() > start {
                            out.push('\n');
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = String::new();
    walk(rich, &mut out);
    out.trim_end_matches('\n').to_owned()
}

/// 文字を、Slack リストに送るリッチテキストにする。
fn rich(text: &str) -> Value {
    let elements = if text.is_empty() {
        json!([])
    } else {
        json!([{"type": "text", "text": text}])
    };
    json!([{"type": "rich_text", "elements": [{"type": "rich_text_section", "elements": elements}]}])
}

/// 選択肢。`value` を送り、`label` を出す。
#[derive(Debug, Clone)]
struct Choice {
    value: String,
    label: String,
}

/// リストの列。
#[derive(Debug, Clone)]
struct Column {
    id: String,
    key: String,
    kind: String,
    name: String,
    primary: bool,
    choices: Vec<Choice>,
}

impl Column {
    fn named(&self, words: &[&str]) -> bool {
        has_word(&self.name, words)
    }

    fn is(&self, kinds: &[&str]) -> bool {
        kinds.contains(&self.kind.as_str()) || kinds.contains(&self.key.as_str())
    }

    fn label(&self, value: &str) -> String {
        self.choices
            .iter()
            .find(|c| c.value == value)
            .map_or_else(|| value.to_owned(), |c| c.label.clone())
    }
}

const TEXT: &[&str] = &["text", "rich_text"];
const SELECT: &[&str] = &["select", "multi_select"];
const DONE: &[&str] = &["todo_completed", "completed"];
const PEOPLE: &[&str] = &["todo_assignee", "assignee"];
const DUE: &[&str] = &["todo_due_date", "due_date"];
const START_NAMES: &[&str] = &["start", "開始"];
const STATUS_NAMES: &[&str] = &["status", "状態", "ステータス", "進捗"];
const PRIORITY_NAMES: &[&str] = &["priority", "優先"];
const TAG_NAMES: &[&str] = &["tag", "タグ", "カテゴリ", "category", "label", "ラベル"];
const BODY_NAMES: &[&str] = &["description", "note", "説明", "メモ", "詳細", "内容"];

/// リストの形。どの列を何に使うか。
#[derive(Debug, Clone, Default)]
struct Schema {
    name: String,
    /// リストの URL（項目の URL の元）。
    permalink: Option<String>,
    title: Option<Column>,
    body: Option<Column>,
    done: Option<Column>,
    status: Option<Column>,
    priority: Option<Column>,
    people: Option<Column>,
    due: Option<Column>,
    start: Option<Column>,
    tags: Option<Column>,
}

impl Schema {
    fn of(columns: Vec<Column>) -> Schema {
        let find = |f: &dyn Fn(&Column) -> bool| columns.iter().find(|c| f(c)).cloned();
        let title = find(&|c| c.primary);
        let not_title = |c: &Column| !c.primary;
        let body = find(&|c| not_title(c) && c.is(TEXT) && c.named(BODY_NAMES))
            .or_else(|| find(&|c| not_title(c) && c.is(TEXT)));
        let done = find(&|c| c.is(DONE)).or_else(|| {
            find(&|c| c.is(&["checkbox"]) && c.named(&["done", "complete", "完了", "済"]))
        });
        let people = find(&|c| c.is(PEOPLE))
            .or_else(|| find(&|c| c.is(&["user"]) && c.named(&["assign", "owner", "担当"])))
            .or_else(|| find(&|c| c.is(&["user"])));
        let start = find(&|c| c.is(&["date"]) && c.named(START_NAMES));
        let due =
            find(&|c| c.is(DUE)).or_else(|| find(&|c| c.is(&["date"]) && !c.named(START_NAMES)));
        let status = find(&|c| c.is(SELECT) && c.named(STATUS_NAMES));
        let priority = find(&|c| c.is(SELECT) && c.named(PRIORITY_NAMES));
        let tags = find(&|c| c.is(SELECT) && c.named(TAG_NAMES));
        Schema {
            title,
            body,
            done,
            status,
            priority,
            people,
            due,
            start,
            tags,
            ..Default::default()
        }
    }

    /// 状態をそのまま持てるか（チェックだけなら未着手と完了だけ）。
    fn holds_status(&self, status: &str) -> bool {
        match &self.status {
            Some(col) => col
                .choices
                .iter()
                .any(|c| status_of_name(&c.label) == status),
            None => matches!(status, "NEEDS-ACTION" | "COMPLETED"),
        }
    }
}

/// 列の一覧を読む。
fn columns(schema: &Value) -> Vec<Column> {
    schema
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            Some(Column {
                id: c["id"].as_str()?.to_owned(),
                key: text(c, "key"),
                kind: text(c, "type"),
                name: text(c, "name"),
                primary: c["is_primary_column"].as_bool().unwrap_or(false),
                choices: c["options"]["choices"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|o| {
                        let value = o["value"].as_str()?.to_owned();
                        let label = o["label"].as_str().unwrap_or(&value).to_owned();
                        Some(Choice { value, label })
                    })
                    .collect(),
            })
        })
        .collect()
}

/// リストの情報（`list`）の中の、列の並び。
fn schema_in(list: &Value) -> Option<&Value> {
    [
        list.pointer("/list_metadata/schema"),
        list.pointer("/schema"),
    ]
    .into_iter()
    .flatten()
    .find(|s| s.is_array())
}

/// 自分（`auth.test` の答え）。
#[derive(Debug, Clone)]
struct Me {
    user_id: String,
    user: String,
    team_id: String,
    /// ワークスペースの URL（`https://example.slack.com/`）
    url: String,
}

/// Slack の人。
#[derive(Debug, Clone)]
struct Person {
    uri: String,
    name: String,
}

/// Slack リストとの同期。
pub struct Slack<C> {
    cli: C,
    me: Option<Me>,
    schemas: HashMap<String, Schema>,
    /// ユーザー ID から、その人。
    people: HashMap<String, Person>,
}

impl<C: Cli> Slack<C> {
    pub fn new(cli: C) -> Self {
        Slack {
            cli,
            me: None,
            schemas: HashMap::new(),
            people: HashMap::new(),
        }
    }

    pub fn cli(&mut self) -> &mut C {
        &mut self.cli
    }

    fn me(&mut self) -> Result<Me, String> {
        if let Some(me) = &self.me {
            return Ok(me.clone());
        }
        let v = call(&mut self.cli, "auth.test", &[])?;
        let me = Me {
            user_id: text(&v, "user_id"),
            user: text(&v, "user"),
            team_id: text(&v, "team_id"),
            url: text(&v, "url"),
        };
        if me.user_id.is_empty() {
            return Err("Slack のユーザーを読めませんでした".into());
        }
        self.me = Some(me.clone());
        Ok(me)
    }

    /// その人を読む。名前とメールアドレスは `users.info` で調べる。
    fn person(&mut self, id: &str) -> Result<Person, String> {
        if let Some(p) = self.people.get(id) {
            return Ok(p.clone());
        }
        let v = call(&mut self.cli, "users.info", &[("user", id.to_owned())])
            .map_err(|r| format!("Slack の担当者 {id} を読めませんでした。{}", r.text))?;
        let u = &v["user"];
        let name = [
            "/profile/display_name",
            "/profile/real_name",
            "/real_name",
            "/name",
        ]
        .iter()
        .filter_map(|p| u.pointer(p).and_then(Value::as_str))
        .map(str::trim)
        .find(|n| !n.is_empty())
        .unwrap_or(id)
        .to_owned();
        let uri = match u.pointer("/profile/email").and_then(Value::as_str) {
            Some(e) if !e.is_empty() => format!("mailto:{}", e.to_lowercase()),
            _ => format!("{USER}{id}"),
        };
        let p = Person { uri, name };
        self.people.insert(id.to_owned(), p.clone());
        Ok(p)
    }

    /// リストの形を読む。`fresh` なら読み直す。
    fn load(&mut self, list: &str, fresh: bool) -> Result<Schema, String> {
        if !fresh {
            if let Some(s) = self.schemas.get(list) {
                return Ok(s.clone());
            }
        }
        let me = self.me()?;
        // 自分は、まだ担当していなくても送れるように読んでおく
        self.person(&me.user_id)?;
        let v = call(
            &mut self.cli,
            "slackLists.items.list",
            &[
                ("list_id", list.to_owned()),
                ("limit", "1".into()),
                ("include_list", "true".into()),
            ],
        )?;
        let mut info = v["list"].clone();
        if schema_in(&info).is_none() {
            // 一覧に付いてこなければ、項目 1 つの情報から読む
            let first = v["items"][0]["id"].as_str().map(str::to_owned);
            if let Some(id) = first {
                let one = call(
                    &mut self.cli,
                    "slackLists.items.info",
                    &[("list_id", list.to_owned()), ("id", id)],
                )?;
                info = one["list"].clone();
            }
        }
        let cols = schema_in(&info).map(columns).unwrap_or_default();
        if cols.is_empty() {
            return Err(format!("Slack リスト {list} の列を読めませんでした"));
        }
        let mut schema = Schema::of(cols);
        schema.name = ["name", "title"]
            .iter()
            .filter_map(|k| info[*k].as_str())
            .map(str::trim)
            .find(|n| !n.is_empty())
            .unwrap_or(list)
            .to_owned();
        schema.permalink = info["permalink"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                (!me.url.is_empty() && !me.team_id.is_empty()).then(|| {
                    format!(
                        "{}/lists/{}/{list}",
                        me.url.trim_end_matches('/'),
                        me.team_id
                    )
                })
            });
        self.schemas.insert(list.to_owned(), schema.clone());
        Ok(schema)
    }

    fn schema(&self, list: &str) -> Schema {
        self.schemas.get(list).cloned().unwrap_or_default()
    }

    /// 項目を、アプリのタスクにする。担当者の名前はもう読んであること（[`Self::meet`]）。
    fn remote(&self, list: &str, item: &Value) -> Option<Remote> {
        let id = item["id"].as_str()?.to_owned();
        let s = self.schema(list);
        let fields = item["fields"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let field = |col: &Option<Column>| -> Option<&Value> {
            let col = col.as_ref()?;
            fields.iter().find(|f| {
                f["column_id"].as_str() == Some(col.id.as_str())
                    || (!col.key.is_empty() && f["key"].as_str() == Some(col.key.as_str()))
            })
        };
        let words = |f: Option<&Value>| -> String {
            let Some(f) = f else {
                return String::new();
            };
            let t = text(f, "text");
            if !t.is_empty() {
                return t;
            }
            let r = plain(&f["rich_text"]);
            if !r.is_empty() {
                return r;
            }
            f["value"].as_str().unwrap_or("").to_owned()
        };
        let picked = |col: &Option<Column>| -> Vec<String> {
            let (Some(c), Some(f)) = (col.as_ref(), field(col)) else {
                return Vec::new();
            };
            let mut v = strings(&f["select"]);
            if v.is_empty() {
                v = strings(&f["value"]);
            }
            if v.is_empty() {
                v.extend(
                    f["value"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                );
            }
            v.iter().map(|x| c.label(x)).collect()
        };
        let checked = field(&s.done).is_some_and(|f| {
            f["checkbox"].as_bool().unwrap_or(false)
                || f["checkbox"][0].as_bool().unwrap_or(false)
                || f["value"].as_bool().unwrap_or(false)
        });
        let date = |col: &Option<Column>| -> Option<String> {
            let f = field(col)?;
            strings(&f["date"])
                .into_iter()
                .next()
                .or_else(|| f["value"].as_str().map(str::to_owned))
                .filter(|d| d.len() >= 10)
                .map(|d| day(&d).to_owned())
        };
        let mut f = Fields::empty();
        f.summary = words(field(&s.title)).trim().to_owned();
        f.body = words(field(&s.body))
            .replace("\r\n", "\n")
            .trim_end()
            .to_owned();
        f.url = s.permalink.as_ref().map(|p| format!("{p}?record_id={id}"));
        let label = picked(&s.status).into_iter().next();
        let said = label.as_deref().map(status_of_name);
        f.status = if checked {
            if said == Some("CANCELLED") {
                "CANCELLED"
            } else {
                "COMPLETED"
            }
        } else {
            said.unwrap_or("NEEDS-ACTION")
        }
        .to_owned();
        f.priority = picked(&s.priority)
            .first()
            .map_or(0, |p| priority_of_name(p));
        f.due = date(&s.due);
        f.start = date(&s.start);
        f.categories = picked(&s.tags);
        f.attendees = field(&s.people)
            .map(|p| {
                let mut ids = strings(&p["user"]);
                if ids.is_empty() {
                    ids = strings(&p["value"]);
                }
                ids
            })
            .unwrap_or_default()
            .iter()
            .filter_map(|u| self.people.get(u))
            .map(|p| Attendee {
                uri: p.uri.clone(),
                name: p.name.clone(),
                role: "R".into(),
                done: false,
            })
            .collect();
        f.settle();
        let updated = item["updated_timestamp"]
            .as_str()
            .map(str::to_owned)
            .or(item["updated_timestamp"].as_i64().map(|n| n.to_string()))
            .unwrap_or_default();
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

    /// 項目の担当者の名前を読んでおく。
    fn meet(&mut self, list: &str, items: &[Value]) -> Result<(), String> {
        let Some(col) = self.schema(list).people else {
            return Ok(());
        };
        for item in items {
            for f in item["fields"].as_array().into_iter().flatten() {
                if f["column_id"].as_str() != Some(col.id.as_str())
                    && f["key"].as_str() != Some(col.key.as_str())
                {
                    continue;
                }
                for u in strings(&f["user"]).into_iter().chain(strings(&f["value"])) {
                    self.person(&u)?;
                }
            }
        }
        Ok(())
    }

    /// 担当者の、Slack のユーザー ID。Slack にいない人は送らない。
    fn user_ids(&self, f: &Fields) -> Vec<String> {
        let mut ids: Vec<String> = f
            .attendees
            .iter()
            .filter_map(|a| {
                self.people
                    .iter()
                    .find(|(_, p)| p.uri == a.uri)
                    .map(|(id, _)| id.clone())
                    .or_else(|| a.uri.strip_prefix(USER).map(str::to_owned))
            })
            .collect();
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| seen.insert(id.clone()));
        ids
    }

    /// 状態に当たる選択肢。なければ近いもの（進行中は未着手、中止は完了）。
    fn status_choice(col: &Column, status: &str) -> Option<String> {
        let find = |s: &str| {
            col.choices
                .iter()
                .find(|c| status_of_name(&c.label) == s)
                .map(|c| c.value.clone())
        };
        find(status).or_else(|| match status {
            "IN-PROCESS" => find("NEEDS-ACTION"),
            "CANCELLED" => find("COMPLETED"),
            _ => None,
        })
    }

    /// 優先度に当たる選択肢。なしは `None`（選択を外す）。
    fn priority_choice(col: &Column, priority: u8) -> Result<Option<String>, WriteError> {
        let band = priority_band(priority);
        if band == 0 {
            return Ok(None);
        }
        let found = col
            .choices
            .iter()
            .find(|c| priority_of_name(&c.label) == band)
            .or_else(|| {
                // 高に当たるものがなければ、最高（緊急）でもよい
                (band == 2).then(|| col.choices.iter().find(|c| priority_of_name(&c.label) == 1))?
            });
        found.map(|c| Some(c.value.clone())).ok_or_else(|| {
            WriteError::Other(format!(
                "Slack リストの「{}」に、優先度「{}」に当たる選択肢がありません",
                col.name,
                match band {
                    2 => "高",
                    5 => "中",
                    _ => "低",
                }
            ))
        })
    }

    /// `old` から `new` で変わった列の値（`column_id` と値）。`old` が `None`（新しく作る）なら、値のあるもの全部。
    fn cells(
        &self,
        list: &str,
        old: Option<&Fields>,
        new: &Fields,
    ) -> Result<Vec<Map<String, Value>>, WriteError> {
        let s = self.schema(list);
        let mut out = Vec::new();
        let mut put = |col: &Column, key: &str, value: Value| {
            let mut m = Map::new();
            m.insert("column_id".into(), json!(col.id));
            m.insert(key.into(), value);
            out.push(m);
        };
        let changed = |pick: &dyn Fn(&Fields) -> String| match old {
            Some(o) => pick(o) != pick(new),
            None => !pick(new).is_empty() && pick(new) != pick(&Fields::empty()),
        };
        if let Some(c) = &s.title {
            if old.is_none() || changed(&|f| f.summary.clone()) {
                put(c, "rich_text", rich(&new.summary));
            }
        }
        if let Some(c) = &s.body {
            if changed(&|f| f.body.clone()) {
                put(c, "rich_text", rich(&new.body));
            }
        }
        let done = |f: &Fields| matches!(f.status.as_str(), "COMPLETED" | "CANCELLED");
        if let Some(c) = &s.done {
            if changed(&|f| done(f).to_string()) {
                put(c, "checkbox", json!(done(new)));
            }
        }
        if let Some(c) = &s.status {
            if changed(&|f| f.status.clone()) {
                match Self::status_choice(c, &new.status) {
                    Some(v) => put(c, "select", json!([v])),
                    // チェックの列があれば、それで足りる
                    None if s.done.is_some() => {}
                    None => {
                        return Err(WriteError::Other(format!(
                            "Slack リストの「{}」に、状態「{}」に当たる選択肢がありません",
                            c.name,
                            status_label(&new.status)
                        )))
                    }
                }
            }
        }
        if let Some(c) = &s.priority {
            if changed(&|f| priority_band(f.priority).to_string()) {
                let v = Self::priority_choice(c, new.priority)?;
                put(c, "select", json!(v.into_iter().collect::<Vec<_>>()));
            }
        }
        for (col, pick) in [
            (
                &s.due,
                (|f: &Fields| f.due.clone()) as fn(&Fields) -> Option<String>,
            ),
            (&s.start, |f: &Fields| f.start.clone()),
        ] {
            let Some(c) = col else {
                continue;
            };
            let d = |f: &Fields| pick(f).map(|d| day(&d).to_owned()).unwrap_or_default();
            if changed(&d) {
                let v = d(new);
                put(c, "date", if v.is_empty() { json!([]) } else { json!([v]) });
            }
        }
        if let Some(c) = &s.tags {
            let picked = |f: &Fields| -> Vec<String> {
                let mut v: Vec<String> = f
                    .categories
                    .iter()
                    .filter_map(|t| {
                        c.choices
                            .iter()
                            .find(|o| o.label.to_lowercase() == t.to_lowercase())
                            .map(|o| o.value.clone())
                    })
                    .collect();
                v.dedup();
                v
            };
            if changed(&|f| picked(f).join("\n")) {
                put(c, "select", json!(picked(new)));
            }
        }
        if let Some(c) = &s.people {
            if changed(&|f| self.user_ids(f).join(",")) {
                put(c, "user", json!(self.user_ids(new)));
            }
        }
        Ok(out)
    }

    /// 項目 1 つ。もうなければ `None`。
    fn item(&mut self, list: &str, id: &str) -> Result<Option<Value>, Refused> {
        match call(
            &mut self.cli,
            "slackLists.items.info",
            &[("list_id", list.to_owned()), ("id", id.to_owned())],
        ) {
            Ok(v) => Ok(Some(v["record"].clone())),
            Err(r) if matches!(r.code.as_str(), "record_not_found" | "record_deleted") => Ok(None),
            Err(r) => Err(r),
        }
    }

    /// 項目 1 つを読み、担当者の名前も読んでタスクにする。
    fn read(&mut self, list: &str, id: &str) -> Result<Option<Remote>, String> {
        let Some(item) = self.item(list, id)? else {
            return Ok(None);
        };
        self.meet(list, std::slice::from_ref(&item))?;
        Ok(self.remote(list, &item))
    }
}

impl<C: Cli> Service for Slack<C> {
    fn list(&mut self, list: &str) -> Result<Vec<Remote>, String> {
        // 列は、同期のたびに読み直す（足したときなど）
        self.load(list, true)?;
        let mut items: Vec<Value> = Vec::new();
        let mut cursor = String::new();
        loop {
            let mut args = vec![("list_id", list.to_owned()), ("limit", PAGE.to_owned())];
            if !cursor.is_empty() {
                args.push(("cursor", cursor.clone()));
            }
            let v = call(&mut self.cli, "slackLists.items.list", &args)?;
            items.extend(v["items"].as_array().cloned().unwrap_or_default());
            cursor = v
                .pointer("/response_metadata/next_cursor")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if cursor.is_empty() {
                break;
            }
        }
        self.meet(list, &items)?;
        Ok(items.iter().filter_map(|i| self.remote(list, i)).collect())
    }

    fn get(&mut self, list: &str, id: &str) -> Result<Option<Remote>, String> {
        self.load(list, false)?;
        self.read(list, id)
    }

    fn create(&mut self, list: &str, fields: &Fields) -> Result<Remote, WriteError> {
        self.load(list, false).map_err(WriteError::Other)?;
        let cells = self.cells(list, None, fields)?;
        let v = call(
            &mut self.cli,
            "slackLists.items.create",
            &[
                ("list_id", list.to_owned()),
                (
                    "initial_fields",
                    Value::from(cells.into_iter().map(Value::Object).collect::<Vec<_>>())
                        .to_string(),
                ),
            ],
        )?;
        let id = v["item"]["id"]
            .as_str()
            .ok_or_else(|| WriteError::Other("Slack リストで作った項目を読めませんでした".into()))?
            .to_owned();
        self.read(list, &id)
            .map_err(WriteError::Other)?
            .ok_or_else(|| WriteError::Other("Slack リストで作った項目を読めませんでした".into()))
    }

    fn update(
        &mut self,
        list: &str,
        id: &str,
        etag: &str,
        fields: &Fields,
    ) -> Result<Remote, WriteError> {
        self.load(list, false).map_err(WriteError::Other)?;
        let current = self
            .read(list, id)
            .map_err(WriteError::Other)?
            .ok_or(WriteError::Gone)?;
        if current.etag != etag {
            return Err(WriteError::Conflict);
        }
        let mut cells = self.cells(list, Some(&current.fields), fields)?;
        if cells.is_empty() {
            return Ok(current);
        }
        for c in &mut cells {
            c.insert("row_id".into(), json!(id));
        }
        call(
            &mut self.cli,
            "slackLists.items.update",
            &[
                ("list_id", list.to_owned()),
                (
                    "cells",
                    Value::from(cells.into_iter().map(Value::Object).collect::<Vec<_>>())
                        .to_string(),
                ),
            ],
        )?;
        self.read(list, id)
            .map_err(WriteError::Other)?
            .ok_or(WriteError::Gone)
    }

    fn delete(&mut self, list: &str, id: &str) -> Result<(), WriteError> {
        call(
            &mut self.cli,
            "slackLists.items.delete",
            &[("list_id", list.to_owned()), ("id", id.to_owned())],
        )?;
        Ok(())
    }

    fn held(&self, list: &str) -> Held {
        let Some(s) = self.schemas.get(list) else {
            return Held::default();
        };
        Held {
            summary: s.title.is_some(),
            body: s.body.is_some(),
            url: s.permalink.is_some(),
            status: s.done.is_some() || s.status.is_some(),
            priority: s.priority.is_some(),
            percent: false,
            start: s.start.is_some(),
            due: s.due.is_some(),
            categories: s.tags.is_some(),
            parent: false,
            attendees: s.people.is_some(),
            estimate: false,
        }
    }

    fn holds_attendee(&self, attendee: &Attendee) -> bool {
        attendee.uri.starts_with(USER) || self.people.values().any(|p| p.uri == attendee.uri)
    }

    fn settle(&self, list: &str, fresh: &mut Fields, known: &Fields) {
        keep_finer(fresh, known);
        let Some(s) = self.schemas.get(list) else {
            return;
        };
        // リストで持てない状態（チェックだけの進行中・中止など）は、近いものとして戻るので、アプリのまま
        let near = matches!(
            (known.status.as_str(), fresh.status.as_str()),
            ("IN-PROCESS", "NEEDS-ACTION") | ("CANCELLED", "COMPLETED")
        );
        if near && !s.holds_status(&known.status) {
            fresh.status = known.status.clone();
        }
        // 選択肢にないラベルは、アプリだけのラベルとして残す
        if let Some(c) = &s.tags {
            for k in &known.categories {
                let in_list = c
                    .choices
                    .iter()
                    .any(|o| o.label.to_lowercase() == k.to_lowercase());
                if in_list {
                    if let Some(f) = fresh
                        .categories
                        .iter_mut()
                        .find(|f| f.to_lowercase() == k.to_lowercase())
                    {
                        *f = k.clone();
                    }
                } else if !fresh.categories.contains(k) {
                    fresh.categories.push(k.clone());
                }
            }
        }
    }
}

/// Slack リストにつなぐ。`url` はアカウントの URL。
pub fn connect(_url: &str) -> Bridge<Slack<Box<dyn Cli + Send>>> {
    Bridge::new(Slack::new(cli()), jiff::tz::TimeZone::system())
}

/// アカウントの URL のリストを調べる。自分は `auth.test` で読む。
pub fn discover<C: Cli>(url: &str, cli: C) -> Result<Discovery, String> {
    let lists = lists_of(url);
    if lists.is_empty() {
        return Err("Slack リストの URL を入れてください".into());
    }
    let mut slack = Slack::new(cli);
    let me = slack.me()?;
    let mut addresses = vec![format!("{USER}{}", me.user_id)];
    let p = slack.person(&me.user_id)?;
    if p.uri.starts_with("mailto:") {
        addresses.insert(0, p.uri);
    }
    let mut calendars = Vec::new();
    for list in &lists {
        let s = slack
            .load(list, true)
            .map_err(|e| format!("Slack リスト {list} を読めませんでした。{e}"))?;
        calendars.push(Found {
            href: format!("{list}/"),
            name: s.name,
            read_only: false,
        });
    }
    let user = if me.user.is_empty() { p.name } else { me.user };
    Ok(Discovery {
        base: url.to_owned(),
        addresses,
        calendars,
        user: Some(user),
    })
}

/// アプリが入れた Slack CLI で調べる。
pub fn discover_installed(url: &str) -> Result<Discovery, String> {
    discover(url, cli())
}

#[cfg(test)]
mod tests;
