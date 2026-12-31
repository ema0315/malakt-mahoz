use malakt_words::{mark, say, tell};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::model::{new_id, now_ms, Id};
use crate::text::{normalize, normalize_line};
use crate::{Error, Result, Store};

pub mod history;

pub const PREFIX: &str = "malakt-mahoz://artifact/";
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
pub const NEW_TITLE: &str = mark!("アーティファクト");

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
    Composed,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Html, Kind::Markdown, Kind::Composed];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Html => "html",
            Kind::Markdown => "markdown",
            Kind::Composed => "composed",
        }
    }

    pub fn parse(text: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == text)
    }

    pub fn extension(self) -> &'static str {
        match self {
            Kind::Html => "html",
            Kind::Markdown => "md",
            Kind::Composed => "json",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Html => "HTML",
            Kind::Markdown => "Markdown",
            Kind::Composed => say!("組み合わせ"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Kind::Html => ICON,
            Kind::Markdown => "file-text",
            Kind::Composed => "layout-template",
        }
    }

    pub fn starter(self) -> String {
        let title = tell(NEW_TITLE);
        match self {
            Kind::Html => format!(
                "<!doctype html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n<title>{title}</title>\n<style>\n  body {{ font-family: system-ui, sans-serif; margin: 2rem; }}\n</style>\n</head>\n<body>\n<h1>{title}</h1>\n</body>\n</html>\n",
                malakt_words::shown().code()
            ),
            Kind::Markdown => format!("# {title}\n"),
            Kind::Composed => Composition::default().body(),
        }
    }
}

pub const ICON: &str = "panels-top-left";

pub const MAIN_SLOT: &str = "main";

fn main_slot() -> String {
    MAIN_SLOT.to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    #[serde(default = "main_slot")]
    pub slot: String,
    pub id: Id,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Composition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Id>,
    #[serde(default)]
    pub parts: Vec<Part>,
}

pub fn rewritten_while_writing(title: &str) -> String {
    say!(
        "「{title}」が、書いている間にほかの場所で書き換えられました",
        title
    )
}

pub fn not_composition(e: impl std::fmt::Display) -> String {
    format!("組み合わせのアーティファクトの中身は、frame と parts の JSON にしてください: {e}")
}

impl Composition {
    pub fn parse(body: &str) -> Result<Composition> {
        let read: Composition =
            serde_json::from_str(body).map_err(|e| Error::Invalid(not_composition(e)))?;
        Ok(Composition {
            frame: read
                .frame
                .map(|id| id.trim().to_owned())
                .filter(|id| !id.is_empty()),
            parts: read
                .parts
                .into_iter()
                .map(|part| Part {
                    slot: match part.slot.trim() {
                        "" => main_slot(),
                        slot => slot.to_owned(),
                    },
                    id: part.id.trim().to_owned(),
                })
                .collect(),
        })
    }

