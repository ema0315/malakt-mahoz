//! アーティファクト。AI bot が作る 1 枚のページ（HTML か Markdown）で、アプリ内ブラウザで開く。
//!
//! 中身はデータベースに今の版だけを置く（前の版は、元に戻すの記録にだけ残る）。
//! タスクに付けたアーティファクトは、タスクを消すと一緒に消える。
//! 文章に `malakt-mahoz://artifact/<ID>` を書くと、そのアーティファクトを開くチップになる。

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::model::{new_id, now_ms, Id};
use crate::text::{normalize, normalize_line};
use crate::{Error, Result, Store};

/// 文章に書くリンクの頭。この後ろにアーティファクトの ID が続く。
pub const PREFIX: &str = "malakt-mahoz://artifact/";
/// 中身の大きさの上限（バイト）。
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
/// 題名を付けずに作ったアーティファクトの題名。
pub const NEW_TITLE: &str = "アーティファクト";

/// ページに付ける Content-Security-Policy。
///
/// ページの中のスクリプト・スタイル・画像（`data:` と `blob:`）は使える。外へは、ライブラリを置いている
/// 3 つの CDN からスクリプト・スタイル・フォントを読むことだけができ、`fetch` などでの通信、
/// 外の画像、フォームの送信、ほかのページの埋め込みはできない。
pub const CSP: &str = "default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; \
script-src 'self' 'unsafe-inline' 'unsafe-eval' blob: https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com; \
style-src 'self' 'unsafe-inline' https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com; \
font-src 'self' data: https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com; \
img-src 'self' data: blob:; media-src 'self' data: blob:; connect-src 'self'; \
frame-src 'self' data: blob:; object-src 'none'; form-action 'none'; base-uri 'none'";

/// 中身の書き方。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// HTML のページ。JavaScript や localStorage が使える。
    #[default]
    Html,
    /// Markdown。アプリがページにして見せる。
    Markdown,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Html, Kind::Markdown];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Html => "html",
            Kind::Markdown => "markdown",
        }
    }

    pub fn parse(text: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub id: Id,
    /// 付けたタスク。なければ、どのタスクのものでもない。
    pub task_id: Option<Id>,
    pub title: String,
    #[serde(default)]
    pub kind: Kind,
    pub body: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 一覧に出す分（中身は持たない）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub id: Id,
    pub task_id: Option<Id>,
    pub title: String,
    pub kind: Kind,
    /// 中身の大きさ（バイト）。
    pub size: usize,
    pub created_at: i64,
    pub updated_at: i64,
}

/// アーティファクトの書き換え。`None` の項目は変えない。
#[derive(Debug, Clone, Default)]
pub struct Patch {
    pub title: Option<String>,
    pub kind: Option<Kind>,
    pub body: Option<String>,
    /// `Some(None)` でタスクから外す。
    pub task_id: Option<Option<Id>>,
}

/// アーティファクトへのリンク。
pub fn url(id: &str) -> String {
    format!("{PREFIX}{id}")
}

/// リンクが指すアーティファクトの ID。リンクでなければ `None`。
pub fn id_of(link: &str) -> Option<&str> {
    let id = link.trim().strip_prefix(PREFIX)?;
    is_id(id).then_some(id)
}

/// 文章の中のリンクが指すアーティファクトの ID。出てきた順で、同じものは 1 回だけ。
pub fn find(text: &str) -> Vec<&str> {
    crate::tasklink::find_ids(PREFIX, text)
}

/// 文章の中の、そのまま書いたリンクの場所（始まりと終わり）。
pub(crate) fn spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(PREFIX) {
        let start = from + at;
        let after = start + PREFIX.len();
        let len = text[after..]
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(text.len() - after);
        if len > 0 {
            out.push((start, after + len));
        }
        from = after + len;
    }
    out
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())
}

const COLUMNS: &str = "id, task_id, title, kind, body, created_at, updated_at";

fn from_row(r: &Row) -> rusqlite::Result<Artifact> {
    let kind: String = r.get(3)?;
    Ok(Artifact {
        id: r.get(0)?,
        task_id: r.get(1)?,
        title: r.get(2)?,
        kind: Kind::parse(&kind).unwrap_or_default(),
        body: r.get(4)?,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
    })
}

const INFO_COLUMNS: &str =
    "id, task_id, title, kind, LENGTH(CAST(body AS BLOB)), created_at, updated_at";

