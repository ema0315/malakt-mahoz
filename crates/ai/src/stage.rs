use malakt_words::say;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use malakt_core::artifact::Kind;
use malakt_core::Store;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

pub const TOOL: &str = crate::tools::STAGE_FILES;
pub const IMPORT: &str = crate::tools::IMPORT_STAGED;

const ARTIFACTS: &str = "artifacts";
const TASKS: &str = "tasks";
const ATTACHMENTS: &str = "attachments";
const INPUTS: &str = "inputs";
const TEXTS: &str = "texts";
const OVERWRITE: &str = "overwrite";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Input {
    pub text: String,
    pub files: Vec<PathBuf>,
}

#[derive(Default)]
struct Tally {
    written: usize,
    unchanged: usize,
}

type Stamp = (u64, u64);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Page {
    index: String,
    at: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    parts: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    files: BTreeMap<String, Stamp>,
    artifacts: BTreeMap<String, Page>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edit {
    id: String,
    at: i64,
    body: Option<String>,
    put: Vec<(String, Vec<u8>)>,
    gone: Vec<String>,
    seen: BTreeMap<String, Stamp>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cleared {
    pub removed: usize,
    pub kept: Vec<PathBuf>,
}

const ROOT: &str = "malakt-mahoz-staged";

#[cfg(unix)]
pub fn root(temp: &Path, profile: &str) -> PathBuf {
    let user = unsafe { libc::getuid() };
    temp.join(format!("{ROOT}-{user}{profile}"))
}

#[cfg(not(unix))]
pub fn root(temp: &Path, profile: &str) -> PathBuf {
    temp.join(format!("{ROOT}{profile}"))
}

pub fn scratch() -> PathBuf {
    root(&std::env::temp_dir(), "").join("tmp")
}

fn under(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let mut path = dir.to_path_buf();
    for part in name.split('/') {
        let mut parts = Path::new(part).components();
        let plain = matches!(
            (parts.next(), parts.next()),
            (Some(std::path::Component::Normal(_)), None)
        );
        if !plain {
            return Err(say!("{name} は、ファイルに書き出せない名前です", name));
        }
        path.push(part);
    }
    Ok(path)
}

pub fn folder(root: &Path, conversation: &str) -> PathBuf {
    root.join(malakt_core::attachment::clean_name(conversation))
}

pub fn wsl_form(path: &str) -> Option<String> {
    let mut chars = path.chars();
    let drive =
        matches!((chars.next(), chars.next()), (Some(d), Some(':')) if d.is_ascii_alphabetic());
    (drive || path.starts_with(r"\\")).then(|| malakt_term::drop::wsl_path(path))
}

fn place(path: &Path) -> Map<String, Value> {
    let text = path.display().to_string();
    let mut out = Map::new();
    if let Some(wsl) = wsl_form(&text) {
        out.insert("wsl_path".into(), json!(wsl));
    }
    out.insert("path".into(), json!(text));
    out
}

fn placed(path: &Path, more: Value) -> Value {
    let mut out = place(path);
    if let Value::Object(more) = more {
        out.extend(more);
    }
    Value::Object(out)
}

fn unwritable(path: &Path, error: std::io::Error) -> String {
    say!(
        "{path} に書き出せませんでした: {error}",
        path = path.display(),
        error
    )
}

fn unremovable(path: &Path, error: std::io::Error) -> String {
    say!(
        "{path} を消せませんでした: {error}",
        path = path.display(),
        error
    )
}

fn record_path(dir: &Path) -> PathBuf {
    let mut name = dir.file_name().unwrap_or_default().to_os_string();
    name.push(".json");
    dir.with_file_name(name)
}

fn recorded(dir: &Path) -> Record {
    std::fs::read(record_path(dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn record(dir: &Path, wrote: &Record) -> Result<(), String> {
    let path = record_path(dir);
    let bytes = serde_json::to_vec(wrote).map_err(|e| e.to_string())?;
    std::fs::write(&path, bytes).map_err(|e| unwritable(&path, e))
}

fn name_in(dir: &Path, path: &Path) -> Option<String> {
    let rest = path.strip_prefix(dir).ok()?;
    let parts: Vec<_> = rest
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    Some(parts.join("/"))
}

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    let at = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some((meta.len(), at.as_nanos() as u64))
}

fn as_written(path: &Path, at: Stamp) -> bool {
    stamp(path) == Some(at)
}

fn prune(dir: &Path) -> Result<bool, String> {
    let mut empty = true;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let inner = entry.file_type().is_ok_and(|kind| kind.is_dir());
        empty &= inner && prune(&entry.path())?;
    }
    if empty && dir.exists() {
        std::fs::remove_dir(dir).map_err(|e| unremovable(dir, e))?;
    }
    Ok(empty)
}

#[cfg(unix)]
fn keep_private(root: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root)
        .map_err(|e| unwritable(root, e))?;
    let meta = std::fs::symlink_metadata(root).map_err(|e| unwritable(root, e))?;
    if !meta.file_type().is_dir() {
        return Err(say!(
            "{path} はフォルダーではありません",
            path = root.display()
        ));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| unwritable(root, e))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn keep_private(root: &Path) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|e| unwritable(root, e))
}

fn put(path: &Path, bytes: &[u8], tally: &mut Tally) -> Result<(), String> {
    if path.is_dir() {
        prune(path)?;
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| unwritable(dir, e))?;
    }
    std::fs::write(path, bytes).map_err(|e| unwritable(path, e))?;
    tally.written += 1;
    Ok(())
}

fn ids<'a>(args: &'a Value, key: &str) -> Vec<&'a str> {
    args.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Write,
    List,
    Remove,
}

pub fn action(args: &Value) -> Result<Action, String> {
    match args.get("action").and_then(Value::as_str) {
        None | Some("write") => Ok(Action::Write),
        Some("list") => Ok(Action::List),
        Some("remove") => Ok(Action::Remove),
        Some(other) => Err(format!("action が正しくありません: {other}")),
    }
}

enum Body {
    Bytes(Vec<u8>),
    Stored { id: String, size: u64, hash: String },
}

impl Body {
    fn size(&self) -> u64 {
        match self {
            Body::Bytes(bytes) => bytes.len() as u64,
            Body::Stored { size, .. } => *size,
        }
    }