    pub fn body(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    fn ids(&self) -> impl Iterator<Item = &Id> {
        self.frame
            .iter()
            .chain(self.parts.iter().map(|part| &part.id))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub id: Id,
    pub title: String,
    pub slots: Vec<String>,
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

pub type Files = Vec<(String, Vec<u8>)>;

pub const INDEX: &str = "index.html";

pub fn clean_path(path: &str) -> Result<String> {
    let path = path.trim().replace('\\', "/");
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.is_empty() {
        return Err(Error::Invalid(say!("ファイルのパスが空です").into()));
    }
    if parts.contains(&"..") {
        return Err(Error::Invalid(say!(
            "ファイルのパス {path} に .. は使えません",
            path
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
        tell(NEW_TITLE).to_owned()
    } else {
        title
    }
}

fn check_file_size(path: &str, size: usize) -> Result<()> {
    if size > MAX_BODY_BYTES {
        return Err(Error::Invalid(say!(
            "アーティファクトのファイル {path} は {max} MB までです（今は {size} MB）",
            path,
            max = MAX_BODY_BYTES / (1024 * 1024),
            size = format!("{:.1}", size as f64 / (1024. * 1024.))
        )));
    }
    Ok(())
}

pub(crate) fn clean_file(f: &File) -> Result<File> {
    if !is_id(&f.artifact_id) {
        return Err(Error::Invalid(say!(
            "アーティファクトのファイル {path} の ID が正しくありません",
            path = f.path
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

pub fn read_file_from(
    path: &std::path::Path,
    id: &str,
    part: Option<&str>,
    file: &str,
) -> Result<Option<Vec<u8>>> {
    file_in(&read_only(path)?, id, part, file)
}

fn file_in(conn: &Connection, id: &str, part: Option<&str>, file: &str) -> Result<Option<Vec<u8>>> {
    served_file(conn, &shown_part(conn, id, part)?, file)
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

fn served_file(conn: &Connection, id: &str, file: &str) -> Result<Option<Vec<u8>>> {
    if let Some(own) = read_file(conn, id, file)? {
        return Ok(Some(own));
    }
    for (inside, _) in tree(conn, id)? {
        if let Some(found) = read_file(conn, &inside, file)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn held_files(conn: &Connection, holders: &[Id]) -> Result<Files> {
    let mut files: Files = Vec::new();
    for holder in holders {
        let mut stmt = conn.prepare_cached(
            "SELECT f.path, f.data FROM artifact_files f JOIN artifacts a \
             ON a.id = f.artifact_id WHERE a.id = ?1 COLLATE NOCASE ORDER BY f.path",
        )?;
        let rows = stmt.query_map(params![holder], |r| Ok((r.get(0)?, r.get(1)?)))?;
        for file in rows {
            let (path, data): (String, Vec<u8>) = file?;
            if !files.iter().any(|(known, _)| *known == path) {
                files.push((path, data));
            }
        }
    }
    Ok(files)
}

fn same_id(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

struct Brief {
    id: Id,
    title: String,
    kind: Kind,
    at: i64,
    made: Option<String>,
}

fn brief(conn: &Connection, id: &str) -> Result<Option<Brief>> {
    Ok(conn
        .prepare_cached(
            "SELECT id, title, kind, updated_at, CASE WHEN kind = 'composed' THEN body END \
             FROM artifacts WHERE id = ?1 COLLATE NOCASE",
        )?
        .query_row(params![id], |r| {
            let kind: String = r.get(2)?;
            Ok(Brief {
                id: r.get(0)?,
                title: r.get(1)?,
                kind: Kind::parse(&kind).unwrap_or_default(),
                at: r.get(3)?,
                made: r.get(4)?,
            })
        })
        .optional()?)
}

type Inside = Vec<(Id, Option<i64>)>;

fn gather(conn: &Connection, root: &str, of: &Brief, found: &mut Inside) -> Result<()> {
    let made = of.made.as_deref().map(Composition::parse);
    let Some(Ok(made)) = made else {
        return Ok(());
    };
    for id in made.ids() {
        if same_id(id, root) || found.iter().any(|(known, _)| same_id(known, id)) {
            continue;
        }
        match brief(conn, id)? {
            Some(inside) => {
                found.push((inside.id.clone(), Some(inside.at)));
                gather(conn, root, &inside, found)?;
            }
            None => found.push((id.clone(), None)),
        }
    }
    Ok(())
}

fn tree(conn: &Connection, id: &str) -> Result<Inside> {
    let mut found = Vec::new();
    if let Some(root) = brief(conn, id)? {
        gather(conn, &root.id, &root, &mut found)?;
    }
    Ok(found)
}

fn clean_body(body: &str) -> Result<String> {
    let body = normalize(body);
    if body.len() > MAX_BODY_BYTES {
        return Err(Error::Invalid(say!(
            "アーティファクトの中身は {max} MB までです（今は {size} MB）",
            max = MAX_BODY_BYTES / (1024 * 1024),
            size = format!("{:.1}", body.len() as f64 / (1024. * 1024.))
        )));
    }
    Ok(body)
}

pub(crate) fn clean(a: &Artifact) -> Result<Artifact> {
    if !is_id(&a.id) {
        return Err(Error::Invalid(say!(
            "アーティファクト「{title}」の ID が正しくありません",
            title = a.title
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
    .ok_or_else(|| Error::NotFound(say!("アーティファクト"; "in").into()))
}

pub fn found_by(title: &str, task: Option<&str>, query: &str) -> bool {
    crate::chats::matches(query, &[title, task.unwrap_or_default()])
}

fn found(conn: &Connection, id: &str) -> Result<Option<Artifact>> {
    match read(conn, id) {
        Ok(artifact) => Ok(Some(artifact)),
        Err(Error::NotFound(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn page_from(path: &std::path::Path, id: &str) -> Result<String> {
    page_over(path, id, None)
}

fn part_ids(conn: &Connection, id: &str) -> Result<Vec<Id>> {
    let mut parts: Vec<Id> = Vec::new();
    let mut seen: Vec<Id> = Vec::new();
    let mut waiting = std::collections::VecDeque::from([id.to_owned()]);
    while let Some(next) = waiting.pop_front() {
        let Some(held) = brief(conn, &next)? else {
            continue;
        };
        if held.kind != Kind::Composed || seen.iter().any(|known| same_id(known, &held.id)) {
            continue;
        }
        seen.push(held.id);
        let Some(Ok(made)) = held.made.as_deref().map(Composition::parse) else {
            continue;
        };
        waiting.extend(made.ids().cloned());
        for part in made.parts {
            if !parts.iter().any(|known| same_id(known, &part.id)) {
                parts.push(part.id);
            }
        }
    }
    Ok(parts)
}

fn shown_part(conn: &Connection, id: &str, part: Option<&str>) -> Result<String> {
    let Some(part) = part else {
        return Ok(id.to_owned());
    };
    part_ids(conn, id)?
        .into_iter()
        .find(|held| same_id(held, part))
        .ok_or_else(|| Error::NotFound(say!("アーティファクト {id} の部品 {part}", id, part)))
}

fn read_only(path: &std::path::Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?)
}

pub fn page_over(path: &std::path::Path, id: &str, part: Option<&str>) -> Result<String> {
    page_in(&read_only(path)?, id, part)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editing {
    pub id: Id,
    pub title: String,
    pub kind: Kind,
    pub at: i64,
    pub whole: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrote {
    Blocks(Vec<crate::direct::Piece>),
    Html(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectEdit {
    pub id: Id,
    pub at: i64,
    pub wrote: Wrote,
}

pub fn editing_from(path: &std::path::Path, id: &str) -> Result<Editing> {
    editing_in(&read_only(path)?, id)
}

fn editing_in(conn: &Connection, id: &str) -> Result<Editing> {
    let shown = read(conn, id)?;
    Ok(Editing {
        whole: is_document(&shown.body),
        id: shown.id,
        title: shown.title,
        kind: shown.kind,
        at: shown.updated_at,
    })
}

pub fn direct_from(path: &std::path::Path, id: &str, part: Option<&str>) -> Result<String> {
    let conn = read_only(path)?;
    direct_in(&conn, &shown_part(&conn, id, part)?)
}

fn direct_in(conn: &Connection, id: &str) -> Result<String> {
    let shelf = |id: &str| found(conn, id);
    whole(&shelf, &read(conn, id)?, &mut Vec::new(), Views::Direct)
}

fn page_in(conn: &Connection, id: &str, part: Option<&str>) -> Result<String> {
    let id = shown_part(conn, id, part)?;
    let shelf = |id: &str| found(conn, id);
    let shown =
        shelf(&id)?.ok_or_else(|| Error::NotFound(say!("アーティファクト"; "in").into()))?;
    page(&shelf, &shown)
}

impl Store {
    pub fn artifact(&self, id: &str) -> Result<Artifact> {
        read(&self.conn, id).map_err(|error| match error {
            Error::NotFound(_) => self.missing(id, say!("アーティファクト"; "in")),
            error => error,
        })
    }

    pub fn artifacts(&self) -> Result<Vec<Info>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {INFO_COLUMNS} FROM artifacts ORDER BY updated_at DESC, id DESC"
        ))?;
        let rows = stmt.query_map([], info_from_row)?;
        let listed: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        self.know(listed.iter().map(|one| (&one.id, &one.title)));
        Ok(listed)
    }

    pub fn task_artifacts(&self, task: &str) -> Result<Vec<Info>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {INFO_COLUMNS} FROM artifacts WHERE task_id = ?1 ORDER BY created_at, id"
        ))?;
        let rows = stmt.query_map(params![task], info_from_row)?;
        let listed: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        self.know(listed.iter().map(|one| (&one.id, &one.title)));
        Ok(listed)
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
        let Some(own) = brief(&self.conn, id)? else {
            return Ok(None);
        };
        let mut inside = Vec::new();
        gather(&self.conn, &own.id, &own, &mut inside)?;
        Ok(Some(inside.iter().fold(own.at, |stamp, (_, at)| {
            stamp.wrapping_mul(31).wrapping_add(at.unwrap_or(0))
        })))
    }

    pub fn artifact_page(&self, id: &str) -> Result<String> {
        self.page_of(&self.artifact(id)?)
    }

    pub fn page_of(&self, artifact: &Artifact) -> Result<String> {
        page(&|id| found(&self.conn, id), artifact)
    }

    pub fn artifact_slots(&self, id: &str) -> Result<Vec<String>> {
        let artifact = self.artifact(id)?;
        let shelf = |id: &str| found(&self.conn, id);
        let html = document(&shelf, &artifact, &mut Vec::new(), Views::Served)?;
        let mut names = Vec::new();
        for slot in slots(&html) {
            if !names.contains(&slot.name) {
                names.push(slot.name);
            }
        }
        Ok(names)
    }

    pub fn artifact_frames(&self) -> Result<Vec<Frame>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT id, title, body FROM artifacts \
             WHERE kind = 'html' AND instr(lower(body), '<{SLOT}') > 0 \
             ORDER BY updated_at DESC, id DESC"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, Id>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut frames = Vec::new();
        for row in rows {
            let (id, title, body) = row?;
            let mut names = Vec::new();
            for slot in slots(&body) {
                if !names.contains(&slot.name) {
                    names.push(slot.name);
                }
            }
            if !names.is_empty() {
                frames.push(Frame {
                    id,
                    title,
                    slots: names,
                });
            }
        }
        Ok(frames)
    }

    pub fn artifact_parts(&self, id: &str) -> Result<Vec<(String, Artifact)>> {
        let shown = self.artifact(id)?;
        if shown.kind != Kind::Composed {
            return Ok(Vec::new());
        }
        let mut parts = Vec::new();
        for part in Composition::parse(&shown.body)?.parts {
            if let Some(found) = found(&self.conn, &part.id)? {
                parts.push((part.slot, found));
            }
        }
        Ok(parts)
    }

    pub fn artifact_has_part(&self, id: &str, part: &str) -> Result<bool> {
        Ok(part_ids(&self.conn, id)?
            .iter()
            .any(|held| same_id(held, part)))
    }

    pub fn artifact_part_page(&self, id: &str, part: &str) -> Result<String> {
        page_in(&self.conn, id, Some(part))
    }

    pub fn artifact_part_file(&self, id: &str, part: &str, path: &str) -> Result<Option<Vec<u8>>> {
        file_in(&self.conn, id, Some(part), path)
    }

    pub fn artifact_editing(&self, id: &str) -> Result<Editing> {
        editing_in(&self.conn, id)
    }

    pub fn artifact_direct_page(&self, id: &str) -> Result<String> {
        direct_in(&self.conn, id)
    }

    pub fn save_direct(&mut self, page: &str, edits: &[DirectEdit]) -> Result<Vec<Artifact>> {
        let mut patches: Vec<(Id, Patch)> = Vec::with_capacity(edits.len());
        for edit in edits {
            if !same_id(&edit.id, page) && !self.artifact_has_part(page, &edit.id)? {
                return Err(Error::Invalid(
                    say!("このページの部品ではないので、書けません").into(),
                ));
            }
            let now = self.artifact(&edit.id)?;
            if now.updated_at != edit.at {
                return Err(Error::Invalid(rewritten_while_writing(&now.title)));
            }
            let body = match (&edit.wrote, now.kind) {
                (Wrote::Blocks(pieces), Kind::Markdown) => {
                    crate::direct::rewritten(&now.body, pieces)?
                }
                (Wrote::Html(html), Kind::Html) => html.clone(),
                _ => {
                    return Err(Error::Invalid(say!(
                        "「{title}」は、ページの上では書き換えられません",
                        title = now.title
                    )))
                }
            };
            if body == now.body {
                continue;
            }
            let patch = Patch {
                body: Some(body),
                ..Default::default()
            };
            match patches.iter().find(|(id, _)| *id == now.id) {
                Some((_, held)) if held.body == patch.body => {}
                Some(_) => return Err(Error::Invalid(written_apart(&now.title))),
                None => patches.push((now.id, patch)),
            }
        }
        let patches: Vec<(&str, &Patch)> = patches
            .iter()
            .map(|(id, patch)| (id.as_str(), patch))
            .collect();
        self.update_artifacts(&patches)
    }

    pub fn artifact_served_file(&self, id: &str, path: &str) -> Result<Option<Vec<u8>>> {
        served_file(&self.conn, id, path)
    }

    pub fn artifact_download(&self, artifact: &Artifact) -> Result<(Artifact, Files)> {
        let mut holders = vec![artifact.id.clone()];
        if artifact.kind == Kind::Composed {
            let shown = Brief {
                id: artifact.id.clone(),
                title: artifact.title.clone(),
                kind: artifact.kind,
                at: artifact.updated_at,
                made: Some(artifact.body.clone()),
            };
            let mut inside = Vec::new();
            gather(&self.conn, &artifact.id, &shown, &mut inside)?;
            holders.extend(inside.into_iter().map(|(id, _)| id));
        }
        let mut files = held_files(&self.conn, &holders)?;
        let whole = match artifact.kind {
            Kind::Composed => {
                let beside = |id: &str| {
                    let mut holders = vec![id.to_owned()];
                    holders.extend(tree(&self.conn, id)?.into_iter().map(|(id, _)| id));
                    held_files(&self.conn, &holders)
                };
                let pack = Pack {
                    beside: &beside,
                    packed: std::cell::RefCell::new(Vec::new()),
                };
                let body = whole(
                    &|id| found(&self.conn, id),
                    artifact,
                    &mut Vec::new(),
                    Views::Packed(&pack, ""),
                )?;
                for (path, data) in pack.packed.into_inner() {
                    if !files.iter().any(|(known, _)| *known == path) {
                        files.push((path, data));
                    }
                }
                Artifact {
                    kind: Kind::Html,
                    body,
                    ..artifact.clone()
                }
            }
            Kind::Html | Kind::Markdown => artifact.clone(),
        };
        Ok((whole, files))
    }

    fn frame_of(&self, own: Option<&str>, id: &str) -> Result<Brief> {
        let found = self.inside(own, id)?;
        if found.kind == Kind::Markdown {
            return Err(Error::Invalid(say!(
                "フレームワークにできるのは html のアーティファクトです。「{title}」は markdown です",
                title = found.title
            )));
        }
        Ok(found)
    }

    fn fits(&self, frame: &Brief, slots: &[&str]) -> Result<()> {
        let names = self.artifact_slots(&frame.id)?;
        for slot in slots {
            if names.is_empty() {
                return Err(Error::Invalid(say!(
                    "フレームワーク「{title}」に <{slot}> がありません。部品を出す所に <{slot} name=\"{main}\"></{slot}> を書いてください",
                    title = frame.title,
                    slot = SLOT,
                    main = MAIN_SLOT
                )));
            }
            if !names.iter().any(|name| name == slot) {
                return Err(Error::Invalid(say!(
                    "フレームワーク「{title}」に slot「{slot}」がありません。slot は {slots} です",
                    title = frame.title,
                    slot,
                    slots = names.join(tell("・"))
                )));
            }
        }
        Ok(())
    }

    fn checked(&self, own: Option<&str>, body: &str) -> Result<String> {
        let mut made = Composition::parse(body)?;
        let mut frame = None;
        if let Some(id) = &made.frame {
            frame = Some(self.frame_of(own, id)?);
        }
        made.frame = frame.as_ref().map(|frame| frame.id.clone());
        for part in &mut made.parts {
            part.id = self.inside(own, &part.id)?.id;
        }
        if let Some(frame) = frame {
            let slots: Vec<&str> = made.parts.iter().map(|part| part.slot.as_str()).collect();
            self.fits(&frame, &slots)?;
        }
        Ok(made.body())
    }

    fn inside(&self, own: Option<&str>, id: &str) -> Result<Brief> {
        let found = brief(&self.conn, id)?
            .ok_or_else(|| Error::NotFound(say!("アーティファクト {id}", id)))?;
        let Some(own) = own else {
            return Ok(found);
        };
        let holds = same_id(&found.id, own)
            || tree(&self.conn, &found.id)?
                .iter()
                .any(|(inside, _)| same_id(inside, own));
        if holds {
            return Err(Error::Invalid(say!(
                "アーティファクト「{title}」は、このアーティファクトを中に持つので、部品やフレームワークにできません",
                title = found.title
            )));
        }
        Ok(found)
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

    pub fn create_framed_markdown(
        &mut self,
        task: Option<&str>,
        title: &str,
        text: &str,
        files: &[(String, Vec<u8>)],
        frame: &str,
    ) -> Result<(Artifact, Artifact)> {
        if let Some(id) = task {
            self.task(id)?;
        }
        let frame = self.frame_of(None, frame)?;
        self.fits(&frame, &[MAIN_SLOT])?;
        let now = now_ms();
        let part = Artifact {
            id: new_id(),
            task_id: None,
            title: clean_title(title),
            kind: Kind::Markdown,
            body: clean_body(text)?,
            created_at: now,
            updated_at: now,
        };
        let wired = Composition {
            frame: Some(frame.id),
            parts: vec![Part {
                slot: main_slot(),
                id: part.id.clone(),
            }],
        };
        let page = Artifact {
            id: new_id(),
            task_id: task.map(str::to_owned),
            title: part.title.clone(),
            kind: Kind::Composed,
            body: wired.body(),
            created_at: now,
            updated_at: now,
        };
        let files = files
            .iter()
            .map(|(path, data)| {
                clean_file(&File {
                    artifact_id: part.id.clone(),
                    path: path.clone(),
                    data: data.clone(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let tx = crate::store::writing(&mut self.conn)?;
        save(&tx, &part)?;
        save(&tx, &page)?;
        for file in &files {
            save_file(&tx, file)?;
        }
        history::seal(&tx, &self.actor, None)?;
        tx.commit()?;
        Ok((page, part))
    }

    pub fn create_artifact_with_files(
        &mut self,
        task: Option<&str>,
        title: &str,
        kind: Kind,
        body: &str,
        files: &[(String, Vec<u8>)],
    ) -> Result<Artifact> {
        self.create_artifact_with_id(new_id(), task, title, kind, body, files)
    }

    pub(crate) fn create_artifact_with_id(
        &mut self,
        id: Id,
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
        let body = clean_body(body)?;
        let artifact = Artifact {
            id,
            task_id: task.map(str::to_owned),
            title: clean_title(title),
            kind,
            body: match kind {
                Kind::Composed => self.checked(None, &body)?,
                Kind::Html | Kind::Markdown => body,
            },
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
        let tx = crate::store::writing(&mut self.conn)?;
        save(&tx, &artifact)?;
        for file in &files {
            save_file(&tx, file)?;
        }
        history::seal(&tx, &self.actor, None)?;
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
        let written = artifact.kind != before.kind || artifact.body != before.body;
        if artifact.kind == Kind::Composed && written {
            artifact.body = self.checked(Some(&artifact.id), &artifact.body)?;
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
                return Err(Error::NotFound(say!(
                    "アーティファクト「{title}」のファイル {path}",
                    title = artifact.title,
                    path
                )));
            }
            removes.push(path);
        }
        let files_change = patch.replace_files || !puts.is_empty() || !removes.is_empty();
        let same = artifact == before && !files_change;
        if !same {
            artifact.updated_at = now_ms().max(before.updated_at + 1);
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
        self.write_artifacts(patches, None)
    }

    fn write_artifacts(
        &mut self,
        patches: &[(&str, &Patch)],
        restored: Option<(&str, i64)>,
    ) -> Result<Vec<Artifact>> {
        let changes = patches
            .iter()
            .map(|(id, patch)| self.change(id, patch))
            .collect::<Result<Vec<_>>>()?;
        if changes.iter().any(|change| !change.same) {
            let tx = crate::store::writing(&mut self.conn)?;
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
            history::seal(&tx, &self.actor, restored)?;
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
            Error::NotFound(say!(
                "アーティファクト「{title}」のファイル {path}",
                title = artifact.title,
                path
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
            return Err(self.missing(id, say!("アーティファクト"; "in")));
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

pub fn markdown_html(source: &str) -> String {
    let options = ::markdown::Options::gfm();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ::markdown::to_html_with_options(source, &options)
    }))
    .ok()
    .and_then(|html| html.ok())
    .unwrap_or_else(|| format!("<pre>{}</pre>", escape(source)))
}

fn tag(lower: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = lower[from..].find(name).map(|at| from + at) {
        from = at + name.len();
        let ends = |c: char| c.is_whitespace() || c == '>' || c == '/';
        if lower[from..].chars().next().is_none_or(ends) {
            return Some(at);
        }
    }
    None
}

fn title_tag(title: &str) -> String {
    format!("<title>{}</title>", escape(title))
}

fn headed(body: &str, title: &str) -> String {
    let title = title_tag(title);
    let lower = body.to_ascii_lowercase();
    let place = ["<head", "<html", "<!doctype"]
        .iter()
        .find_map(|name| tag(&lower, name))
        .and_then(|at| Some(at + lower[at..].find('>')? + 1));
    match place {
        Some(at) => format!("{}{title}{}", &body[..at], &body[at..]),
        None => format!("<!doctype html><meta charset=\"utf-8\">{title}{body}"),
    }
}

fn html_page(artifact: &Artifact) -> String {
    match tag(&artifact.body.to_ascii_lowercase(), "<title") {
        Some(_) => artifact.body.clone(),
        None => headed(&artifact.body, &artifact.title),
    }
}

fn retitled(html: &str, title: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let inner = tag(&lower, "<title").and_then(|open| {
        let start = open + lower[open..].find('>')? + 1;
        let end = start + lower[start..].find("</title")?;
        Some((start, end))
    });
    match inner {
        Some((start, end)) => format!("{}{}{}", &html[..start], escape(title), &html[end..]),
        None => headed(html, title),
    }
}

fn shell(title: &str, inner: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         {title}<style>{MARKDOWN_STYLE}</style></head><body><main>{inner}</main></body></html>"
    )
}

pub const SLOT: &str = "malakt-slot";

struct Slot {
    start: usize,
    end: usize,
    inner: (usize, usize),
    name: String,
    paged: bool,
}

fn slot_attr(tag: &str, key: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(key).map(|at| from + at) {
        from = at + key.len();
        let leads = lower[..at]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        let Some(value) = tag[from..].trim_start().strip_prefix('=').filter(|_| leads) else {
            continue;
        };
        let value = value.trim_start();
        let found = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split(quote).next(),
            _ => value.split(|c: char| c.is_whitespace() || c == '/').next(),
        };
        return found.map(|found| found.trim().to_owned());
    }
    None
}

fn slot_name(tag: &str) -> String {
    match slot_attr(tag, "name") {
        Some(name) if !name.is_empty() => name,
        _ => main_slot(),
    }
}

pub const PAGED: &str = "page";

fn slot_paged(tag: &str) -> bool {
    slot_attr(tag, "as").is_some_and(|shown| shown.eq_ignore_ascii_case(PAGED))
}

fn slots(html: &str) -> Vec<Slot> {
    let lower = html.to_ascii_lowercase();
    let (open, close) = (format!("<{SLOT}"), format!("</{SLOT}"));
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = tag(&lower[from..], &open).map(|at| from + at) {
        let named = start + open.len();
        let Some(tag_end) = lower[named..].find('>').map(|at| named + at) else {
            break;
        };
        let tag = &html[named..tag_end];
        let body = tag_end + 1;
        let closed = match tag.trim_end().ends_with('/') {
            true => None,
            false => lower[body..].find(&close).map(|at| body + at),
        };
        let (inner, end) = match closed {
            Some(at) => {
                let end = lower[at..].find('>').map_or(lower.len(), |gt| at + gt + 1);
                ((body, at), end)
            }
            None => ((body, body), body),
        };
        let tag = tag.trim_end().trim_end_matches('/');
        found.push(Slot {
            start,
            end,
            inner,
            name: slot_name(tag),
            paged: slot_paged(tag),
        });
        from = end;
    }
    found
}

fn fill(frame: &str, parts: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(frame.len());
    let mut placed = vec![false; parts.len()];
    let mut at = 0;
    for slot in slots(frame) {
        out.push_str(&frame[at..slot.start]);
        let mut filled = false;
        for (ix, (name, html)) in parts.iter().enumerate() {
            if *name == slot.name {
                out.push_str(html);
                placed[ix] = true;
                filled = true;
            }
        }
        if !filled {
            out.push_str(&frame[slot.inner.0..slot.inner.1]);
        }
        at = slot.end;
    }
    out.push_str(&frame[at..]);
    let left: String = parts
        .iter()
        .zip(&placed)
        .filter(|(_, placed)| !**placed)
        .map(|((_, html), _)| html.as_str())
        .collect();
    if !left.is_empty() {
        let end = out
            .to_ascii_lowercase()
            .rfind("</body")
            .unwrap_or(out.len());
        out.insert_str(end, &left);
    }
    out
}

type Shelf<'a> = &'a dyn Fn(&str) -> Result<Option<Artifact>>;

fn note(text: &str) -> String {
    format!("<p><em>{}</em></p>", escape(text))
}

fn inner(shelf: Shelf, id: &str, above: &[Id]) -> Result<std::result::Result<Artifact, String>> {
    if above.iter().any(|up| same_id(up, id)) {
        return Ok(Err(note(&say!(
            "アーティファクト {id} は、自分の中には出せません",
            id
        ))));
    }
    Ok(shelf(id)?.ok_or_else(|| note(&say!("アーティファクト {id} が見つかりません", id))))
}

pub const PART_PATH: &str = "/.part/";
pub const DIRECT_PART_PATH: &str = "/.direct-part/";

pub fn part_path(id: &str) -> String {
    format!("{PART_PATH}{}/", id.to_ascii_lowercase())
}

pub fn direct_part_path(id: &str) -> String {
    format!("{DIRECT_PART_PATH}{}/", id.to_ascii_lowercase())
}

pub const PACKED_PARTS: &str = "part/";
pub const PACKED_PAGE: &str = "index.html";

struct Pack<'a> {
    beside: &'a dyn Fn(&str) -> Result<Files>,
    packed: std::cell::RefCell<Files>,
}

#[derive(Clone, Copy)]
enum Views<'a> {
    Served,
    Direct,
    Packed(&'a Pack<'a>, &'a str),
}

const VIEW_STYLE: &str = "border:0;width:100%;height:100%;display:block";

fn view(shelf: Shelf, part: &Artifact, above: &mut Vec<Id>, views: Views) -> Result<String> {
    let source = match views {
        Views::Direct if part.kind == Kind::Html => format!(
            "sandbox=\"allow-same-origin\" src=\"{}\" {EDITED}=\"{}\" data-kind=\"html\" data-at=\"{}\" data-whole=\"{}\"",
            direct_part_path(&part.id),
            part.id,
            part.updated_at,
            is_document(&part.body)
        ),
        Views::Served | Views::Direct => format!("src=\"{}\"", part_path(&part.id)),
        Views::Packed(pack, under) => {
            let beside = (pack.beside)(&part.id)?;
            let folder = format!("{PACKED_PARTS}{}/", part.id.to_ascii_lowercase());
            if beside.is_empty() {
                format!("srcdoc=\"{}\"", escape(&whole(shelf, part, above, views)?))
            } else {
                let held = format!("{under}{folder}");
                let page = whole(shelf, part, above, Views::Packed(pack, &held))?;
                let mut packed = pack.packed.borrow_mut();
                packed.push((format!("{held}{PACKED_PAGE}"), page.into_bytes()));
                packed.extend(
                    beside
                        .into_iter()
                        .map(|(path, data)| (format!("{held}{path}"), data)),
                );
                format!("src=\"{folder}{PACKED_PAGE}\"")
            }
        }
    };
    Ok(format!(
        "<iframe {source} data-malakt-part=\"{}\" title=\"{}\" style=\"{VIEW_STYLE}\"></iframe>",
        part.id,
        escape(&part.title)
    ))
}

pub const EDITED: &str = "data-malakt-edit";

fn is_document(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    ["<!doctype", "<html", "<head", "<body"]
        .iter()
        .any(|name| tag(&lower, name).is_some())
}

fn editable(views: Views, part: &Artifact) -> Option<String> {
    let inner = match (views, part.kind) {
        (Views::Direct, Kind::Markdown) => crate::direct::editable(&part.body)?,
        (Views::Direct, Kind::Html) if !is_document(&part.body) => part.body.clone(),
        _ => return None,
    };
    Some(format!(
        "<div {EDITED}=\"{}\" data-kind=\"{}\" data-at=\"{}\">{inner}</div>",
        part.id,
        part.kind.as_str(),
        part.updated_at
    ))
}

fn direct_html(artifact: &Artifact) -> String {
    if is_document(&artifact.body) {
        artifact.body.clone()
    } else {
        format!("<!doctype html><meta charset=\"utf-8\">{}", artifact.body)
    }
}

fn fragment(
    shelf: Shelf,
    artifact: &Artifact,
    above: &mut Vec<Id>,
    views: Views,
) -> Result<String> {
    Ok(match artifact.kind {
        Kind::Html => artifact.body.clone(),
        Kind::Markdown => markdown_html(&artifact.body),
        Kind::Composed => composed(shelf, artifact, above, views)?,
    })
}

fn document(
    shelf: Shelf,
    artifact: &Artifact,
    above: &mut Vec<Id>,
    views: Views,
) -> Result<String> {
    Ok(match artifact.kind {
        Kind::Markdown => shell("", &markdown_html(&artifact.body)),
        Kind::Html | Kind::Composed => fragment(shelf, artifact, above, views)?,
    })
}

fn composed(
    shelf: Shelf,
    artifact: &Artifact,
    above: &mut Vec<Id>,
    views: Views,
) -> Result<String> {
    let made = Composition::parse(&artifact.body)?;
    above.push(artifact.id.clone());
    let frame = match &made.frame {
        None => Err(String::new()),
        Some(id) => match inner(shelf, id, above)? {
            Ok(frame) => Ok(document(shelf, &frame, above, views)?),
            Err(lost) => Err(lost),
        },
    };
    let paged: Vec<String> = match &frame {
        Ok(frame) => slots(frame)
            .into_iter()
            .filter(|slot| slot.paged)
            .map(|slot| slot.name)
            .collect(),
        Err(_) => Vec::new(),
    };
    let mut parts = Vec::with_capacity(made.parts.len());
    for part in &made.parts {
        let html = match inner(shelf, &part.id, above)? {
            Ok(found)
                if paged.contains(&part.slot)
                    || (matches!(views, Views::Direct)
                        && found.kind == Kind::Html
                        && is_document(&found.body)) =>
            {
                view(shelf, &found, above, views)?
            }
            Ok(found) => match editable(views, &found) {
                Some(html) => html,
                None => fragment(shelf, &found, above, views)?,
            },
            Err(lost) => lost,
        };
        parts.push((part.slot.as_str(), html));
    }
    above.pop();
    Ok(match frame {
        Ok(frame) => fill(&frame, &parts),
        Err(lost) => {
            let all: String = parts.into_iter().map(|(_, html)| html).collect();
            shell("", &format!("{lost}{all}"))
        }
    })
}

fn whole(shelf: Shelf, artifact: &Artifact, above: &mut Vec<Id>, views: Views) -> Result<String> {
    Ok(match artifact.kind {
        Kind::Markdown => shell(
            &title_tag(&artifact.title),
            &editable(views, artifact).unwrap_or_else(|| markdown_html(&artifact.body)),
        ),
        Kind::Html if matches!(views, Views::Direct) => direct_html(artifact),
        Kind::Html => html_page(artifact),
        Kind::Composed => retitled(&composed(shelf, artifact, above, views)?, &artifact.title),
    })
}

fn page(shelf: Shelf, artifact: &Artifact) -> Result<String> {
    whole(shelf, artifact, &mut Vec::new(), Views::Served)
}

pub fn file_text(artifact: &Artifact) -> String {
    match artifact.kind {
        Kind::Html => html_page(artifact),
        Kind::Markdown | Kind::Composed => artifact.body.clone(),
    }
}

pub fn bundle(artifact: &Artifact, files: &Files) -> Result<Vec<u8>> {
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

fn written_apart(title: &str) -> String {
    say!(
        "「{title}」が、このページの 2 か所で別々に書き換えられています。片方だけを書き換えてください",
        title
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_finds_an_artifact_by_its_title_or_its_task() {
        assert_eq!(
            ["Q7X", "k8v", "zzz", ""].map(|query| found_by("q7xk2mvp", Some("k8vz2qpa"), query)),
            [true, true, false, true]
        );
    }

    fn task(store: &mut Store) -> crate::Task {
        let draft = crate::TaskDraft::titled("種族");
        store.create_task(None, &draft).unwrap()
    }

    fn page(artifact: &Artifact) -> String {
        super::page(&|_| Ok(None), artifact).unwrap()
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

    fn wired(frame: Option<&str>, parts: &[(&str, &str)]) -> String {
        Composition {
            frame: frame.map(str::to_owned),
            parts: parts
                .iter()
                .map(|(slot, id)| Part {
                    slot: (*slot).to_owned(),
                    id: (*id).to_owned(),
                })
                .collect(),
        }
        .body()
    }

    const FRAME: &str = "<!doctype html><html><head><title>h3nd8wzr</title></head><body>\
        <header><malakt-slot name=\"side\">どこで生れたか</malakt-slot></header>\
        <article><malakt-slot></malakt-slot></article></body></html>";

    #[test]
    fn a_composed_artifact_shows_its_parts_in_the_slots_of_its_frame() {
        let mut store = Store::open_in_memory().unwrap();
        let frame = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, FRAME)
            .unwrap();
        let text = store
            .create_artifact(None, "w3n8c5rd", Kind::Markdown, "# 吾輩は猫である。")
            .unwrap();
        let more = store
            .create_artifact(None, "t6rc1vbn", Kind::Html, "<p>名前はまだ無い。</p>")
            .unwrap();
        let body = wired(
            Some(&frame.id.to_lowercase()),
            &[("main", &text.id), ("", &more.id)],
        );

        let made = store
            .create_artifact(None, "p5tj2xnc", Kind::Composed, &body)
            .unwrap();

        assert_eq!(
            made.body,
            wired(Some(&frame.id), &[("main", &text.id), ("main", &more.id)])
        );
        assert_eq!(store.artifact_slots(&frame.id).unwrap(), ["side", "main"]);
        assert_eq!(
            store.artifact_page(&made.id).unwrap(),
            "<!doctype html><html><head><title>p5tj2xnc</title></head><body>\
             <header>どこで生れたか</header>\
             <article><h1>吾輩は猫である。</h1><p>名前はまだ無い。</p></article></body></html>"
        );
        assert_eq!(store.artifact_page(&frame.id).unwrap(), FRAME);
        assert_eq!(file_text(&made), made.body);
        assert_eq!(made.kind.extension(), "json");
    }

    #[test]
    fn frameworks_are_the_html_artifacts_with_a_slot() {
        let mut store = Store::open_in_memory().unwrap();
        let html = Kind::Html;
        let plain = store
            .create_artifact(None, "k3vn8rtc", html, "<p>何でも薄暗い</p>")
            .unwrap();
        let text = store
            .create_artifact(None, "w3n8c5rd", Kind::Markdown, "<malakt-slot>")
            .unwrap();
        let one = store
            .create_artifact(None, "q7xk2mvp", html, "<MALAKT-SLOT></MALAKT-SLOT>")
            .unwrap();
        crate::model::later::pass_ms(2);
        let two = "<malakt-slot name=\"side\"/><malakt-slot name=\"main\"/><malakt-slot/>";
        let two = store.create_artifact(None, "t6rc1vbn", html, two).unwrap();
        let frames = store.artifact_frames().unwrap();
        assert_eq!(
            frames,
            [
                Frame {
                    id: two.id.clone(),
                    title: "t6rc1vbn".into(),
                    slots: vec!["side".into(), "main".into()],
                },
                Frame {
                    id: one.id.clone(),
                    title: "q7xk2mvp".into(),
                    slots: vec!["main".into()],
                },
            ]
        );
        assert!(frames
            .iter()
            .all(|frame| frame.id != plain.id && frame.id != text.id));
    }

    #[test]
    fn markdown_is_made_inside_a_framework_in_one_step_and_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let task = task(&mut store);
        let layout = "<article><malakt-slot></malakt-slot></article>";
        let frame = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, layout)
            .unwrap();
        let files = [("y9fz3wqd.txt".to_owned(), b"w8dz".to_vec())];
        let (shown, text) = store
            .create_framed_markdown(
                Some(&task.id),
                "w3n8c5rd",
                "# 吾輩は猫である。",
                &files,
                &frame.id,
            )
            .unwrap();
        assert_eq!(shown.kind, Kind::Composed);
        assert_eq!(shown.task_id.as_deref(), Some(task.id.as_str()));
        assert_eq!(
            (text.kind, text.task_id.as_deref(), text.title.as_str()),
            (Kind::Markdown, None, "w3n8c5rd")
        );
        assert_eq!(shown.body, wired(Some(&frame.id), &[("main", &text.id)]));
        assert_eq!(
            store.artifact_parts(&shown.id).unwrap(),
            [("main".to_owned(), text.clone())]
        );
        assert_eq!(store.artifact_parts(&text.id).unwrap(), []);
        assert!(store.artifact_has_part(&shown.id, &text.id).unwrap());
        assert!(!store.artifact_has_part(&shown.id, &frame.id).unwrap());
        assert!(!store.artifact_has_part(&text.id, &shown.id).unwrap());
        assert_eq!(
            store
                .artifact_served_file(&shown.id, "y9fz3wqd.txt")
                .unwrap(),
            Some(b"w8dz".to_vec())
        );
        let page = store.artifact_page(&shown.id).unwrap();
        assert!(
            page.contains("<article><h1>吾輩は猫である。</h1></article>"),
            "{page}"
        );
        let before = store.artifacts().unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.artifacts().unwrap(), before);
        assert_eq!(store.artifact_page(&shown.id).unwrap(), page);

        let bare = store
            .create_artifact(None, "t6rc1vbn", Kind::Html, "<p>何でも薄暗い</p>")
            .unwrap();
        let refused = store
            .create_framed_markdown(None, "k3vn8rtc", "名前はまだ無い。", &[], &bare.id)
            .unwrap_err();
        assert!(refused.to_string().contains("<malakt-slot"), "{refused}");
        assert_eq!(store.artifacts().unwrap().len(), before.len() + 1);
        store
            .update_artifact(&bare.id, &patch_body("<main><malakt-slot/></main>"))
            .unwrap();
        let (fixed, _) = store
            .create_framed_markdown(None, "k3vn8rtc", "名前はまだ無い。", &[], &bare.id)
            .unwrap();
        assert!(store
            .artifact_page(&fixed.id)
            .unwrap()
            .contains("<main><p>名前はまだ無い。</p></main>"));
    }

    #[test]
    fn a_part_shows_as_its_own_page_where_the_slot_asks_for_a_page() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let layout = "<body><nav><malakt-slot name=\"side\"></malakt-slot></nav>\
            <malakt-slot name=\"main\" AS='Page'></malakt-slot></body>";
        let frame = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, layout)
            .unwrap();
        let game = store
            .create_artifact_with_files(
                None,
                "w3n\"8c5rd",
                Kind::Html,
                "<canvas id=\"a\"></canvas>",
                &[("y9fz3wqd.js".into(), b"let a = 1;".to_vec())],
            )
            .unwrap();
        let text = store
            .create_artifact(None, "t6rc1vbn", Kind::Markdown, "吾輩は猫である。")
            .unwrap();
        let body = wired(Some(&frame.id), &[("main", &game.id), ("side", &text.id)]);
        let made = store
            .create_artifact(None, "p5tj2xnc", Kind::Composed, &body)
            .unwrap();

        let beside = part_path(&game.id);
        assert_eq!(beside, format!("/.part/{}/", game.id.to_lowercase()));
        let view = format!(
            "<iframe src=\"{beside}\" data-malakt-part=\"{}\" title=\"w3n&quot;8c5rd\" \
             style=\"border:0;width:100%;height:100%;display:block\"></iframe>",
            game.id
        );
        assert_eq!(
            store.artifact_page(&made.id).unwrap(),
            format!(
                "<!doctype html><meta charset=\"utf-8\"><title>p5tj2xnc</title>\
                 <body><nav><p>吾輩は猫である。</p></nav>{view}</body>"
            )
        );
        let alone = store.artifact_page(&game.id).unwrap();
        assert_eq!(store.artifact_part_page(&made.id, &game.id).unwrap(), alone);
        assert_eq!(
            page_over(&path, &made.id, Some(&game.id.to_lowercase())).unwrap(),
            alone
        );
        assert_eq!(
            read_file_from(&path, &made.id, Some(&game.id), "y9fz3wqd.js").unwrap(),
            Some(b"let a = 1;".to_vec())
        );
        assert_eq!(
            store
                .artifact_part_file(&made.id, &game.id, "y9fz3wqd.js")
                .unwrap(),
            Some(b"let a = 1;".to_vec())
        );
        assert!(store.artifact_has_part(&made.id, &game.id).unwrap());
        for outside in [&frame.id, &made.id] {
            assert!(!store.artifact_has_part(&made.id, outside).unwrap());
            assert!(matches!(
                store.artifact_part_page(&made.id, outside),
                Err(Error::NotFound(_))
            ));
        }

        let (file, files) = store.artifact_download(&made).unwrap();
        let folder = format!("part/{}/", game.id.to_lowercase());
        assert!(
            file.body.contains(&format!(
                "<iframe src=\"{folder}index.html\" data-malakt-part="
            )),
            "{}",
            file.body
        );
        assert!(!file.body.contains(PART_PATH), "{}", file.body);
        assert_eq!(
            files,
            [
                ("y9fz3wqd.js".to_owned(), b"let a = 1;".to_vec()),
                (format!("{folder}index.html"), alone.into_bytes()),
                (format!("{folder}y9fz3wqd.js"), b"let a = 1;".to_vec()),
            ]
        );
    }

    #[test]
    fn a_downloaded_page_keeps_the_files_of_a_part_shown_as_a_page_apart() {
        let mut store = Store::open_in_memory().unwrap();
        let layout = "<body><script src=\"app.js\"></script>\
            <malakt-slot name=\"main\" as=\"page\"></malakt-slot>\
            <malakt-slot name=\"side\" as=\"page\"></malakt-slot></body>";
        let frame = store
            .create_artifact_with_files(
                None,
                "q7xk2mvp",
                Kind::Html,
                layout,
                &[("app.js".into(), b"let a = 1;".to_vec())],
            )
            .unwrap();
        let game = store
            .create_artifact_with_files(
                None,
                "w3n8c5rd",
                Kind::Html,
                "<script src=\"app.js\"></script>",
                &[("app.js".into(), b"let b = 2;".to_vec())],
            )
            .unwrap();
        let text = store
            .create_artifact(None, "t6rc1vbn", Kind::Markdown, "吾輩は猫である。")
            .unwrap();
        let body = wired(Some(&frame.id), &[("main", &game.id), ("side", &text.id)]);
        let made = store
            .create_artifact(None, "p5tj2xnc", Kind::Composed, &body)
            .unwrap();

        let (file, files) = store.artifact_download(&made).unwrap();
        let folder = format!("{PACKED_PARTS}{}/", game.id.to_lowercase());
        let beside = store.artifact_page(&game.id).unwrap();
        assert_eq!(
            files,
            [
                ("app.js".to_owned(), b"let a = 1;".to_vec()),
                (format!("{folder}{PACKED_PAGE}"), beside.into_bytes()),
                (format!("{folder}app.js"), b"let b = 2;".to_vec()),
            ]
        );
        assert!(
            file.body
                .contains(&format!("<iframe src=\"{folder}{PACKED_PAGE}\"")),
            "{}",
            file.body
        );
        let alone = store.artifact_page(&text.id).unwrap();
        assert!(
            file.body
                .contains(&format!("<iframe srcdoc=\"{}\"", escape(&alone))),
            "{}",
            file.body
        );

        let zipped = bundle(&file, &files).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zipped)).unwrap();
        let mut read = |name: &str| {
            use std::io::Read;
            let mut text = String::new();
            archive
                .by_name(name)
                .unwrap()
                .read_to_string(&mut text)
                .unwrap();
            text
        };
        assert_eq!(read("app.js"), "let a = 1;");
        assert_eq!(read(&format!("{folder}app.js")), "let b = 2;");
    }

    #[test]
    fn a_composed_artifact_without_a_frame_is_one_document_of_its_parts() {
        let mut store = Store::open_in_memory().unwrap();
        let first = store
            .create_artifact(None, "w3n8c5rd", Kind::Markdown, "# 吾輩は猫である。")
            .unwrap();
        let second = store
            .create_artifact(None, "t6rc1vbn", Kind::Markdown, "名前はまだ無い。")
            .unwrap();
        let made = store
            .create_artifact(
                None,
                "p5tj2xnc",
                Kind::Composed,
                &wired(None, &[("main", &first.id), ("main", &second.id)]),
            )
            .unwrap();

        let page = store.artifact_page(&made.id).unwrap();

        assert!(page.contains("<title>p5tj2xnc</title>"), "{page}");
        assert!(
            page.contains("<main><h1>吾輩は猫である。</h1><p>名前はまだ無い。</p></main>"),
            "{page}"
        );
        assert!(store.artifact_slots(&made.id).unwrap().is_empty());
    }

    #[test]
    fn a_composed_page_follows_what_is_inside_it() {
        let mut store = Store::open_in_memory().unwrap();
        let frame = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, FRAME)
            .unwrap();
        let text = store
            .create_artifact(None, "w3n8c5rd", Kind::Markdown, "# 吾輩は猫である。")
            .unwrap();
        let other = store
            .create_artifact(None, "t6rc1vbn", Kind::Markdown, "何でも薄暗い")
            .unwrap();
        let made = store
            .create_artifact(
                None,
                "p5tj2xnc",
                Kind::Composed,
                &wired(Some(&frame.id), &[("main", &text.id)]),
            )
            .unwrap();
        let outer = store
            .create_artifact(
                None,
                "n4tb7xsc",
                Kind::Composed,
                &wired(None, &[("main", &made.id)]),
            )
            .unwrap();
        store.undo_mark().unwrap();
        let stamps = |store: &Store| {
            (
                store.artifact_stamp(&made.id).unwrap(),
                store.artifact_stamp(&outer.id.to_lowercase()).unwrap(),
            )
        };
        let start = stamps(&store);
        assert_eq!(
            store.artifact_stamp(&text.id).unwrap(),
            Some(text.updated_at)
        );

        store
            .update_artifact(&other.id, &patch_body("じめじめした所で"))
            .unwrap();
        store.undo_mark().unwrap();
        assert_eq!(stamps(&store), start);

        store
            .update_artifact(&text.id, &patch_body("# 名前はまだ無い。"))
            .unwrap();
        store.undo_mark().unwrap();
        let edited = stamps(&store);
        assert!(edited.0 != start.0 && edited.1 != start.1);
        let inside = "<article><h1>名前はまだ無い。</h1></article>";
        assert!(store.artifact_page(&made.id).unwrap().contains(inside));
        let whole = store.artifact_page(&outer.id).unwrap();
        assert!(whole.contains(inside) && whole.contains("<title>n4tb7xsc</title>"));

        store
            .update_artifact(
                &frame.id,
                &patch_body("<body><section><malakt-slot name=\"side\"/></section></body>"),
            )
            .unwrap();
        store.undo_mark().unwrap();
        let framed = stamps(&store);
        assert!(framed.0 != edited.0 && framed.1 != edited.1);
        assert_eq!(
            store.artifact_page(&made.id).unwrap(),
            "<!doctype html><meta charset=\"utf-8\"><title>p5tj2xnc</title>\
             <body><section></section><h1>名前はまだ無い。</h1></body>"
        );

        store.delete_artifact(&text.id).unwrap();
        store.undo_mark().unwrap();
        let gone = stamps(&store);
        assert!(gone.0 != framed.0 && gone.1 != framed.1);
        let lost = format!("アーティファクト {} が見つかりません", text.id);
        assert!(store.artifact_page(&made.id).unwrap().contains(&lost));
        assert!(store.undo().unwrap());
        assert_eq!(stamps(&store), framed);
        assert!(store
            .artifact_page(&outer.id)
            .unwrap()
            .contains("<h1>名前はまだ無い。</h1>"));
    }

    #[test]
    fn a_part_shown_in_two_places_is_saved_from_the_place_that_was_rewritten() {
        use crate::direct::Piece;
        let mut store = Store::open_in_memory().unwrap();
        let written = "名前はまだ無い。\n";
        let text = store
            .create_artifact(None, "w3n8c5rd", Kind::Markdown, written)
            .unwrap();
        let frame = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, FRAME)
            .unwrap();
        let made = store
            .create_artifact(
                None,
                "p5tj2xnc",
                Kind::Composed,
                &wired(Some(&frame.id), &[("main", &text.id), ("side", &text.id)]),
            )
            .unwrap();
        let shown = store.artifact_direct_page(&made.id).unwrap();
        let region = format!("data-malakt-edit=\"{}\"", text.id);
        assert_eq!(shown.matches(&region).count(), 2, "{shown}");

        let edit = |html: Option<&str>| DirectEdit {
            id: text.id.clone(),
            at: text.updated_at,
            wrote: Wrote::Blocks(vec![match html {
                Some(html) => Piece::Html(html.into()),
                None => Piece::Keep(0, written.len() - 1),
            }]),
        };
        let apart = [
            edit(Some("<p>どこで生れたか</p>")),
            edit(Some("<p>とんと見当がつかぬ</p>")),
        ];
        let Err(Error::Invalid(refused)) = store.save_direct(&made.id, &apart) else {
            panic!("何でも薄暗い");
        };
        assert_eq!(refused, written_apart(&text.title));
        assert_eq!(store.artifact(&text.id).unwrap(), text);

        let one = [edit(Some("<p>どこで生れたか</p>")), edit(None)];
        let saved = store.save_direct(&made.id, &one).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].body, "どこで生れたか\n");
        let alike = DirectEdit {
            at: saved[0].updated_at,
            wrote: Wrote::Blocks(vec![Piece::Html("<p>とんと見当がつかぬ</p>".into())]),
            id: text.id.clone(),
        };
        let saved = store
            .save_direct(&made.id, &[alike.clone(), alike])
            .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(
            store.artifact(&text.id).unwrap().body,
            "とんと見当がつかぬ\n"
        );
    }

    #[test]
    fn direct_editing_keeps_html_documents_and_framed_diagrams_with_their_own_parts() {
        let mut store = Store::open_in_memory().unwrap();
        let layout =
            "<malakt-slot></malakt-slot><malakt-slot name=\"side\" as=\"page\"></malakt-slot>";
        let frame = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, layout)
            .unwrap();
        let html = "<!doctype html><html><body><button>吾輩は猫である。</button></body></html>";
        let main = store
            .create_artifact(None, "w3n8c5rd", Kind::Html, html)
            .unwrap();
        let svg =
            r#"<svg><path d="M0 0L9 9"/><text x="3"><tspan>名前はまだ無い。</tspan></text></svg>"#;
        let side = store
            .create_artifact(None, "t6rc1vbn", Kind::Html, svg)
            .unwrap();
        let made = store
            .create_artifact(
                None,
                "p5tj2xnc",
                Kind::Composed,
                &wired(Some(&frame.id), &[("main", &main.id), ("side", &side.id)]),
            )
            .unwrap();
        let shown = store.artifact_direct_page(&made.id).unwrap();
        for (part, full) in [(&main, true), (&side, false)] {
            assert!(shown.contains(&format!(
                r#"<iframe sandbox="allow-same-origin" src="{}" data-malakt-edit="{}" data-kind="html" data-at="{}" data-whole="{full}""#,
                direct_part_path(&part.id), part.id, part.updated_at,
            )), "{shown}");
        }
        let changed = svg.replace("名前はまだ無い。", "どこで生れたか");
        let saved = store
            .save_direct(
                &made.id,
                &[DirectEdit {
                    id: side.id.clone(),
                    at: side.updated_at,
                    wrote: Wrote::Html(changed.clone()),
                }],
            )
            .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(store.artifact(&side.id).unwrap().body, changed);
        assert_eq!(store.artifact(&main.id).unwrap(), main);
        assert_eq!(store.artifact(&frame.id).unwrap(), frame);
        assert_eq!(store.artifact(&made.id).unwrap(), made);
        assert!(store
            .artifact_page(&made.id)
            .unwrap()
            .contains(&part_path(&side.id)));
    }

    #[test]
    fn a_page_is_rewritten_where_it_is_shown_and_saved_into_what_it_was_made_from() {
        use crate::direct::Piece;
        let mut store = Store::open_in_memory().unwrap();
        let written = "# 吾輩は猫である\n\n名前はまだ無い。\n";
        let text = store
            .create_artifact(None, "w3n8c5rd", Kind::Markdown, written)
            .unwrap();
        let side = store
            .create_artifact(None, "t6rc1vbn", Kind::Html, "<p>どこで生れたか</p>")
            .unwrap();
        let frame = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, FRAME)
            .unwrap();
        let made = store
            .create_artifact(
                None,
                "p5tj2xnc",
                Kind::Composed,
                &wired(Some(&frame.id), &[("main", &text.id), ("side", &side.id)]),
            )
            .unwrap();
        let line = written.find("名前").unwrap();
        let blocks = format!(
            "<h1 data-md=\"0-{}\">吾輩は猫である</h1>\n<p data-md=\"{line}-{}\">名前はまだ無い。</p>",
            line - 2,
            written.len() - 1
        );
        let region = |part: &Artifact, inner: &str| {
            format!(
                "<div data-malakt-edit=\"{}\" data-kind=\"{}\" data-at=\"{}\">{inner}</div>",
                part.id,
                part.kind.as_str(),
                part.updated_at
            )
        };

        let alone = store.artifact_direct_page(&text.id).unwrap();
        assert!(
            alone.contains(&format!("<main>{}</main>", region(&text, &blocks))),
            "{alone}"
        );
        assert!(!store.artifact_page(&text.id).unwrap().contains("data-md"));
        let shown = store.artifact_direct_page(&made.id).unwrap();
        assert!(
            shown.contains(&format!("<article>{}</article>", region(&text, &blocks))),
            "{shown}"
        );
        let beside = region(&side, "<p>どこで生れたか</p>");
        assert!(
            shown.contains(&format!("<header>{beside}</header>")),
            "{shown}"
        );
        assert_eq!(
            store.artifact_editing(&made.id).unwrap(),
            Editing {
                id: made.id.clone(),
                title: "p5tj2xnc".into(),
                kind: Kind::Composed,
                at: made.updated_at,
                whole: false,
            }
        );
        assert!(store.artifact_editing(&frame.id).unwrap().whole);
        assert_eq!(store.artifact_direct_page(&frame.id).unwrap(), FRAME);
        assert_eq!(
            store.artifact_direct_page(&side.id).unwrap(),
            "<!doctype html><meta charset=\"utf-8\"><p>どこで生れたか</p>"
        );

        let kept = vec![
            Piece::Keep(0, line - 2),
            Piece::Keep(line, written.len() - 1),
        ];
        let edit = |part: &Artifact, wrote: Wrote| DirectEdit {
            id: part.id.clone(),
            at: part.updated_at,
            wrote,
        };
        let untouched = [edit(&text, Wrote::Blocks(kept.clone()))];
        assert!(store.save_direct(&made.id, &untouched).unwrap().is_empty());
        assert_eq!(store.artifact(&text.id).unwrap(), text);

        let typed = vec![
            kept[0].clone(),
            Piece::Html("<p>名前は<b>まだ</b>無い。</p>".into()),
        ];
        let stale = DirectEdit {
            at: side.updated_at - 1,
            ..edit(&side, Wrote::Html("<p>とんと見当がつかぬ</p>".into()))
        };
        let both = [edit(&text, Wrote::Blocks(typed.clone())), stale.clone()];
        assert!(matches!(
            store.save_direct(&made.id, &both),
            Err(Error::Invalid(_))
        ));
        assert_eq!(store.artifact(&text.id).unwrap(), text);
        let elsewhere = [edit(&text, Wrote::Blocks(typed.clone()))];
        assert!(matches!(
            store.save_direct(&frame.id, &elsewhere),
            Err(Error::Invalid(_))
        ));
        assert_eq!(store.artifact(&text.id).unwrap(), text);

        store.undo_mark().unwrap();
        let fresh = DirectEdit {
            at: side.updated_at,
            ..stale
        };
        let both = [edit(&text, Wrote::Blocks(typed)), fresh];
        store.save_direct(&made.id, &both).unwrap();
        store.undo_mark().unwrap();
        assert_eq!(
            store.artifact(&text.id).unwrap().body,
            "# 吾輩は猫である\n\n名前は**まだ**無い。\n"
        );
        assert_eq!(
            store.artifact(&side.id).unwrap().body,
            "<p>とんと見当がつかぬ</p>"
        );
        let page = store.artifact_page(&made.id).unwrap();
        assert!(page.contains("<strong>まだ</strong>"), "{page}");
        assert!(
            page.contains("<header><p>とんと見当がつかぬ</p></header>"),
            "{page}"
        );
        assert!(store.undo().unwrap());
        assert_eq!(store.artifact(&text.id).unwrap().body, written);
        assert_eq!(
            store.artifact(&side.id).unwrap().body,
            "<p>どこで生れたか</p>"
        );

        let whole = edit(&frame, Wrote::Html(FRAME.replace("h3nd8wzr", "z3r8wq")));
        store.save_direct(&frame.id, &[whole]).unwrap();
        assert!(store.artifact(&frame.id).unwrap().body.contains("z3r8wq"));
    }

    #[test]
    fn a_composed_page_reads_the_files_of_its_frame_and_parts() {
        let mut store = Store::open_in_memory().unwrap();
        let frame = store
            .create_artifact_with_files(
                None,
                "q7xk2mvp",
                Kind::Html,
                FRAME,
                &[("assets/y9fz3wqd.css".into(), b"p{}".to_vec())],
            )
            .unwrap();
        let text = store
            .create_artifact_with_files(
                None,
                "w3n8c5rd",
                Kind::Markdown,
                "![](img/w2hd5qpe.png)",
                &[("img/w2hd5qpe.png".into(), vec![0x89, b'P', b'N', b'G'])],
            )
            .unwrap();
        let made = store
            .create_artifact_with_files(
                None,
                "p5tj2xnc",
                Kind::Composed,
                &wired(Some(&frame.id), &[("main", &text.id)]),
                &[("k3vn8rtc.json".into(), b"{}".to_vec())],
            )
            .unwrap();

        let served = |path: &str| store.artifact_served_file(&made.id, path).unwrap();
        assert_eq!(served("k3vn8rtc.json").as_deref(), Some(&b"{}"[..]));
        assert_eq!(served("assets/y9fz3wqd.css").as_deref(), Some(&b"p{}"[..]));
        assert_eq!(
            served("img/w2hd5qpe.png").as_deref(),
            Some(&[0x89, b'P', b'N', b'G'][..])
        );
        assert_eq!(served("t6rc1vbn.txt"), None);
        assert_eq!(
            store
                .artifact_served_file(&frame.id, "img/w2hd5qpe.png")
                .unwrap(),
            None
        );

        let (whole, files) = store.artifact_download(&made).unwrap();
        assert_eq!(whole.kind, Kind::Html);
        assert_eq!(whole.body, store.artifact_page(&made.id).unwrap());
        let names: Vec<&str> = files.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(
            names,
            ["k3vn8rtc.json", "assets/y9fz3wqd.css", "img/w2hd5qpe.png"]
        );
        let (alone, beside) = store.artifact_download(&text).unwrap();
        assert_eq!(alone, text);
        assert_eq!(beside.len(), 1);

        let unsaved = Artifact {
            body: wired(Some(&frame.id), &[]),
            ..made.clone()
        };
        let (draft, kept) = store.artifact_download(&unsaved).unwrap();
        assert!(draft.body.contains("どこで生れたか"), "{}", draft.body);
        let names: Vec<&str> = kept.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(names, ["k3vn8rtc.json", "assets/y9fz3wqd.css"]);
    }

    #[test]
    fn a_part_named_for_a_slot_the_frame_lacks_is_told_the_slots_and_fits_once_renamed() {
        let mut store = Store::open_in_memory().unwrap();
        let frame = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, FRAME)
            .unwrap();
        let text = store
            .create_artifact(None, "w3n8c5rd", Kind::Markdown, "# 吾輩は猫である。")
            .unwrap();
        let made = store
            .create_artifact(
                None,
                "p5tj2xnc",
                Kind::Composed,
                &wired(Some(&frame.id), &[("main", &text.id)]),
            )
            .unwrap();

        let told = store
            .update_artifact(
                &made.id,
                &patch_body(&wired(Some(&frame.id), &[("foot", &text.id)])),
            )
            .unwrap_err()
            .to_string();
        assert!(
            told.contains("slot「foot」") && told.contains("side・main"),
            "{told}"
        );
        assert_eq!(store.artifact(&made.id).unwrap(), made);

        store
            .update_artifact(
                &made.id,
                &patch_body(&wired(Some(&frame.id), &[("side", &text.id)])),
            )
            .unwrap();
        let page = store.artifact_page(&made.id).unwrap();
        assert!(page.contains("<header><h1>吾輩は猫である。</h1>"), "{page}");
    }

    #[test]
    fn composing_names_what_cannot_go_inside_and_takes_what_can() {
        let mut store = Store::open_in_memory().unwrap();
        let frame = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, FRAME)
            .unwrap();
        let text = store
            .create_artifact(None, "w3n8c5rd", Kind::Markdown, "# 吾輩は猫である。")
            .unwrap();
        let made = store
            .create_artifact(
                None,
                "p5tj2xnc",
                Kind::Composed,
                &wired(Some(&frame.id), &[("main", &text.id)]),
            )
            .unwrap();
        let outer = store
            .create_artifact(
                None,
                "n4tb7xsc",
                Kind::Composed,
                &wired(None, &[("main", &made.id)]),
            )
            .unwrap();
        let told = |store: &mut Store, body: String| {
            let told = store
                .update_artifact(&made.id, &patch_body(&body))
                .unwrap_err()
                .to_string();
            assert_eq!(store.artifact(&made.id).unwrap(), made);
            told
        };

        let plain = told(&mut store, wired(Some(&text.id), &[("main", &text.id)]));
        assert!(plain.contains("「w3n8c5rd」は markdown です"), "{plain}");
        let own = told(&mut store, wired(None, &[("main", &made.id)]));
        assert!(own.contains("「p5tj2xnc」"), "{own}");
        let around = told(&mut store, wired(None, &[("main", &outer.id)]));
        assert!(around.contains("「n4tb7xsc」"), "{around}");
        let lost = told(&mut store, wired(None, &[("main", "01NOSUCH")]));
        assert!(lost.contains("01NOSUCH"), "{lost}");
        let text_only = told(&mut store, "# 吾輩は猫である。".into());
        assert!(text_only.contains("frame と parts の JSON"), "{text_only}");

        let side = store
            .create_artifact(None, "t6rc1vbn", Kind::Html, "<p>名前はまだ無い。</p>")
            .unwrap();
        store
            .update_artifact(
                &made.id,
                &patch_body(&wired(
                    Some(&frame.id),
                    &[("main", &text.id), ("side", &side.id)],
                )),
            )
            .unwrap();
        let page = store.artifact_page(&outer.id).unwrap();
        assert!(
            page.contains("<header><p>名前はまだ無い。</p></header>")
                && page.contains("<article><h1>吾輩は猫である。</h1>"),
            "{page}"
        );
    }

    #[test]
    fn a_composed_artifact_survives_closing_and_an_export_reads_back() {
        let dir = std::env::temp_dir().join(format!("malakt-artifact-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("data.sqlite3");
        let (made, page, zip) = {
            let mut store = Store::open(&path).unwrap();
            let frame = store
                .create_artifact(None, "q7xk2mvp", Kind::Html, FRAME)
                .unwrap();
            let text = store
                .create_artifact(None, "w3n8c5rd", Kind::Markdown, "# 吾輩は猫である。")
                .unwrap();
            let made = store
                .create_artifact(
                    None,
                    "p5tj2xnc",
                    Kind::Composed,
                    &wired(Some(&frame.id), &[("main", &text.id)]),
                )
                .unwrap();
            let same = store.update_artifact(&made.id, &Patch::default()).unwrap();
            assert_eq!(same, made);
            let mut zip = std::io::Cursor::new(Vec::new());
            crate::archive::export(&store, &mut zip).unwrap();
            let page = store.artifact_page(&made.id).unwrap();
            (made, page, zip)
        };
        let store = Store::open(&path).unwrap();
        assert_eq!(store.artifact(&made.id).unwrap(), made);
        assert_eq!(page_from(&path, &made.id).unwrap(), page);
        assert!(page.contains("<h1>吾輩は猫である。</h1>"));
        drop(store);
        let mut other = Store::open_in_memory().unwrap();
        let mut zip = zip;
        zip.set_position(0);
        crate::archive::import(&mut other, zip).unwrap();
        assert_eq!(other.artifact(&made.id).unwrap(), made);
        assert_eq!(other.artifact_page(&made.id).unwrap(), page);
        let _ = std::fs::remove_dir_all(&dir);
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
        assert_eq!(
            page_from(&path, &made.id.to_lowercase()).unwrap(),
            store.artifact_page(&made.id).unwrap()
        );
        assert!(matches!(page_from(&path, "nope"), Err(Error::NotFound(_))));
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
        a.body = "<header>かっ</header>".into();
        assert_eq!(
            page(&a),
            "<!doctype html><meta charset=\"utf-8\"><title>かっ &lt;2026&gt;</title><header>かっ</header>"
        );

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

    #[test]
    fn every_kind_has_its_own_name_and_icon() {
        assert_eq!(
            Kind::ALL.map(|k| (k.label(), k.icon())),
            [
                ("HTML", "panels-top-left"),
                ("Markdown", "file-text"),
                ("組み合わせ", "layout-template"),
            ]
        );
    }
}