fn info_from_row(r: &Row) -> rusqlite::Result<Info> {
    let kind: String = r.get(3)?;
    Ok(Info {
        id: r.get(0)?,
        task_id: r.get(1)?,
        title: r.get(2)?,
        kind: Kind::parse(&kind).unwrap_or_default(),
        size: r.get::<_, i64>(4)? as usize,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
    })
}

fn clean_title(title: &str) -> String {
    let title = normalize_line(title);
    if title.is_empty() {
        NEW_TITLE.to_owned()
    } else {
        title
    }
}

fn clean_body(body: &str) -> Result<String> {
    let body = normalize(body);
    if body.len() > MAX_BODY_BYTES {
        return Err(Error::Invalid(format!(
            "アーティファクトの中身は {} MB までです（今は {:.1} MB）",
            MAX_BODY_BYTES / (1024 * 1024),
            body.len() as f64 / (1024. * 1024.)
        )));
    }
    Ok(body)
}

/// 取り込むアーティファクトを整えて確かめる。
pub(crate) fn clean(a: &Artifact) -> Result<Artifact> {
    if !is_id(&a.id) {
        return Err(Error::Invalid(format!(
            "アーティファクト「{}」の ID が正しくありません",
            a.title
        )));
    }
    Ok(Artifact {
        title: clean_title(&a.title),
        body: clean_body(&a.body)?,
        ..a.clone()
    })
}

/// ID が同じものは上書きし、なければ足す。
/// 上書きは UPDATE にして、元に戻すで前の中身に戻るようにする（REPLACE は削除のトリガーを通らない）。
pub(crate) fn save(conn: &Connection, a: &Artifact) -> Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO artifacts({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT(id) DO UPDATE SET task_id = excluded.task_id, title = excluded.title, \
         kind = excluded.kind, body = excluded.body, created_at = excluded.created_at, \
         updated_at = excluded.updated_at"
    ))?
    .execute(params![
        a.id,
        a.task_id,
        a.title,
        a.kind.as_str(),
        a.body,
        a.created_at,
        a.updated_at
    ])?;
    Ok(())
}

fn read(conn: &Connection, id: &str) -> Result<Artifact> {
    // ページの場所（ホスト名）は小文字になるので、大文字と小文字を区別せずに探す
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM artifacts WHERE id = ?1 COLLATE NOCASE"
    ))?
    .query_row(params![id], from_row)
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("アーティファクト {id}")))
}

/// データベースのファイルから、アーティファクトを 1 つ読む。ブラウザの部品がページを取りに来たときに使う
/// （部品の呼び出しはアプリの状態の外で届くので、読むだけの接続を別に開く）。
pub fn read_from(path: &std::path::Path, id: &str) -> Result<Artifact> {
    let conn = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    read(&conn, id)
}

impl Store {
    pub fn artifact(&self, id: &str) -> Result<Artifact> {
        read(&self.conn, id)
    }

