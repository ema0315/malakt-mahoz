use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::model::{new_id, now_ms, Id};
use crate::text::{normalize, normalize_line};
use crate::{Error, Result, Store};

pub const PREFIX: &str = "malakt-mahoz://artifact/";
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
pub const NEW_TITLE: &str = "アーティファクト";

pub const CSP: &str = "default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; \
script-src 'self' 'unsafe-inline' 'unsafe-eval' blob: https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com; \
style-src 'self' 'unsafe-inline' https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com; \
font-src 'self' data: https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com; \
img-src 'self' data: blob:; media-src 'self' data: blob:; connect-src 'self'; \
frame-src 'self' data: blob:; object-src 'none'; form-action 'none'; base-uri 'none'";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Html,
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

    pub fn extension(self) -> &'static str {
        match self {
            Kind::Html => "html",
            Kind::Markdown => "md",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub id: Id,
    pub task_id: Option<Id>,
    pub title: String,
    #[serde(default)]
    pub kind: Kind,
    pub body: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub id: Id,
    pub task_id: Option<Id>,
    pub title: String,
    pub kind: Kind,
    pub size: usize,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct Patch {
    pub title: Option<String>,
    pub kind: Option<Kind>,
    pub body: Option<String>,
    pub task_id: Option<Option<Id>>,
    pub replace_files: bool,
    pub files: Vec<(String, Vec<u8>)>,
    pub remove_files: Vec<String>,
}

struct Change {
    artifact: Artifact,
    same: bool,
    replace_files: bool,
    removes: Vec<String>,
    puts: Vec<File>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub artifact_id: Id,
    pub path: String,
    #[serde(skip)]
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    pub path: String,
    pub size: usize,
}

pub const INDEX: &str = "index.html";

pub fn clean_path(path: &str) -> Result<String> {
    let path = path.trim().replace('\\', "/");
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.is_empty() {
        return Err(Error::Invalid("ファイルのパスが空です".into()));
    }
    if parts.contains(&"..") {
        return Err(Error::Invalid(format!(
            "ファイルのパス {path} に .. は使えません"
        )));
    }
    let path = parts.join("/");
    if path.eq_ignore_ascii_case(INDEX) {
        return Err(Error::Invalid(format!(
            "{INDEX} はアーティファクトの中身です。content で渡してください"
        )));
    }
    Ok(path)
}

pub fn content_type(path: &str) -> &'static str {
    let ext = path
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "yaml" | "yml" => "application/yaml; charset=utf-8",
        "md" | "markdown" => "text/markdown; charset=utf-8",
        "txt" | "csv" => "text/plain; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

pub fn url(id: &str) -> String {
    format!("{PREFIX}{id}")
}

pub fn id_of(link: &str) -> Option<&str> {
    let id = link.trim().strip_prefix(PREFIX)?;
    is_id(id).then_some(id)
}

pub fn find(text: &str) -> Vec<&str> {
    crate::tasklink::find_ids(PREFIX, text)
}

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

fn check_file_size(path: &str, size: usize) -> Result<()> {
    if size > MAX_BODY_BYTES {
        return Err(Error::Invalid(format!(
            "アーティファクトのファイル {path} は {} MB までです（今は {:.1} MB）",
            MAX_BODY_BYTES / (1024 * 1024),
            size as f64 / (1024. * 1024.)
        )));
    }
    Ok(())
}

pub(crate) fn clean_file(f: &File) -> Result<File> {
    if !is_id(&f.artifact_id) {
        return Err(Error::Invalid(format!(
            "アーティファクトのファイル {} の ID が正しくありません",
            f.path
        )));
    }
    let path = clean_path(&f.path)?;
    check_file_size(&path, f.data.len())?;
    Ok(File { path, ..f.clone() })
}

pub(crate) fn save_file(conn: &Connection, f: &File) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO artifact_files(artifact_id, path, data) VALUES (?1, ?2, ?3) \
         ON CONFLICT(artifact_id, path) DO UPDATE SET data = excluded.data",
    )?
    .execute(params![f.artifact_id, f.path, f.data])?;
    Ok(())
}