    fn is(&self, now: &[u8]) -> bool {
        match self {
            Body::Bytes(bytes) => bytes == now,
            Body::Stored { hash, .. } => malakt_core::attachment::hash_of(now) == *hash,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Free,
    Same,
    Changed,
}

pub struct Plan {
    dir: PathBuf,
    files: Vec<(PathBuf, Body)>,
    homes: Vec<PathBuf>,
    pages: Vec<(String, Page)>,
    overwrite: bool,
    report: Map<String, Value>,
}

pub struct Written {
    dir: PathBuf,
    tally: Tally,
    missing: Vec<(String, PathBuf)>,
    report: Map<String, Value>,
    wrote: Record,
    saved: Record,
}

fn lined(mut text: String) -> String {
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

fn body_name(kind: Kind, files: &[String]) -> String {
    let free = |name: &String| !files.iter().any(|file| file.eq_ignore_ascii_case(name));
    let extension = kind.extension();
    match kind {
        Kind::Html => malakt_core::artifact::INDEX.to_owned(),
        Kind::Markdown | Kind::Composed => std::iter::once(format!("index.{extension}"))
            .chain((1..).map(|n| format!("index-{n}.{extension}")))
            .find(free)
            .unwrap_or_default(),
    }
}

fn artifact(store: &Store, plan: &mut Plan, id: &str, out: &mut Vec<Value>) -> Result<(), String> {
    let core = |e: malakt_core::Error| e.to_string();
    let artifact = store.artifact(id).map_err(core)?;
    if plan.pages.iter().any(|(known, _)| *known == artifact.id) {
        return Ok(());
    }
    let home = under(&plan.dir.join(ARTIFACTS), &artifact.id)?;
    let mut files = Vec::new();
    for file in store.artifact_files(&artifact.id).map_err(core)? {
        let data = store
            .artifact_file(&artifact.id, &file.path)
            .map_err(core)?;
        plan.files
            .push((under(&home, &file.path)?, Body::Bytes(data)));
        files.push(file.path);
    }
    let index = &body_name(artifact.kind, &files);
    let mut entry = json!({
        "id": artifact.id,
        "title": artifact.title,
        "kind": artifact.kind.as_str(),
        "index": index,
        "files": files,
    });
    let parts: Vec<String> = match artifact.kind {
        Kind::Composed => malakt_core::artifact::Composition::parse(&artifact.body)
            .map_err(core)?
            .parts
            .into_iter()
            .map(|part| part.id)
            .collect(),
        Kind::Html | Kind::Markdown => Vec::new(),
    };
    if artifact.kind == Kind::Composed {
        entry["parts"] = json!(parts);
    }
    out.push(placed(&home, entry));
    plan.files.push((
        under(&home, index)?,
        Body::Bytes(artifact.body.into_bytes()),
    ));
    plan.homes.push(home);
    plan.pages.push((
        artifact.id,
        Page {
            index: index.clone(),
            at: artifact.updated_at,
            parts: parts.clone(),
        },
    ));
    for part in &parts {
        self::artifact(store, plan, part, out)?;
    }
    Ok(())
}

fn task(store: &mut Store, plan: &mut Plan, id: &str) -> Result<Value, String> {
    let read = crate::tools::execute(store, None, "get_task", &json!({"id": id}))?;
    let read: Value = serde_json::from_str(&read).map_err(|e| e.to_string())?;
    let text = lined(serde_json::to_string_pretty(&read).map_err(|e| e.to_string())?);
    let id = read["id"].as_str().unwrap_or(id);
    let path = under(&plan.dir.join(TASKS), &format!("{id}.json"))?;
    let out = placed(&path, json!({"id": id, "title": read["title"]}));
    plan.files.push((path, Body::Bytes(text.into_bytes())));
    Ok(out)
}

fn attachment(store: &Store, plan: &mut Plan, id: &str) -> Result<Value, String> {
    let found = store.attachment(id).map_err(|e| e.to_string())?;
    let name = malakt_core::attachment::clean_name(&found.name);
    let path = under(&plan.dir.join(ATTACHMENTS), &format!("{}/{name}", found.id))?;
    let out = placed(
        &path,
        json!({"id": found.id, "name": found.name, "task_id": found.task_id}),
    );
    plan.files.push((
        path,
        Body::Stored {
            id: found.id,
            size: found.size,
            hash: found.hash,
        },
    ));
    Ok(out)
}

fn input(plan: &mut Plan, number: usize, input: &Input) -> Value {
    let path = plan.dir.join(INPUTS).join(format!("{number}.md"));
    let attached: Vec<Value> = input
        .files
        .iter()
        .map(|file| Value::Object(place(file)))
        .collect();
    let out = placed(&path, json!({"attached": attached}));
    plan.files
        .push((path, Body::Bytes(lined(input.text.clone()).into_bytes())));
    out
}

fn text(plan: &mut Plan, entry: &Value) -> Result<Value, String> {
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .ok_or("texts の name が必要です")?;
    let content = entry
        .get("content")
        .and_then(Value::as_str)
        .ok_or("texts の content が必要です")?;
    let name = malakt_core::attachment::clean_name(name);
    let path = under(&plan.dir.join(TEXTS), &name)?;
    let out = placed(&path, json!({"name": name}));
    plan.files
        .push((path, Body::Bytes(content.as_bytes().to_vec())));
    Ok(out)
}

pub fn plan(store: &mut Store, dir: &Path, inputs: &[Input], args: &Value) -> Result<Plan, String> {
    let mut plan = Plan {
        dir: dir.to_path_buf(),
        files: Vec::new(),
        homes: Vec::new(),
        pages: Vec::new(),
        overwrite: args.get(OVERWRITE).and_then(Value::as_bool) == Some(true),
        report: Map::new(),
    };
    let mut artifacts = Vec::new();
    for id in ids(args, ARTIFACTS) {
        artifact(store, &mut plan, id, &mut artifacts)?;
    }
    let mut tasks = Vec::new();
    for id in ids(args, TASKS) {
        tasks.push(task(store, &mut plan, id)?);
    }
    let mut attachments = Vec::new();
    for id in ids(args, ATTACHMENTS) {
        attachments.push(attachment(store, &mut plan, id)?);
    }
    let wanted = args.get(INPUTS).and_then(Value::as_u64).unwrap_or(0) as usize;
    let skipped = inputs.len().saturating_sub(wanted);
    let mut said = Vec::new();
    for (at, entry) in inputs.iter().enumerate().skip(skipped) {
        said.push(input(&mut plan, at + 1, entry));
    }
    let mut texts = Vec::new();
    for entry in args
        .get(TEXTS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        texts.push(text(&mut plan, entry)?);
    }
    for (key, entries) in [
        (ARTIFACTS, artifacts),
        (TASKS, tasks),
        (ATTACHMENTS, attachments),
        (INPUTS, said),
        (TEXTS, texts),
    ] {
        if !entries.is_empty() {
            plan.report.insert(key.to_owned(), Value::Array(entries));
        }
    }
    if plan.report.is_empty() {
        return Err(format!(
            "書き出すものを {ARTIFACTS}・{TASKS}・{ATTACHMENTS}・{INPUTS}・{TEXTS} のどれかで渡してください"
        ));
    }
    Ok(plan)
}

pub fn skills_folder(root: &Path) -> PathBuf {
    folder(root, "skills")
}

pub fn write_skills(root: &Path, files: Vec<(PathBuf, String)>) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    let body = |text: String| Body::Bytes(lined(text).into_bytes());
    let plan = Plan {
        dir: skills_folder(root),
        files: files
            .into_iter()
            .map(|(at, text)| (at, body(text)))
            .collect(),
        homes: Vec::new(),
        pages: Vec::new(),
        overwrite: true,
        report: Map::new(),
    };
    plan.write().map(|_| ())
}

impl Plan {
    pub fn write(self) -> Result<Written, String> {
        if let Some(root) = self.dir.parent() {
            keep_private(root)?;
        }
        let saved = recorded(&self.dir);
        let mut written = Written {
            dir: self.dir,
            tally: Tally::default(),
            missing: Vec::new(),
            report: self.report,
            wrote: saved.clone(),
            saved,
        };
        let now: Vec<String> = self
            .files
            .iter()
            .filter_map(|(path, _)| name_in(&written.dir, path))
            .collect();
        let mut todo = Vec::new();
        let mut changed = Vec::new();
        for (path, body) in self.files {
            match written.held(&path, &body) {
                Held::Same => {
                    written.tally.unchanged += 1;
                    written.note(&path);
                }
                Held::Changed if !self.overwrite => changed.push(path.display().to_string()),
                Held::Free | Held::Changed => todo.push((path, body)),
            }
        }
        if !changed.is_empty() {
            return Err(format!(
                "CLI が書き換えたファイルがあるので、書き出しませんでした: {}。CLI の変更をアーティファクトに取り込むときは、{IMPORT} を呼んでください。アプリの今の中身で上書きするときは、{OVERWRITE} を true にして呼び直してください",
                changed.join("、")
            ));
        }
        written.drop_left(&self.homes, &now)?;
        written.wrote.artifacts.extend(self.pages);
        for (path, body) in todo {
            match body {
                Body::Bytes(bytes) => {
                    put(&path, &bytes, &mut written.tally)?;
                    written.note(&path);
                }
                Body::Stored { id, .. } => written.missing.push((id, path)),
            }
        }
        written.save()?;
        Ok(written)
    }
}

impl Written {
    pub fn missing(&self) -> Vec<String> {
        self.missing.iter().map(|(id, _)| id.clone()).collect()
    }

    fn note(&mut self, path: &Path) {
        if let (Some(name), Some(at)) = (name_in(&self.dir, path), stamp(path)) {
            self.wrote.files.insert(name, at);
        }
    }

    fn save(&mut self) -> Result<(), String> {
        if self.wrote != self.saved {
            record(&self.dir, &self.wrote)?;
            self.saved = self.wrote.clone();
        }
        Ok(())
    }

    fn held(&self, path: &Path, body: &Body) -> Held {
        let Ok(meta) = std::fs::metadata(path) else {
            return Held::Free;
        };
        if meta.is_dir() {
            let ours = files_in(path)
                .iter()
                .all(|(inner, _)| self.wrote_as_is(inner));
            return match ours {
                true => Held::Free,
                false => Held::Changed,
            };
        }
        if meta.len() == body.size() && std::fs::read(path).is_ok_and(|now| body.is(&now)) {
            return Held::Same;
        }
        match self.wrote_as_is(path) {
            true => Held::Free,
            false => Held::Changed,
        }
    }

    fn wrote_as_is(&self, path: &Path) -> bool {
        name_in(&self.dir, path)
            .and_then(|name| self.wrote.files.get(&name))
            .is_some_and(|at| as_written(path, *at))
    }

    fn drop_left(&mut self, homes: &[PathBuf], now: &[String]) -> Result<(), String> {
        for home in homes {
            let Some(inside) = name_in(&self.dir, home).map(|name| format!("{name}/")) else {
                continue;
            };
            let left: Vec<String> = self
                .wrote
                .files
                .keys()
                .filter(|name| name.starts_with(&inside) && !now.contains(name))
                .cloned()
                .collect();
            for name in &left {
                let (at, path) = (self.wrote.files.remove(name), under(&self.dir, name));
                if let (Some(at), Ok(path)) = (at, path) {
                    if as_written(&path, at) {
                        std::fs::remove_file(&path).map_err(|e| unremovable(&path, e))?;
                    }
                }
            }
            if !left.is_empty() {
                prune(home)?;
            }
        }
        Ok(())
    }

    pub fn finish(mut self, stored: Vec<Vec<u8>>) -> Result<Value, String> {
        for ((_, path), bytes) in std::mem::take(&mut self.missing).iter().zip(&stored) {
            put(path, bytes, &mut self.tally)?;
            self.note(path);
        }
        self.save()?;
        let mut all = place(&self.dir);
        all.insert("written".into(), json!(self.tally.written));
        all.insert("unchanged".into(), json!(self.tally.unchanged));
        all.extend(self.report);
        Ok(Value::Object(all))
    }
}

fn files_in(dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut found = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.metadata() {
                Ok(meta) if meta.is_dir() => dirs.push(path),
                Ok(meta) => found.push((path, meta.len())),
                Err(_) => {}
            }
        }
    }
    found.sort();
    found
}

