use anyhow::{Context, Result};
use malakt_ai::files::{self, FilePart, Message, Shelf};
use malakt_ai::provider::Wire;
use malakt_core::{now_ms, Store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn dir(s: &Store) -> Result<PathBuf> {
    let path = s.path().context("プロファイルを開いてください")?;
    Ok(path.with_file_name("ai-files"))
}

fn shown(part: &FilePart) -> Value {
    let mut told = part.to_json();
    told["image"] = json!(part.is_image());
    told
}

pub(in crate::native) fn put(s: &Store, path: &Path) -> Result<Value> {
    let part = Shelf::new(dir(s)?).put_path(path);
    let part = part.map_err(anyhow::Error::msg)?;
    anyhow::ensure!(
        !part.hash.is_empty(),
        "「{}」は {} MB を超えるので添付できません",
        part.name,
        files::MAX_COPY_BYTES / 1024 / 1024
    );
    let mut told = shown(&part);
    told["icon"] = json!(malakt_core::view::file_icon(&part.name));
    Ok(told)
}

pub(super) fn find(s: &Store, file: &Value) -> PathBuf {
    let kept = PathBuf::from(file["path"].as_str().unwrap_or_default());
    if kept.is_file() {
        return kept;
    }
    let hash = file["hash"].as_str().unwrap_or_default();
    let name = kept.file_name().unwrap_or_default();
    match dir(s) {
        Ok(dir) if !hash.is_empty() => dir.join(&hash[..hash.len().min(16)]).join(name),
        _ => kept,
    }
}

pub(super) fn on_shelf(s: &Store, path: &str) -> Result<PathBuf> {
    let file = Path::new(path).canonicalize()?;
    anyhow::ensure!(
        file.starts_with(dir(s)?.canonicalize()?),
        "ファイルを開けません"
    );
    Ok(file)
}

pub(super) fn chosen(files: &Value) -> Vec<Value> {
    let files = files.as_array().into_iter().flatten().cloned();
    files
        .map(|mut file| {
            if let Some(file) = file.as_object_mut() {
                file.remove("icon");
            }
            file
        })
        .collect()
}

pub(super) fn items(text: &str, files: &[Value]) -> Vec<Value> {
    let at = now_ms();
    let mut items = Vec::new();
    if !files.is_empty() {
        items.push(json!({"k": "files", "f": files, "at": at}));
    }
    if !text.trim().is_empty() {
        items.push(json!({"k": "user", "t": text, "at": at}));
    }
    items
}

pub(super) fn asked(s: &Store, text: &str, files: &[Value]) -> Value {
    let mut message = json!({"role": "user", "content": text});
    if !files.is_empty() {
        let files: Vec<Value> = files
            .iter()
            .map(|file| {
                let mut file = file.clone();
                file["path"] = json!(find(s, &file));
                file
            })
            .collect();
        message["files"] = json!(files);
    }
    message
}

fn load(file: &Value) -> FilePart {
    let shelf = Shelf::new("");
    if file["hash"].is_string() {
        return shelf.load(file);
    }
    let gone = || shelf.load(file);
    let path = Path::new(file["path"].as_str().unwrap_or_default());
    let name = file["name"].as_str().unwrap_or_default();
    let Ok(bytes) = std::fs::read(path) else {
        return gone();
    };
    let Ok(ready) = files::prepare(name, bytes) else {
        return gone();
    };
    let mut part = gone();
    part.kind = ready.kind;
    part.mime = ready.mime;
    part.size = ready.bytes.len() as u64;
    part.text = ready.text.map(Into::into);
    let seen = matches!(ready.kind, files::Kind::Image | files::Kind::Pdf);
    part.data = seen.then(|| std::sync::Arc::new(ready.bytes));
    part.note = ready.note;
    part
}

fn parts(payload: &Value) -> Vec<Vec<FilePart>> {
    let messages = payload["messages"].as_array().into_iter().flatten();
    messages
        .map(|message| {
            let files = message["files"].as_array().into_iter().flatten();
            files.map(load).collect()
        })
        .collect()
}

fn fill(payload: &Value, content: impl Fn(&Message) -> Value) -> Value {
    let mut payload = payload.clone();
    let parts = parts(&payload);
    let flags = files::inline_flags(parts.iter().map(Vec::as_slice));
    let messages = payload["messages"].as_array_mut().into_iter().flatten();
    for ((message, files), inline) in messages.zip(&parts).zip(&flags) {
        if files.is_empty() {
            continue;
        }
        let text = message["content"].as_str().unwrap_or_default().to_owned();
        message["content"] = content(&Message {
            files,
            inline,
            text: &text,
        });
        if let Some(message) = message.as_object_mut() {
            message.remove("files");
        }
    }
    payload
}

pub(super) fn sent(payload: &Value, wire: Wire) -> Value {
    fill(payload, |message| match wire {
        Wire::Messages => files::messages_user(message),
        Wire::Responses => files::responses_user(message),
        Wire::Gemini => json!(files::gemini_user(message)),
        _ => files::chat_user(message),
    })
}

pub(super) fn told(payload: &Value) -> (Value, Vec<Value>) {
    let parts = parts(payload);
    let all = parts.iter().flatten();
    let carried = all.filter_map(|part| {
        let data = std::fs::read(&part.path).ok()?;
        let path = part.path.to_string_lossy();
        Some(json!({"name": part.name, "path": path, "data": files::base64(&data)}))
    });
    let carried = carried.collect();
    let none = |message: &Message| {
        let inline = vec![false; message.files.len()];
        let note = files::describe(message.files, &inline, true);
        json!(format!("{note}\n{}", message.text))
    };
    (fill(payload, none), carried)
}