    /// すべてのアーティファクト（中身は除く）。新しく変えたものから。
    pub fn artifacts(&self) -> Result<Vec<Info>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {INFO_COLUMNS} FROM artifacts ORDER BY updated_at DESC, id DESC"
        ))?;
        let rows = stmt.query_map([], info_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// そのタスクに付けたアーティファクト（中身は除く）。作った順。
    pub fn task_artifacts(&self, task: &str) -> Result<Vec<Info>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {INFO_COLUMNS} FROM artifacts WHERE task_id = ?1 ORDER BY created_at, id"
        ))?;
        let rows = stmt.query_map(params![task], info_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn all_artifacts(&self) -> Result<Vec<Artifact>> {
        let mut stmt = self
            .conn
            .prepare_cached(&format!("SELECT {COLUMNS} FROM artifacts ORDER BY id"))?;
        let rows = stmt.query_map([], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// アーティファクトの題名。チップに出す。なければ `None`。
    pub fn artifact_title(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT title FROM artifacts WHERE id = ?1 COLLATE NOCASE")?
            .query_row(params![id], |r| r.get(0))
            .optional()?)
    }

    /// アーティファクトを最後に変えた時刻。開いているページを読み直すかを決める。なければ `None`。
    pub fn artifact_stamp(&self, id: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .prepare_cached("SELECT updated_at FROM artifacts WHERE id = ?1 COLLATE NOCASE")?
            .query_row(params![id], |r| r.get(0))
            .optional()?)
    }

    /// アーティファクトを作る。`task` を渡すと、そのタスクに付ける。
    pub fn create_artifact(
        &mut self,
        task: Option<&str>,
        title: &str,
        kind: Kind,
        body: &str,
    ) -> Result<Artifact> {
        if let Some(id) = task {
            self.task(id)?;
        }
        let now = now_ms();
        let artifact = Artifact {
            id: new_id(),
            task_id: task.map(str::to_owned),
            title: clean_title(title),
            kind,
            body: clean_body(body)?,
            created_at: now,
            updated_at: now,
        };
        save(&self.conn, &artifact)?;
        Ok(artifact)
    }

    pub fn update_artifact(&mut self, id: &str, patch: &Patch) -> Result<Artifact> {
        let mut artifact = self.artifact(id)?;
        let before = artifact.clone();
        if let Some(title) = &patch.title {
            artifact.title = clean_title(title);
        }
        if let Some(kind) = patch.kind {
            artifact.kind = kind;
        }
        if let Some(body) = &patch.body {
            artifact.body = clean_body(body)?;
        }
        if let Some(task) = &patch.task_id {
            if let Some(task) = task {
                self.task(task)?;
            }
            artifact.task_id = task.clone();
        }
        if artifact == before {
            return Ok(artifact);
        }
        artifact.updated_at = now_ms();
        save(&self.conn, &artifact)?;
        Ok(artifact)
    }

    pub fn delete_artifact(&mut self, id: &str) -> Result<()> {
        let n = self
            .conn
            .execute("DELETE FROM artifacts WHERE id = ?1", params![id])?;
        if n == 0 {
            return Err(Error::NotFound(format!("アーティファクト {id}")));
        }
        Ok(())
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// Markdown のページの見た目。OS の明るい・暗いに合わせる。
const MARKDOWN_STYLE: &str = "\
:root{color-scheme:light dark;--fg:#1f2328;--bg:#fff;--muted:#59636e;--line:#d1d9e0;--soft:#f6f8fa;--link:#0969da}\
@media(prefers-color-scheme:dark){:root{--fg:#f0f6fc;--bg:#0d1117;--muted:#9198a1;--line:#3d444d;--soft:#151b23;--link:#4493f8}}\
body{margin:0;background:var(--bg);color:var(--fg);font:16px/1.7 system-ui,-apple-system,'Segoe UI','Hiragino Sans','Yu Gothic UI',sans-serif}\
main{max-width:820px;margin:0 auto;padding:32px 24px 64px}\
h1,h2{border-bottom:1px solid var(--line);padding-bottom:.3em}\
h1,h2,h3,h4{line-height:1.3;margin:1.6em 0 .6em}\
h1:first-child{margin-top:0}\
a{color:var(--link)}\
code{background:var(--soft);padding:.15em .35em;border-radius:6px;font:.9em ui-monospace,Consolas,Menlo,monospace}\
pre{background:var(--soft);padding:14px 16px;border-radius:8px;overflow:auto}\
pre code{background:none;padding:0}\
blockquote{margin:0;padding:0 1em;color:var(--muted);border-left:.25em solid var(--line)}\
table{border-collapse:collapse;display:block;overflow:auto}\
th,td{border:1px solid var(--line);padding:6px 12px}\
th{background:var(--soft)}\
img{max-width:100%}\
hr{border:0;border-top:1px solid var(--line)}\
li>input[type=checkbox]{margin-right:.4em}";

/// Markdown を HTML にする。本文に書いた HTML は、そのまま文字として出す。
fn markdown_html(source: &str) -> String {
    let options = ::markdown::Options::gfm();
    // markdown 1.0.0 は入力によって panic するので、アプリごと落とさない
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ::markdown::to_html_with_options(source, &options)
    }))
    .ok()
    .and_then(|html| html.ok())
    .unwrap_or_else(|| format!("<pre>{}</pre>", escape(source)))
}

/// HTML の中の、`<title>` を足す場所。`<head>`、なければ `<html>`、なければ `<!doctype>` のすぐ後ろ。
fn title_place(html: &str) -> usize {
    let lower = html.to_ascii_lowercase();
    for tag in ["<head", "<html", "<!doctype"] {
        if let Some(at) = lower.find(tag) {
            if let Some(end) = lower[at..].find('>') {
                return at + end + 1;
            }
        }
    }
    0
}