pub fn list(dir: &Path) -> Value {
    let files: Vec<Value> = files_in(dir)
        .iter()
        .map(|(path, size)| placed(path, json!({"size": size})))
        .collect();
    placed(dir, json!({"files": files}))
}

pub fn clear(dir: &Path) -> Result<Cleared, String> {
    let mut removed = 0;
    for (name, at) in recorded(dir).files {
        let Ok(path) = under(dir, &name) else {
            continue;
        };
        if as_written(&path, at) {
            std::fs::remove_file(&path).map_err(|e| unremovable(&path, e))?;
            removed += 1;
        }
    }
    let record = record_path(dir);
    if record.exists() {
        std::fs::remove_file(&record).map_err(|e| unremovable(&record, e))?;
    }
    prune(dir)?;
    let kept = files_in(dir).into_iter().map(|(path, _)| path).collect();
    Ok(Cleared { removed, kept })
}

pub fn clear_all(root: &Path) -> Result<Cleared, String> {
    let mut all = Cleared::default();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .map(|path| match path.is_dir() {
            true => path,
            false => path.with_extension(""),
        })
        .collect();
    dirs.sort();
    dirs.dedup();
    for dir in dirs {
        let cleared = clear(&dir)?;
        all.removed += cleared.removed;
        all.kept.extend(cleared.kept);
    }
    prune(root)?;
    Ok(all)
}

pub fn remove(dir: &Path) -> Result<Value, String> {
    let cleared = clear(dir)?;
    let mut out = Map::new();
    out.insert("removed".into(), json!(cleared.removed));
    if !cleared.kept.is_empty() {
        let kept: Vec<Value> = cleared
            .kept
            .iter()
            .map(|path| Value::Object(place(path)))
            .collect();
        out.insert("kept".into(), Value::Array(kept));
    }
    Ok(Value::Object(out))
}

fn unreadable(path: &Path, error: impl std::fmt::Display) -> String {
    say!(
        "{path} を読めませんでした: {e}",
        path = path.display(),
        e = error
    )
}

fn every_file_in(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| unreadable(&dir, e))? {
            let path = entry.map_err(|e| unreadable(&dir, e))?.path();
            let kind = std::fs::symlink_metadata(&path).map_err(|e| unreadable(&path, e))?;
            if kind.file_type().is_symlink() {
                return Err(say!(
                    "リンクは取り込めません: {path}",
                    path = path.display()
                ));
            }
            match kind.is_dir() {
                true => dirs.push(path),
                false => found.push(path),
            }
        }
    }
    found.sort();
    Ok(found)
}