pub fn read_file_from(path: &std::path::Path, id: &str, file: &str) -> Result<Option<Vec<u8>>> {
    let conn = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    read_file(&conn, id, file)
}

fn read_file(conn: &Connection, id: &str, file: &str) -> Result<Option<Vec<u8>>> {
    Ok(conn
        .prepare_cached(
            "SELECT f.data FROM artifact_files f JOIN artifacts a ON a.id = f.artifact_id \
             WHERE a.id = ?1 COLLATE NOCASE AND f.path = ?2",
        )?
        .query_row(params![id, file], |r| r.get(0))
        .optional()?)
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
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM artifacts WHERE id = ?1 COLLATE NOCASE"
    ))?
    .query_row(params![id], from_row)
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("アーティファクト {id}")))
}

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

    pub fn artifacts(&self) -> Result<Vec<Info>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {INFO_COLUMNS} FROM artifacts ORDER BY updated_at DESC, id DESC"
        ))?;
        let rows = stmt.query_map([], info_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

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

    pub fn artifact_title(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT title FROM artifacts WHERE id = ?1 COLLATE NOCASE")?
            .query_row(params![id], |r| r.get(0))
            .optional()?)
    }

    pub fn artifact_stamp(&self, id: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .prepare_cached("SELECT updated_at FROM artifacts WHERE id = ?1 COLLATE NOCASE")?
            .query_row(params![id], |r| r.get(0))
            .optional()?)
    }

    pub fn create_artifact(
        &mut self,
        task: Option<&str>,
        title: &str,
        kind: Kind,
        body: &str,
    ) -> Result<Artifact> {
        self.create_artifact_with_files(task, title, kind, body, &[])
    }

    pub fn create_artifact_with_files(
        &mut self,
        task: Option<&str>,
        title: &str,
        kind: Kind,
        body: &str,
        files: &[(String, Vec<u8>)],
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
        let files = files
            .iter()
            .map(|(path, data)| {
                clean_file(&File {
                    artifact_id: artifact.id.clone(),
                    path: path.clone(),
                    data: data.clone(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let tx = self.conn.transaction()?;
        save(&tx, &artifact)?;
        for file in &files {
            save_file(&tx, file)?;
        }
        tx.commit()?;
        Ok(artifact)
    }

    fn change(&self, id: &str, patch: &Patch) -> Result<Change> {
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
        let mut puts = Vec::with_capacity(patch.files.len());
        for (path, data) in &patch.files {
            let path = clean_path(path)?;
            check_file_size(&path, data.len())?;
            puts.push(File {
                artifact_id: artifact.id.clone(),
                path,
                data: data.clone(),
            });
        }
        let mut removes = Vec::with_capacity(patch.remove_files.len());
        for path in &patch.remove_files {
            let path = clean_path(path)?;
            if read_file(&self.conn, &artifact.id, &path)?.is_none() {
                return Err(Error::NotFound(format!(
                    "アーティファクト「{}」のファイル {path}",
                    artifact.title
                )));
            }
            removes.push(path);
        }
        let files_change = patch.replace_files || !puts.is_empty() || !removes.is_empty();
        let same = artifact == before && !files_change;
        if !same {
            artifact.updated_at = now_ms();
        }
        Ok(Change {
            artifact,
            same,
            replace_files: patch.replace_files,
            removes,
            puts,
        })
    }

    pub fn update_artifact(&mut self, id: &str, patch: &Patch) -> Result<Artifact> {
        let mut all = self.update_artifacts(&[(id, patch)])?;
        Ok(all.remove(0))
    }

    pub fn update_artifacts(&mut self, patches: &[(&str, &Patch)]) -> Result<Vec<Artifact>> {
        let changes = patches
            .iter()
            .map(|(id, patch)| self.change(id, patch))
            .collect::<Result<Vec<_>>>()?;
        if changes.iter().any(|change| !change.same) {
            let tx = self.conn.transaction()?;
            for change in changes.iter().filter(|change| !change.same) {
                let artifact = &change.artifact;
                save(&tx, artifact)?;
                if change.replace_files {
                    tx.execute(
                        "DELETE FROM artifact_files WHERE artifact_id = ?1",
                        params![artifact.id],
                    )?;
                }
                for path in &change.removes {
                    tx.execute(
                        "DELETE FROM artifact_files WHERE artifact_id = ?1 AND path = ?2",
                        params![artifact.id, path],
                    )?;
                }
                for file in &change.puts {
                    save_file(&tx, file)?;
                }
            }
            tx.commit()?;
        }
        Ok(changes.into_iter().map(|change| change.artifact).collect())
    }

    pub fn artifact_files(&self, id: &str) -> Result<Vec<FileInfo>> {
        let artifact = self.artifact(id)?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT path, LENGTH(data) FROM artifact_files WHERE artifact_id = ?1 ORDER BY path",
        )?;
        let rows = stmt.query_map(params![artifact.id], |r| {
            Ok(FileInfo {
                path: r.get(0)?,
                size: r.get::<_, i64>(1)? as usize,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn artifact_file(&self, id: &str, path: &str) -> Result<Vec<u8>> {
        let artifact = self.artifact(id)?;
        let path = clean_path(path)?;
        read_file(&self.conn, &artifact.id, &path)?.ok_or_else(|| {
            Error::NotFound(format!(
                "アーティファクト「{}」のファイル {path}",
                artifact.title
            ))
        })
    }

    pub(crate) fn all_artifact_files(&self) -> Result<Vec<File>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT artifact_id, path, data FROM artifact_files ORDER BY artifact_id, path",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(File {
                artifact_id: r.get(0)?,
                path: r.get(1)?,
                data: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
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

fn markdown_html(source: &str) -> String {
    let options = ::markdown::Options::gfm();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ::markdown::to_html_with_options(source, &options)
    }))
    .ok()
    .and_then(|html| html.ok())
    .unwrap_or_else(|| format!("<pre>{}</pre>", escape(source)))
}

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
            if lower.contains("<html") || lower.contains("<!doctype") || lower.contains("<head") {
                let at = title_place(body);
                format!("{}{title}{}", &body[..at], &body[at..])
            } else {
                format!("<!doctype html><meta charset=\"utf-8\">{title}{body}")
            }
        }
    }
}

pub fn file_text(artifact: &Artifact) -> String {
    match artifact.kind {
        Kind::Html => page(artifact),
        Kind::Markdown => artifact.body.clone(),
    }
}

pub fn bundle(artifact: &Artifact, files: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let index = format!("index.{}", artifact.kind.extension());
    let page = file_text(artifact).into_bytes();
    for (name, data) in std::iter::once((index.as_str(), &page))
        .chain(files.iter().map(|(path, data)| (path.as_str(), data)))
    {
        zip.start_file(name, options)?;
        zip.write_all(data)?;
    }
    Ok(zip.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(store: &mut Store) -> crate::Task {
        let draft = crate::TaskDraft::titled("種族");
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
                " 段恐ろ\nグラフ ",
                Kind::Html,
                "<h1>かっ</h1>",
            )
            .unwrap();
        assert_eq!(made.title, "段恐ろ グラフ");
        assert_eq!(made.task_id.as_deref(), Some(task.id.as_str()));
        assert_eq!(store.artifact(&made.id).unwrap(), made);
        assert_eq!(store.artifact(&made.id.to_lowercase()).unwrap(), made);
        let free = store
            .create_artifact(None, "", Kind::Markdown, "# メモ")
            .unwrap();
        assert_eq!(free.title, NEW_TITLE);

        let listed = store.task_artifacts(&task.id).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, made.id);
        assert_eq!(listed[0].size, "<h1>かっ</h1>".len());
        assert_eq!(store.artifacts().unwrap().len(), 2);

        let changed = store
            .update_artifact(
                &made.id,
                &Patch {
                    title: Some("かっ".into()),
                    body: Some("<h1>かっ 2</h1>".into()),
                    task_id: Some(None),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(changed.title, "かっ");
        assert_eq!(changed.body, "<h1>かっ 2</h1>");
        assert_eq!(changed.task_id, None);
        assert!(store.task_artifacts(&task.id).unwrap().is_empty());
        let same = store.update_artifact(&made.id, &Patch::default()).unwrap();
        assert_eq!(same, changed);

        store.delete_artifact(&made.id).unwrap();
        assert!(matches!(store.artifact(&made.id), Err(Error::NotFound(_))));
        assert!(matches!(
            store.delete_artifact(&made.id),
            Err(Error::NotFound(_))
        ));
    }

    fn put(files: &[(&str, &[u8])]) -> Patch {
        Patch {
            files: files
                .iter()
                .map(|(path, data)| ((*path).to_owned(), data.to_vec()))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn files_sit_beside_the_page_and_go_with_it() {
        let mut store = Store::open_in_memory().unwrap();
        let task = task(&mut store);
        let made = store
            .create_artifact(
                Some(&task.id),
                "吾輩",
                Kind::Html,
                "<script src=\"app.js\"></script>",
            )
            .unwrap();
        assert!(store.artifact_files(&made.id).unwrap().is_empty());
        store.undo_mark().unwrap();
        let png: &[u8] = &[0x89, b'P', b'N', b'G', 0, 1];
        let changed = store
            .update_artifact(
                &made.id,
                &put(&[("app.js", b"let a = 1;"), ("./img\\cat.png", png)]),
            )
            .unwrap();
        store.undo_mark().unwrap();
        assert!(changed.updated_at >= made.updated_at);
        assert_eq!(
            store.artifact_files(&made.id).unwrap(),
            vec![
                FileInfo {
                    path: "app.js".into(),
                    size: 10
                },
                FileInfo {
                    path: "img/cat.png".into(),
                    size: png.len()
                },
            ]
        );
        assert_eq!(store.artifact_file(&made.id, "img/cat.png").unwrap(), png);
        assert_eq!(content_type("img/cat.png"), "image/png");
        assert_eq!(content_type("app.js"), "text/javascript; charset=utf-8");

        let mut bytes = std::io::Cursor::new(Vec::new());
        crate::archive::export(&store, &mut bytes).unwrap();
        let mut copy = Store::open_in_memory().unwrap();
        bytes.set_position(0);
        crate::archive::import(&mut copy, bytes).unwrap();
        assert_eq!(copy.artifact(&made.id).unwrap().body, made.body);
        assert_eq!(copy.artifact_file(&made.id, "img/cat.png").unwrap(), png);
        assert_eq!(
            copy.artifact_file(&made.id, "app.js").unwrap(),
            b"let a = 1;"
        );

        store
            .update_artifact(
                &made.id,
                &Patch {
                    remove_files: vec!["img/cat.png".into()],
                    ..put(&[("app.js", b"let a = 2;")])
                },
            )
            .unwrap();
        store.undo_mark().unwrap();
        assert_eq!(
            store.artifact_file(&made.id, "app.js").unwrap(),
            b"let a = 2;"
        );
        assert!(store.artifact_file(&made.id, "img/cat.png").is_err());
        store
            .update_artifact(
                &made.id,
                &Patch {
                    replace_files: true,
                    ..put(&[("style.css", b"p{}")])
                },
            )
            .unwrap();
        store.undo_mark().unwrap();
        assert_eq!(
            store.artifact_files(&made.id).unwrap(),
            vec![FileInfo {
                path: "style.css".into(),
                size: 3
            }]
        );

        store.delete_task(&task.id).unwrap();
        store.undo_mark().unwrap();
        assert!(store.all_artifact_files().unwrap().is_empty());
        assert!(store.undo().unwrap());
        assert_eq!(store.artifact_file(&made.id, "style.css").unwrap(), b"p{}");
        assert!(store.undo().unwrap());
        assert!(store.undo().unwrap());
        assert_eq!(store.artifact_file(&made.id, "img/cat.png").unwrap(), png);
        assert_eq!(
            store.artifact_file(&made.id, "app.js").unwrap(),
            b"let a = 1;"
        );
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
    fn several_artifacts_change_together_or_not_at_all() {
        let mut store = Store::open_in_memory().unwrap();
        let first = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, "吾輩は猫である。")
            .unwrap();
        let second = store
            .create_artifact(None, "h3nd8wzr", Kind::Html, "吾輩は猫である。")
            .unwrap();
        let big = "a".repeat(MAX_BODY_BYTES + 1);

        let refused = store.update_artifacts(&[
            (&first.id, &patch_body("名前はまだ無い。")),
            (&second.id, &patch_body(&big)),
        ]);

        assert!(refused.is_err());
        assert_eq!(store.artifact(&first.id).unwrap(), first);
        assert_eq!(store.artifact(&second.id).unwrap(), second);

        let changed = store
            .update_artifacts(&[
                (&first.id, &patch_body("名前はまだ無い。")),
                (&second.id, &Patch::default()),
            ])
            .unwrap();

        assert_eq!(changed[0].body, "名前はまだ無い。");
        assert_eq!(changed[1], second);
        assert_eq!(store.artifact(&first.id).unwrap(), changed[0]);
        assert_eq!(store.artifact(&second.id).unwrap(), second);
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
        let store = Store::open(&path).unwrap();
        assert_eq!(store.artifact(&made.id).unwrap(), made);
        assert_eq!(read_from(&path, &made.id.to_lowercase()).unwrap(), made);
        assert!(matches!(read_from(&path, "nope"), Err(Error::NotFound(_))));
        drop(store);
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
            title: "かっ <2026>".into(),
            kind: Kind::Html,
            body: "<h1>かっ</h1><script>1</script>".into(),
            created_at: 0,
            updated_at: 0,
        };
        assert_eq!(
            page(&a),
            "<!doctype html><meta charset=\"utf-8\"><title>かっ &lt;2026&gt;</title><h1>かっ</h1><script>1</script>"
        );
        a.body = "<!DOCTYPE html><html lang=\"ja\"><head><meta charset=\"utf-8\"></head><body></body></html>".into();
        assert_eq!(
            page(&a),
            "<!DOCTYPE html><html lang=\"ja\"><head><title>かっ &lt;2026&gt;</title><meta charset=\"utf-8\"></head><body></body></html>"
        );
        a.body = "<!doctype html><p>a".into();
        assert_eq!(
            page(&a),
            "<!doctype html><title>かっ &lt;2026&gt;</title><p>a"
        );
        a.body = "<html><head><TITLE>ある吾</TITLE></head></html>".into();
        assert_eq!(page(&a), a.body);

        a.kind = Kind::Markdown;
        a.body = "# 生とい\n\n- [x] 済み\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n<script>alert(1)</script>".into();
        let html = page(&a);
        assert!(html.starts_with("<!doctype html>"));
        assert!(html.contains("<title>かっ &lt;2026&gt;</title>"));
        assert!(html.contains("<h1>生とい</h1>"));
        assert!(html.contains("<table>"));
        assert!(html.contains("type=\"checkbox\""));
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn files_hold_the_page_for_html_and_the_source_for_markdown() {
        let mut a = Artifact {
            id: "01A".into(),
            task_id: None,
            title: "かっ".into(),
            kind: Kind::Html,
            body: "<h1>かっ</h1>".into(),
            created_at: 0,
            updated_at: 0,
        };
        assert_eq!(a.kind.extension(), "html");
        assert_eq!(file_text(&a), page(&a));
        assert!(file_text(&a).contains("<title>かっ</title><h1>かっ</h1>"));
        a.kind = Kind::Markdown;
        a.body = "# 生とい\n\n- 済み\n".into();
        assert_eq!(a.kind.extension(), "md");
        assert_eq!(file_text(&a), a.body);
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

    #[test]
    fn title_and_stamp_are_read_by_id_in_any_case() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact(None, "q7xk2mvp", Kind::Markdown, "w3n8c5rd")
            .unwrap();
        let upper = made.id.to_uppercase();
        assert_eq!(
            store.artifact_title(&upper).unwrap().as_deref(),
            Some("q7xk2mvp")
        );
        assert_eq!(
            store.artifact_stamp(&made.id).unwrap(),
            Some(made.updated_at)
        );
    }
}