/// ブラウザに渡すページ（HTML の全体）。
pub fn page(artifact: &Artifact) -> String {
    let title = format!("<title>{}</title>", escape(&artifact.title));
    match artifact.kind {
        Kind::Markdown => format!(
            "<!doctype html><html><head><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
             {title}<style>{MARKDOWN_STYLE}</style></head><body><main>{}</main></body></html>",
            markdown_html(&artifact.body)
        ),
        Kind::Html => {
            let body = &artifact.body;
            let lower = body.to_ascii_lowercase();
            if lower.contains("<title") {
                return body.clone();
            }
            // 題名のないページには、タブに出す題名を足す
            if lower.contains("<html") || lower.contains("<!doctype") || lower.contains("<head") {
                let at = title_place(body);
                format!("{}{title}{}", &body[..at], &body[at..])
            } else {
                format!("<!doctype html><meta charset=\"utf-8\">{title}{body}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(store: &mut Store) -> crate::Task {
        let draft = crate::TaskDraft {
            title: "と決".into(),
            ..Default::default()
        };
        store.create_task(None, &draft).unwrap()
    }

    fn patch_body(body: &str) -> Patch {
        Patch {
            body: Some(body.into()),
            ..Default::default()
        }
    }

    #[test]
    fn artifacts_are_made_read_changed_and_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let task = task(&mut store);
        let made = store
            .create_artifact(
                Some(&task.id),
                " と信義\nグラフ ",
                Kind::Html,
                "<h1>と信</h1>",
            )
            .unwrap();
        assert_eq!(made.title, "と信義 グラフ");
        assert_eq!(made.task_id.as_deref(), Some(task.id.as_str()));
        assert_eq!(store.artifact(&made.id).unwrap(), made);
        // ページの場所は小文字になるので、小文字の ID でも読める
        assert_eq!(store.artifact(&made.id.to_lowercase()).unwrap(), made);
        let free = store
            .create_artifact(None, "", Kind::Markdown, "# メモ")
            .unwrap();
        assert_eq!(free.title, NEW_TITLE);

        let listed = store.task_artifacts(&task.id).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, made.id);
        assert_eq!(listed[0].size, "<h1>と信</h1>".len());
        assert_eq!(store.artifacts().unwrap().len(), 2);

        let changed = store
            .update_artifact(
                &made.id,
                &Patch {
                    title: Some("と信".into()),
                    body: Some("<h1>と信 2</h1>".into()),
                    task_id: Some(None),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(changed.title, "と信");
        assert_eq!(changed.body, "<h1>と信 2</h1>");
        assert_eq!(changed.task_id, None);
        assert!(store.task_artifacts(&task.id).unwrap().is_empty());
        // 何も変えなければ、時刻も変えない
        let same = store.update_artifact(&made.id, &Patch::default()).unwrap();
        assert_eq!(same, changed);

        store.delete_artifact(&made.id).unwrap();
        assert!(matches!(store.artifact(&made.id), Err(Error::NotFound(_))));
        assert!(matches!(
            store.delete_artifact(&made.id),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn bad_input_changes_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        assert!(store
            .create_artifact(Some("nope"), "x", Kind::Html, "")
            .is_err());
        let big = "a".repeat(MAX_BODY_BYTES + 1);
        assert!(store.create_artifact(None, "x", Kind::Html, &big).is_err());
        assert!(store.artifacts().unwrap().is_empty());
        let made = store.create_artifact(None, "x", Kind::Html, "前").unwrap();
        assert!(store.update_artifact(&made.id, &patch_body(&big)).is_err());
        let bad_task = Patch {
            task_id: Some(Some("nope".into())),
            ..Default::default()
        };
        assert!(store.update_artifact(&made.id, &bad_task).is_err());
        assert_eq!(store.artifact(&made.id).unwrap(), made);
    }

    #[test]
    fn removing_the_task_removes_its_artifacts_and_undo_brings_them_back() {
        let mut store = Store::open_in_memory().unwrap();
        let task = task(&mut store);
        let own = store
            .create_artifact(Some(&task.id), "表", Kind::Html, "<table></table>")
            .unwrap();
        let free = store
            .create_artifact(None, "メモ", Kind::Markdown, "a")
            .unwrap();
        store.undo_mark().unwrap();
        store
            .update_artifact(&own.id, &patch_body("<p>こ</p>"))
            .unwrap();
        store.undo_mark().unwrap();
        store.delete_task(&task.id).unwrap();
        store.undo_mark().unwrap();
        assert!(store.artifact(&own.id).is_err());
        assert_eq!(store.artifact(&free.id).unwrap(), free);
        // 元に戻すと、消したタスクと一緒に戻り、もう 1 回で前の中身に戻る
        assert!(store.undo().unwrap());
        assert_eq!(store.artifact(&own.id).unwrap().body, "<p>こ</p>");
        assert!(store.undo().unwrap());
        assert_eq!(store.artifact(&own.id).unwrap(), own);
    }

    #[test]
    fn artifacts_survive_closing_and_an_export_reads_back() {
        let dir = std::env::temp_dir().join(format!("malakt-artifact-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("data.sqlite3");
        let (made, zip) = {
            let mut store = Store::open(&path).unwrap();
            let task = task(&mut store);
            let made = store
                .create_artifact(Some(&task.id), "表", Kind::Markdown, "| a |\n|---|\n| 1 |")
                .unwrap();
            let mut zip = std::io::Cursor::new(Vec::new());
            crate::archive::export(&store, &mut zip).unwrap();
            (made, zip)
        };
        // 開き直しても同じものが戻り、ブラウザの部品が使う読むだけの接続でも同じものが読める
        let store = Store::open(&path).unwrap();
        assert_eq!(store.artifact(&made.id).unwrap(), made);
        assert_eq!(read_from(&path, &made.id.to_lowercase()).unwrap(), made);
        assert!(matches!(read_from(&path, "nope"), Err(Error::NotFound(_))));
        drop(store);
        // 書き出したものを、空のデータベースに読み込むと同じものが入る
        let mut other = Store::open_in_memory().unwrap();
        let mut zip = zip;
        zip.set_position(0);
        crate::archive::import(&mut other, zip).unwrap();
        assert_eq!(other.artifact(&made.id).unwrap(), made);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn links_are_found_and_read() {
        let a = url("01ABC");
        assert_eq!(a, "malakt-mahoz://artifact/01ABC");
        assert_eq!(id_of(&a), Some("01ABC"));
        assert_eq!(id_of("malakt-mahoz://artifact/"), None);
        assert_eq!(id_of("malakt-mahoz://artifact/a/b"), None);
        assert_eq!(id_of(&crate::tasklink::url("01T")), None);
        let text = format!("表は{a}です。{} と {a}", url("01XYZ"));
        assert_eq!(find(&text), ["01ABC", "01XYZ"]);
        let found: Vec<&str> = spans(&text).into_iter().map(|(s, e)| &text[s..e]).collect();
        assert_eq!(
            found,
            [a.as_str(), "malakt-mahoz://artifact/01XYZ", a.as_str()]
        );
        assert!(spans("malakt-mahoz://artifact/ だけ").is_empty());
    }

    #[test]
    fn pages_get_a_title_and_markdown_becomes_html() {
        let mut a = Artifact {
            id: "01A".into(),
            task_id: None,
            title: "と信 <2026>".into(),
            kind: Kind::Html,
            body: "<h1>と信</h1><script>1</script>".into(),
            created_at: 0,
            updated_at: 0,
        };
        assert_eq!(
            page(&a),
            "<!doctype html><meta charset=\"utf-8\"><title>と信 &lt;2026&gt;</title><h1>と信</h1><script>1</script>"
        );
        a.body = "<!DOCTYPE html><html lang=\"ja\"><head><meta charset=\"utf-8\"></head><body></body></html>".into();
        assert_eq!(
            page(&a),
            "<!DOCTYPE html><html lang=\"ja\"><head><title>と信 &lt;2026&gt;</title><meta charset=\"utf-8\"></head><body></body></html>"
        );
        a.body = "<!doctype html><p>a".into();
        assert_eq!(
            page(&a),
            "<!doctype html><title>と信 &lt;2026&gt;</title><p>a"
        );
        // 題名のあるページは、そのまま出す
        a.body = "<html><head><TITLE>ようと</TITLE></head></html>".into();
        assert_eq!(page(&a), a.body);

        a.kind = Kind::Markdown;
        a.body = "# 使しそ\n\n- [x] 済み\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n<script>alert(1)</script>".into();
        let html = page(&a);
        assert!(html.starts_with("<!doctype html>"));
        assert!(html.contains("<title>と信 &lt;2026&gt;</title>"));
        assert!(html.contains("<h1>使しそ</h1>"));
        assert!(html.contains("<table>"));
        assert!(html.contains("type=\"checkbox\""));
        // 本文に書いた HTML は動かさない
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn the_policy_keeps_pages_from_talking_to_other_servers() {
        assert!(CSP.contains("connect-src 'self'"));
        assert!(CSP.contains("form-action 'none'"));
        assert!(CSP.contains("img-src 'self' data: blob:;"));
        assert!(!CSP.contains("file:"));
        assert!(!CSP.contains(" *"));
        assert!(!CSP.contains("https:;") && !CSP.contains("https: "));
    }
}