fn edit(dir: &Path, wrote: &Record, id: &str) -> Result<Edit, String> {
    let page = wrote
        .artifacts
        .get(id)
        .ok_or_else(|| say!("アーティファクト {id} は、この会話で書き出していません", id))?;
    let home = under(&dir.join(ARTIFACTS), id)?;
    let inside = format!("{ARTIFACTS}/{id}/");
    let mut found = Edit {
        id: id.to_owned(),
        at: page.at,
        ..Edit::default()
    };
    for path in every_file_in(&home)? {
        let Some(name) = name_in(&home, &path) else {
            continue;
        };
        let clean = name == page.index
            || malakt_core::artifact::clean_path(&name).is_ok_and(|clean| clean == name);
        if !clean || path.to_str().is_none() {
            return Err(say!(
                "この名前のファイルは取り込めません: {path}",
                path = path.display()
            ));
        }
        let now = stamp(&path).ok_or_else(|| unreadable(&path, say!("更新時刻")))?;
        let same = wrote.files.get(&format!("{inside}{name}")) == Some(&now);
        if !same {
            let bytes = std::fs::read(&path).map_err(|e| unreadable(&path, e))?;
            if name == page.index {
                let text = String::from_utf8(bytes).map_err(|e| unreadable(&path, e))?;
                found.body = Some(text);
            } else {
                found.put.push((name.clone(), bytes));
            }
        }
        found.seen.insert(name, now);
    }
    found.gone = wrote
        .files
        .keys()
        .filter_map(|name| name.strip_prefix(&inside))
        .filter(|name| *name != page.index && !found.seen.contains_key(*name))
        .map(str::to_owned)
        .collect();
    Ok(found)
}

pub fn edits(dir: &Path, args: &Value) -> Result<Vec<Edit>, String> {
    let wrote = recorded(dir);
    let mut all = ids(args, ARTIFACTS);
    if all.is_empty() {
        all = wrote.artifacts.keys().map(String::as_str).collect();
    }
    let mut at = 0;
    while at < all.len() {
        let parts = wrote
            .artifacts
            .get(all[at])
            .map(|page| page.parts.as_slice());
        for part in parts.unwrap_or_default() {
            if wrote.artifacts.contains_key(part) && !all.contains(&part.as_str()) {
                all.push(part);
            }
        }
        at += 1;
    }
    if all.is_empty() {
        return Err(format!(
            "この会話で書き出したアーティファクトがありません。先に {TOOL} で書き出してください"
        ));
    }
    all.into_iter().map(|id| edit(dir, &wrote, id)).collect()
}

pub fn apply(store: &mut Store, edits: &[Edit], args: &Value) -> Result<Value, String> {
    let core = |e: malakt_core::Error| e.to_string();
    let overwrite = args.get(OVERWRITE).and_then(Value::as_bool) == Some(true);
    let mut pages = Vec::new();
    let mut moved = Vec::new();
    for edit in edits {
        let page = store.artifact(&edit.id).map_err(core)?;
        let edited = edit.body.is_some() || !edit.put.is_empty() || !edit.gone.is_empty();
        if edited && page.updated_at != edit.at {
            moved.push(format!("「{}」", page.title));
        }
        pages.push((page, edited));
    }
    if !moved.is_empty() && !overwrite {
        return Err(format!(
            "書き出したあとで、アプリの中のアーティファクト{}が変わっているので、取り込みませんでした。CLI が変えたファイルで上書きするときは、{OVERWRITE} を true にして呼び直してください",
            moved.join("")
        ));
    }
    let mut patches = Vec::new();
    for (edit, (page, edited)) in edits.iter().zip(&pages) {
        if *edited {
            let kept: Vec<String> = store
                .artifact_files(&page.id)
                .map_err(core)?
                .into_iter()
                .map(|file| file.path)
                .collect();
            patches.push(malakt_core::artifact::Patch {
                body: edit.body.clone(),
                files: edit.put.clone(),
                remove_files: edit
                    .gone
                    .iter()
                    .filter(|name| kept.contains(name))
                    .cloned()
                    .collect(),
                ..Default::default()
            });
        }
    }
    let ids = pages
        .iter()
        .filter(|(_, edited)| *edited)
        .map(|(page, _)| page.id.as_str());
    let both: Vec<_> = ids.zip(&patches).collect();
    let mut saved = store.update_artifacts(&both).map_err(core)?.into_iter();
    let mut out = Vec::new();
    for (edit, (page, edited)) in edits.iter().zip(&pages) {
        let mut entry = json!({"id": page.id, "title": page.title, "imported": edited});
        let now = match edited {
            true => saved.next(),
            false => None,
        };
        if let Some(now) = now {
            let mut changed: Vec<&str> = edit.put.iter().map(|(name, _)| name.as_str()).collect();
            if edit.body.is_some() {
                changed.insert(0, "content");
            }
            entry["changed"] = json!(changed);
            entry["removed"] = json!(edit.gone);
            entry["updated_at"] = json!(now.updated_at);
        }
        out.push(entry);
    }
    Ok(json!({"artifacts": out}))
}

pub fn settle(dir: &Path, edits: &[Edit], applied: &Value) -> Result<(), String> {
    let mut wrote = recorded(dir);
    let saved = wrote.clone();
    for entry in applied["artifacts"].as_array().into_iter().flatten() {
        let (Some(id), Some(at)) = (entry["id"].as_str(), entry["updated_at"].as_i64()) else {
            continue;
        };
        let Some(edit) = edits.iter().find(|edit| edit.id == id) else {
            continue;
        };
        let inside = format!("{ARTIFACTS}/{id}/");
        wrote.files.retain(|name, _| !name.starts_with(&inside));
        for (name, seen) in &edit.seen {
            wrote.files.insert(format!("{inside}{name}"), *seen);
        }
        if let Some(page) = wrote.artifacts.get_mut(id) {
            page.at = at;
        }
    }
    if wrote != saved {
        record(dir, &wrote)?;
    }
    Ok(())
}

pub fn import_summary(args: &Value) -> String {
    match ids(args, ARTIFACTS).len() {
        0 => say!("CLI の変更をアーティファクトに取り込む").into(),
        count => say!("CLI の変更をアーティファクトに取り込む: {count} 件", count),
    }
}

pub fn summary(args: &Value) -> String {
    match action(args) {
        Ok(Action::List) => say!("書き出したファイルの一覧を取得").into(),
        Ok(Action::Remove) => say!("書き出したファイルを消す").into(),
        _ => {
            let count = [ARTIFACTS, TASKS, ATTACHMENTS, TEXTS]
                .iter()
                .map(|key| args.get(*key).and_then(Value::as_array).map_or(0, Vec::len))
                .sum::<usize>()
                + args.get(INPUTS).and_then(Value::as_u64).unwrap_or(0) as usize;
            say!("ファイルに書き出す: {count} 件", count)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_tool(store: &mut Store, name: &str, args: Value) -> Value {
        serde_json::from_str(&crate::tools::execute(store, None, name, &args).unwrap()).unwrap()
    }

    fn run(store: &mut Store, dir: &Path, inputs: &[Input], args: &Value) -> Result<Value, String> {
        match action(args)? {
            Action::Write => {
                let written = plan(store, dir, inputs, args)?.write()?;
                let stored = written
                    .missing()
                    .iter()
                    .map(|id| store.attachment_data(id).unwrap())
                    .collect();
                written.finish(stored)
            }
            Action::List => Ok(list(dir)),
            Action::Remove => remove(dir),
        }
    }

    fn read(path: &Value) -> String {
        std::fs::read_to_string(path.as_str().unwrap()).unwrap()
    }

    fn bring(store: &mut Store, dir: &Path, args: &Value) -> Result<Value, String> {
        let read = edits(dir, args)?;
        let applied = apply(store, &read, args)?;
        settle(dir, &read, &applied)?;
        Ok(applied)
    }

    fn home_of(out: &Value, at: usize) -> PathBuf {
        PathBuf::from(out["artifacts"][at]["path"].as_str().unwrap())
    }

    #[test]
    fn what_a_cli_changed_added_and_removed_in_a_staged_artifact_comes_into_the_artifact() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let page = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<p>吾輩は猫である。</p>",
            "files": [
                {"path": "assets/y9fz3wqd.js", "content": "let w2hd5qpe = 1;"},
                {"path": "h3nd8wzr.css", "content": "p{}"},
                {"path": "t6rc1vbn.txt", "content": "何でも薄暗い"},
            ]}),
        );
        let note = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "h3nd8wzr", "kind": "markdown", "content": "# 名前はまだ無い。"}),
        );
        let same = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "n4tb7xsc", "content": "<p>じめじめした所で</p>"}),
        );
        let args = json!({"artifacts": [page["id"], note["id"], same["id"]]});
        let out = run(&mut store, &dir, &[], &args).unwrap();
        let (home, memo) = (home_of(&out, 0), home_of(&out, 1));
        std::fs::write(home.join("index.html"), "<main>名前はまだ無い。</main>").unwrap();
        std::fs::write(home.join("assets/y9fz3wqd.js"), "let w2hd5qpe = 20;").unwrap();
        std::fs::remove_file(home.join("h3nd8wzr.css")).unwrap();
        std::fs::write(home.join("assets/p5tj2xnc.bin"), [0u8, 159, 146, 150]).unwrap();
        std::fs::write(
            memo.join("index.md"),
            "# どこで生れたかとんと見当がつかぬ。",
        )
        .unwrap();
        let before = store.artifact(same["id"].as_str().unwrap()).unwrap();

        let brought = bring(&mut store, &dir, &json!({})).unwrap();

        assert_eq!(
            brought["artifacts"][0],
            json!({
                "id": page["id"],
                "title": "q7xk2mvp",
                "imported": true,
                "changed": ["content", "assets/p5tj2xnc.bin", "assets/y9fz3wqd.js"],
                "removed": ["h3nd8wzr.css"],
                "updated_at": store.artifact(page["id"].as_str().unwrap()).unwrap().updated_at,
            })
        );
        assert_eq!(
            brought["artifacts"][2],
            json!({"id": same["id"], "title": "n4tb7xsc", "imported": false})
        );
        let id = page["id"].as_str().unwrap();
        assert_eq!(
            store.artifact(id).unwrap().body,
            "<main>名前はまだ無い。</main>"
        );
        let names: Vec<String> = store
            .artifact_files(id)
            .unwrap()
            .into_iter()
            .map(|file| file.path)
            .collect();
        assert_eq!(
            names,
            ["assets/p5tj2xnc.bin", "assets/y9fz3wqd.js", "t6rc1vbn.txt"]
        );
        assert_eq!(
            store.artifact_file(id, "assets/y9fz3wqd.js").unwrap(),
            b"let w2hd5qpe = 20;"
        );
        assert_eq!(
            store.artifact_file(id, "assets/p5tj2xnc.bin").unwrap(),
            [0u8, 159, 146, 150]
        );
        assert_eq!(
            store.artifact(note["id"].as_str().unwrap()).unwrap().body,
            "# どこで生れたかとんと見当がつかぬ。"
        );
        assert_eq!(
            store.artifact(same["id"].as_str().unwrap()).unwrap(),
            before
        );

        let again = bring(&mut store, &dir, &json!({"artifacts": [page["id"]]})).unwrap();
        assert_eq!(
            again["artifacts"],
            json!([{"id": page["id"], "title": "q7xk2mvp", "imported": false}])
        );
        let staged = run(&mut store, &dir, &[], &args).unwrap();
        assert_eq!(
            (&staged["written"], &staged["unchanged"]),
            (&json!(0), &json!(6))
        );
        assert_eq!(
            run(&mut store, &dir, &[], &json!({"action": "remove"})).unwrap(),
            json!({"removed": 6})
        );
        assert!(!dir.exists());
    }

    #[test]
    fn a_composed_artifact_is_staged_with_its_parts_and_the_edit_of_a_part_comes_back() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let frame = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<article><malakt-slot></malakt-slot></article>"}),
        );
        let text = run_tool(
            &mut store,
            "create_artifact",
            json!({
                "title": "w3n8c5rd", "kind": "markdown", "content": "# 吾輩は猫である。",
                "frame": "none",
            }),
        );
        let made = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "p5tj2xnc", "frame": frame["id"], "parts": [{"id": text["id"]}]}),
        );
        let id = made["id"].as_str().unwrap();
        let args = json!({"artifacts": [id]});

        let out = run(&mut store, &dir, &[], &args).unwrap();

        let staged = out["artifacts"].as_array().unwrap();
        assert_eq!(staged.len(), 2);
        assert_eq!(staged[0]["kind"], "composed");
        assert_eq!(staged[0]["index"], "index.json");
        assert_eq!(staged[0]["parts"], json!([text["id"]]));
        assert_eq!(staged[1]["id"], text["id"]);
        assert_eq!(staged[1]["index"], "index.md");
        let (home, part) = (home_of(&out, 0), home_of(&out, 1));
        assert_eq!(
            std::fs::read_to_string(home.join("index.json")).unwrap(),
            store.artifact(id).unwrap().body
        );
        assert!(!dir
            .join(ARTIFACTS)
            .join(frame["id"].as_str().unwrap())
            .exists());
        std::fs::write(part.join("index.md"), "# 名前はまだ無い。どこで生れたか").unwrap();

        let brought = bring(&mut store, &dir, &args).unwrap();

        assert_eq!(brought["artifacts"][0]["imported"], false);
        assert_eq!(brought["artifacts"][1]["id"], text["id"]);
        assert_eq!(brought["artifacts"][1]["changed"], json!(["content"]));
        assert!(store
            .artifact_page(id)
            .unwrap()
            .contains("<article><h1>名前はまだ無い。どこで生れたか</h1></article>"));

        let alone = json!({"parts": [{"id": text["id"]}]}).to_string();
        std::fs::write(home.join("index.json"), alone).unwrap();
        let rewired = bring(&mut store, &dir, &json!({})).unwrap();
        let of = |id: &Value| {
            let all = rewired["artifacts"].as_array().unwrap();
            all.iter().find(|entry| entry["id"] == *id).unwrap().clone()
        };
        assert_eq!(of(&made["id"])["changed"], json!(["content"]));
        assert_eq!(of(&text["id"])["imported"], false);
        assert!(store
            .artifact_page(id)
            .unwrap()
            .contains("<main><h1>名前はまだ無い。どこで生れたか</h1></main>"));
        assert_eq!(remove(&dir).unwrap(), json!({"removed": 2}));
    }

    #[test]
    fn an_artifact_changed_in_the_app_after_staging_takes_the_edit_only_when_the_call_says_so() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let page = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<p>吾輩は猫である。</p>",
                "files": [{"path": "h3nd8wzr.css", "content": "p{}"}]}),
        );
        let id = page["id"].as_str().unwrap();
        let out = run(&mut store, &dir, &[], &json!({"artifacts": [id]})).unwrap();
        std::fs::write(home_of(&out, 0).join("h3nd8wzr.css"), "p{margin:0}").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        run_tool(
            &mut store,
            "update_artifact",
            json!({"id": id, "content": "<p>名前はまだ無い。</p>"}),
        );

        let held = bring(&mut store, &dir, &json!({})).unwrap_err();

        assert!(held.contains("「q7xk2mvp」"), "{held}");
        assert!(held.contains("overwrite"), "{held}");
        assert_eq!(store.artifact_file(id, "h3nd8wzr.css").unwrap(), b"p{}");

        let over = bring(&mut store, &dir, &json!({"overwrite": true})).unwrap();

        assert_eq!(over["artifacts"][0]["changed"], json!(["h3nd8wzr.css"]));
        assert_eq!(
            store.artifact_file(id, "h3nd8wzr.css").unwrap(),
            b"p{margin:0}"
        );
        assert_eq!(store.artifact(id).unwrap().body, "<p>名前はまだ無い。</p>");
    }

    #[test]
    fn what_a_cli_writes_while_an_import_runs_stays_for_the_next_import() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let page = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<p>吾輩は猫である。</p>"}),
        );
        let id = page["id"].as_str().unwrap();
        let out = run(&mut store, &dir, &[], &json!({"artifacts": [id]})).unwrap();
        let home = home_of(&out, 0);
        std::fs::write(
            home.join("index.html"),
            "<p>どこで生れたかとんと見当がつかぬ。</p>",
        )
        .unwrap();

        let read = edits(&dir, &json!({})).unwrap();
        std::fs::write(home.join("index.html"), "<main>何でも薄暗い</main>").unwrap();
        std::fs::write(home.join("y9fz3wqd.js"), "let w2hd5qpe = 1;").unwrap();
        let applied = apply(&mut store, &read, &json!({})).unwrap();
        settle(&dir, &read, &applied).unwrap();

        assert_eq!(
            store.artifact(id).unwrap().body,
            "<p>どこで生れたかとんと見当がつかぬ。</p>"
        );
        let next = bring(&mut store, &dir, &json!({})).unwrap();
        assert_eq!(
            next["artifacts"][0]["changed"],
            json!(["content", "y9fz3wqd.js"])
        );
        assert_eq!(
            store.artifact(id).unwrap().body,
            "<main>何でも薄暗い</main>"
        );
        assert_eq!(
            store.artifact_file(id, "y9fz3wqd.js").unwrap(),
            b"let w2hd5qpe = 1;"
        );
    }

    #[test]
    fn the_row_of_an_import_names_what_it_does() {
        assert_eq!(
            import_summary(&json!({})),
            "CLI の変更をアーティファクトに取り込む"
        );
        assert_eq!(
            import_summary(&json!({"artifacts": ["q7xk2mvp", "y9fz3wqd"]})),
            "CLI の変更をアーティファクトに取り込む: 2 件"
        );
    }

    #[test]
    fn an_artifact_a_task_an_attachment_an_input_and_a_text_become_files_under_the_folder() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let page = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<p>吾輩は猫である。</p>",
                "files": [{"path": "assets/y9fz3wqd.js", "content": "let w2hd5qpe = 1;"}]}),
        );
        let note = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "h3nd8wzr", "kind": "markdown", "content": "# 名前はまだ無い。"}),
        );
        let made = run_tool(&mut store, "create_task", json!({"title": "m3vd8wpa"}));
        let task_id = made["id"].as_str().unwrap();
        run_tool(
            &mut store,
            "add_comment",
            json!({"task_id": task_id, "body": "どこで生れたかとんと見当がつかぬ。"}),
        );
        let source = root.path().join("z3k8wq1b.txt");
        std::fs::write(&source, "何でも薄暗い").unwrap();
        run_tool(
            &mut store,
            "add_attachment",
            json!({"task_id": task_id, "path": source.to_string_lossy()}),
        );
        let attachment_id = run_tool(&mut store, "get_task", json!({"id": task_id}))["attachments"]
            [0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let said = [
            Input {
                text: "吾輩は猫である。".into(),
                files: Vec::new(),
            },
            Input {
                text: "名前はまだ無い。".into(),
                files: vec![source.clone()],
            },
        ];

        let out = run(
            &mut store,
            &dir,
            &said,
            &json!({
                "artifacts": [page["id"], note["id"]],
                "tasks": [task_id],
                "attachments": [attachment_id],
                "inputs": 1,
                "texts": [{"name": "../p5tj2xnc.md", "content": "じめじめした所で"}],
            }),
        )
        .unwrap();

        assert_eq!(out["path"], json!(dir.display().to_string()));
        assert_eq!(out.get("wsl_path"), list(&dir).get("wsl_path"));
        assert_eq!(out["written"], 7);
        assert_eq!(out["unchanged"], 0);
        let page_dir = dir.join("artifacts").join(page["id"].as_str().unwrap());
        assert_eq!(
            out["artifacts"][0],
            placed(
                &page_dir,
                json!({
                    "id": page["id"],
                    "title": "q7xk2mvp",
                    "kind": "html",
                    "index": "index.html",
                    "files": ["assets/y9fz3wqd.js"],
                })
            )
        );
        assert_eq!(
            std::fs::read_to_string(page_dir.join("index.html")).unwrap(),
            "<p>吾輩は猫である。</p>"
        );
        assert_eq!(
            std::fs::read_to_string(page_dir.join("assets/y9fz3wqd.js")).unwrap(),
            "let w2hd5qpe = 1;"
        );
        assert_eq!(out["artifacts"][1]["index"], "index.md");
        let note_dir = PathBuf::from(out["artifacts"][1]["path"].as_str().unwrap());
        assert_eq!(
            std::fs::read_to_string(note_dir.join("index.md")).unwrap(),
            "# 名前はまだ無い。"
        );
        let task: Value = serde_json::from_str(&read(&out["tasks"][0]["path"])).unwrap();
        assert_eq!(
            task,
            run_tool(&mut store, "get_task", json!({"id": task_id}))
        );
        assert_eq!(
            task["comments"][0]["body"],
            "どこで生れたかとんと見当がつかぬ。"
        );
        assert_eq!(out["tasks"][0]["title"], "m3vd8wpa");
        assert_eq!(out["attachments"][0]["name"], "z3k8wq1b.txt");
        assert_eq!(read(&out["attachments"][0]["path"]), "何でも薄暗い");
        assert_eq!(
            out["inputs"],
            json!([placed(
                &dir.join("inputs").join("2.md"),
                json!({"attached": [Value::Object(place(&source))]})
            )])
        );
        assert_eq!(read(&out["inputs"][0]["path"]), "名前はまだ無い。\n");
        assert_eq!(
            out["texts"],
            json!([placed(
                &dir.join("texts").join("p5tj2xnc.md"),
                json!({"name": "p5tj2xnc.md"})
            )])
        );
        assert_eq!(read(&out["texts"][0]["path"]), "じめじめした所で");
    }

    #[test]
    fn the_body_of_a_markdown_artifact_does_not_take_the_place_of_its_file_of_the_same_name() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let note = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "h3nd8wzr", "kind": "markdown", "content": "# 名前はまだ無い。",
                "files": [{"path": "index.md", "content": "何でも薄暗い"}]}),
        );

        let out = run(&mut store, &dir, &[], &json!({"artifacts": [note["id"]]})).unwrap();

        let home = PathBuf::from(out["artifacts"][0]["path"].as_str().unwrap());
        assert_eq!(out["artifacts"][0]["index"], "index-1.md");
        assert_eq!(out["artifacts"][0]["files"], json!(["index.md"]));
        assert_eq!(
            std::fs::read_to_string(home.join("index-1.md")).unwrap(),
            "# 名前はまだ無い。"
        );
        assert_eq!(
            std::fs::read_to_string(home.join("index.md")).unwrap(),
            "何でも薄暗い"
        );
    }

    #[test]
    fn the_root_is_apart_for_each_profile_and_each_user_of_the_pc() {
        let temp = tempfile::tempdir().unwrap();
        let here = root(temp.path(), "-k3vn8rtc");
        let name = here.file_name().unwrap().to_string_lossy().into_owned();

        assert_eq!(here.parent(), Some(temp.path()));
        assert!(name.starts_with("malakt-mahoz-staged"), "{name}");
        assert!(name.ends_with("-k3vn8rtc"), "{name}");
        assert_ne!(here, root(temp.path(), "-w2hd5qpe"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let user = std::fs::metadata(temp.path()).unwrap().uid();
            assert_eq!(name, format!("malakt-mahoz-staged-{user}-k3vn8rtc"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_open_the_folder_the_files_are_staged_in() {
        use std::os::unix::fs::PermissionsExt;
        let mut store = Store::open_in_memory().unwrap();
        let base = tempfile::tempdir().unwrap();
        let (made, found) = (base.path().join("w2hd5qpe"), base.path().join("n4tb7xsc"));
        std::fs::create_dir(&found).unwrap();
        std::fs::set_permissions(&found, std::fs::Permissions::from_mode(0o755)).unwrap();
        let args = json!({"texts": [{"name": "p5tj2xnc.md", "content": "吾輩は猫である。"}]});

        for root in [&made, &found] {
            run(&mut store, &folder(root, "k3vn8rtc"), &[], &args).unwrap();
            let mode = std::fs::metadata(root).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{root:?}");
        }
    }

    #[test]
    fn the_same_content_is_not_written_again_and_a_changed_one_is() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let page = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "吾輩は猫である。",
                "files": [{"path": "y9fz3wqd.css", "content": "p{}"}]}),
        );
        let made = run_tool(&mut store, "create_task", json!({"title": "m3vd8wpa"}));
        let source = root.path().join("z3k8wq1b.txt");
        std::fs::write(&source, "何でも薄暗い").unwrap();
        run_tool(
            &mut store,
            "add_attachment",
            json!({"task_id": made["id"], "path": source.to_string_lossy()}),
        );
        let attachment_id = run_tool(&mut store, "get_task", json!({"id": made["id"]}))
            ["attachments"][0]["id"]
            .clone();
        let args = json!({
            "artifacts": [page["id"]],
            "attachments": [attachment_id],
            "texts": [{"name": "p5tj2xnc.md", "content": "じめじめした所で"}],
            "tasks": null,
            "inputs": null,
        });

        let first = run(&mut store, &dir, &[], &args).unwrap();
        assert_eq!(
            (&first["written"], &first["unchanged"]),
            (&json!(4), &json!(0))
        );
        let index = dir
            .join("artifacts")
            .join(page["id"].as_str().unwrap())
            .join("index.html");
        let stamp = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();
        let before = stamp(&index) - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&index)
            .unwrap()
            .set_modified(before)
            .unwrap();
        let before = stamp(&index);

        let again = run(&mut store, &dir, &[], &args).unwrap();
        assert_eq!(
            (&again["written"], &again["unchanged"]),
            (&json!(0), &json!(4))
        );
        assert_eq!(stamp(&index), before);

        run_tool(
            &mut store,
            "update_artifact",
            json!({"id": page["id"], "content": "名前はまだ無い。"}),
        );
        let changed = run(&mut store, &dir, &[], &args).unwrap();
        assert_eq!(
            (&changed["written"], &changed["unchanged"]),
            (&json!(1), &json!(3))
        );
        assert_eq!(std::fs::read_to_string(&index).unwrap(), "名前はまだ無い。");
    }

    #[test]
    fn the_staged_folder_of_an_artifact_reads_back_as_the_same_artifact() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let page = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<p>吾輩は猫である。</p>",
                "files": [{"path": "assets/y9fz3wqd.js", "content": "let w2hd5qpe = 1;"}]}),
        );
        let before = run_tool(&mut store, "get_artifact", json!({"id": page["id"]}));
        let out = run(&mut store, &dir, &[], &json!({"artifacts": [page["id"]]})).unwrap();

        run_tool(
            &mut store,
            "update_artifact",
            json!({"id": page["id"], "folder": out["artifacts"][0]["path"]}),
        );

        let mut after = run_tool(&mut store, "get_artifact", json!({"id": page["id"]}));
        let mut before = before;
        assert_ne!(after["version"], before["version"]);
        for read in [&mut after, &mut before] {
            read.as_object_mut().unwrap().remove("version");
        }
        assert_eq!(after, before);
    }

    #[test]
    fn the_list_shows_what_is_staged_and_remove_clears_only_this_conversation() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let (here, other) = (
            folder(root.path(), "k3vn8rtc"),
            folder(root.path(), "w2hd5qpe"),
        );
        let args = json!({"texts": [{"name": "p5tj2xnc.md", "content": "吾輩は猫である。"}]});
        run(&mut store, &here, &[], &args).unwrap();
        run(&mut store, &other, &[], &args).unwrap();
        let staged = here.join("texts").join("p5tj2xnc.md");

        assert_eq!(
            run(&mut store, &here, &[], &json!({"action": "list"})).unwrap(),
            placed(
                &here,
                json!({"files": [placed(&staged, json!({"size": 24}))]})
            )
        );
        assert_eq!(
            run(&mut store, &here, &[], &json!({"action": "remove"})).unwrap(),
            json!({"removed": 1})
        );
        assert!(!here.exists());
        assert!(other.join("texts").join("p5tj2xnc.md").exists());
        assert_eq!(
            run(&mut store, &here, &[], &json!({"action": "list"})).unwrap()["files"],
            json!([])
        );
        assert_eq!(
            run(&mut store, &here, &[], &json!({"action": "remove"})).unwrap(),
            json!({"removed": 0})
        );
        assert_eq!(clear_all(root.path()).unwrap().removed, 1);
        assert!(!root.path().exists());
    }

    #[test]
    fn a_file_the_cli_changed_or_added_stays_when_the_staged_files_are_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let page = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<p>吾輩は猫である。</p>",
                "files": [{"path": "assets/y9fz3wqd.js", "content": "let w2hd5qpe = 1;"}]}),
        );
        let out = run(&mut store, &dir, &[], &json!({"artifacts": [page["id"]]})).unwrap();
        let home = PathBuf::from(out["artifacts"][0]["path"].as_str().unwrap());
        let (index, added) = (home.join("index.html"), home.join("n4tb7xsc.css"));
        std::fs::write(&index, "<p>名前はまだ無い。</p><p>何でも薄暗い</p>").unwrap();
        std::fs::write(&added, "p{}").unwrap();

        assert_eq!(
            run(&mut store, &dir, &[], &json!({"action": "remove"})).unwrap(),
            json!({
                "removed": 1,
                "kept": [Value::Object(place(&index)), Value::Object(place(&added))],
            })
        );
        assert!(!home.join("assets").exists());
        assert_eq!(
            std::fs::read_to_string(&index).unwrap(),
            "<p>名前はまだ無い。</p><p>何でも薄暗い</p>"
        );
        assert_eq!(
            clear_all(root.path()).unwrap(),
            Cleared {
                removed: 0,
                kept: vec![index, added],
            }
        );
    }

    #[test]
    fn a_file_the_cli_changed_is_written_over_only_when_the_call_says_so() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let page = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<p>吾輩は猫である。</p>",
                "files": [{"path": "h3nd8wzr.css", "content": "p{}"}]}),
        );
        let out = run(&mut store, &dir, &[], &json!({"artifacts": [page["id"]]})).unwrap();
        let home = PathBuf::from(out["artifacts"][0]["path"].as_str().unwrap());
        let (index, style) = (home.join("index.html"), home.join("h3nd8wzr.css"));
        std::fs::write(&index, "<p>名前はまだ無い。</p><p>何でも薄暗い</p>").unwrap();
        run_tool(
            &mut store,
            "update_artifact",
            json!({"id": page["id"], "remove_files": ["h3nd8wzr.css"]}),
        );
        let text = json!({"name": "p5tj2xnc.md", "content": "じめじめした所で"});

        let held = run(
            &mut store,
            &dir,
            &[],
            &json!({"artifacts": [page["id"]], "texts": [text]}),
        )
        .unwrap_err();

        assert!(held.contains(&index.display().to_string()), "{held}");
        assert!(held.contains("overwrite"), "{held}");
        assert_eq!(
            std::fs::read_to_string(&index).unwrap(),
            "<p>名前はまだ無い。</p><p>何でも薄暗い</p>"
        );
        assert!(!dir.join("texts").exists());
        assert!(style.exists());

        let over = run(
            &mut store,
            &dir,
            &[],
            &json!({"artifacts": [page["id"]], "texts": [text], "overwrite": true}),
        )
        .unwrap();

        assert_eq!(
            (&over["written"], &over["unchanged"]),
            (&json!(2), &json!(0))
        );
        assert!(!style.exists());
        assert_eq!(
            std::fs::read_to_string(&index).unwrap(),
            "<p>吾輩は猫である。</p>"
        );
    }

    #[test]
    fn a_file_of_an_artifact_takes_the_name_of_the_folder_its_files_were_in() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let page = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<p>吾輩は猫である。</p>",
                "files": [{"path": "assets/y9fz3wqd.js", "content": "let w2hd5qpe = 1;"}]}),
        );
        let args = json!({"artifacts": [page["id"]]});
        let out = run(&mut store, &dir, &[], &args).unwrap();
        let home = PathBuf::from(out["artifacts"][0]["path"].as_str().unwrap());
        run_tool(
            &mut store,
            "update_artifact",
            json!({"id": page["id"], "remove_files": ["assets/y9fz3wqd.js"],
                "files": [{"path": "assets", "content": "何でも薄暗い"}]}),
        );

        let again = run(&mut store, &dir, &[], &args).unwrap();

        assert_eq!(
            (&again["written"], &again["unchanged"]),
            (&json!(1), &json!(1))
        );
        assert_eq!(
            std::fs::read_to_string(home.join("assets")).unwrap(),
            "何でも薄暗い"
        );
    }

    #[test]
    fn staging_an_artifact_again_drops_the_files_it_no_longer_has() {
        let mut store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "k3vn8rtc");
        let page = run_tool(
            &mut store,
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<p>吾輩は猫である。</p>",
            "files": [
                {"path": "assets/y9fz3wqd.js", "content": "let w2hd5qpe = 1;"},
                {"path": "h3nd8wzr.css", "content": "p{}"},
            ]}),
        );
        let args = json!({"artifacts": [page["id"]]});
        let out = run(&mut store, &dir, &[], &args).unwrap();
        let home = PathBuf::from(out["artifacts"][0]["path"].as_str().unwrap());
        let added = home.join("n4tb7xsc.css");
        std::fs::write(&added, "a{}").unwrap();
        run_tool(
            &mut store,
            "update_artifact",
            json!({"id": page["id"], "remove_files": ["assets/y9fz3wqd.js"]}),
        );

        let again = run(&mut store, &dir, &[], &args).unwrap();

        assert_eq!(
            (&again["written"], &again["unchanged"]),
            (&json!(0), &json!(2))
        );
        assert!(!home.join("assets").exists());
        assert_eq!(
            list(&dir)["files"],
            json!([
                placed(&home.join("h3nd8wzr.css"), json!({"size": 3})),
                placed(&home.join("index.html"), json!({"size": 31})),
                placed(&added, json!({"size": 3})),
            ])
        );
    }

    #[test]
    fn a_windows_path_also_comes_in_the_form_a_wsl_terminal_reads() {
        assert_eq!(
            wsl_form(r"C:\Users\q7xk2mvp\AppData\Local\Temp\k3vn8rtc"),
            Some("/mnt/c/Users/q7xk2mvp/AppData/Local/Temp/k3vn8rtc".to_owned())
        );
        assert_eq!(wsl_form("/tmp/k3vn8rtc"), None);
        assert_eq!(
            Value::Object(place(Path::new(r"D:\y9fz3wqd\index.html"))),
            json!({"path": r"D:\y9fz3wqd\index.html", "wsl_path": "/mnt/d/y9fz3wqd/index.html"})
        );
    }

    #[test]
    fn the_row_names_what_the_call_does() {
        assert_eq!(
            summary(
                &json!({"artifacts": ["q7xk2mvp"], "tasks": ["y9fz3wqd", "k3vn8rtc"], "inputs": 2})
            ),
            "ファイルに書き出す: 5 件"
        );
        assert_eq!(
            summary(&json!({"action": "list"})),
            "書き出したファイルの一覧を取得"
        );
        assert_eq!(
            summary(&json!({"action": "remove"})),
            "書き出したファイルを消す"
        );
    }
}
