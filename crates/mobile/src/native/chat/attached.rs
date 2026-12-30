use malakt_ai::files::{self, FilePart, Shelf};
use malakt_ai::wire::Turn;
use malakt_core::{now_ms, Store};
pub(super) use malakt_screens::native::talk::attached::{dir, find};
use serde_json::{json, Value};
use std::path::Path;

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

pub(super) fn parts(message: &Value) -> Vec<FilePart> {
    let files = message["files"].as_array().into_iter().flatten();
    files.map(load).collect()
}

pub(super) fn carried(part: &FilePart) -> Option<Value> {
    let data = std::fs::read(&part.path).ok()?;
    let path = part.path.to_string_lossy();
    Some(json!({"name": part.name, "path": path, "data": files::base64(&data)}))
}

pub(super) fn turns(s: &Store, text: &str, files: &[Value]) -> Vec<Turn> {
    let files = parts(&asked(s, "", files));
    let files = (!files.is_empty()).then_some(Turn::Files(files));
    files
        .into_iter()
        .chain([Turn::User(text.to_owned())])
        .collect()
}

pub(super) fn restored(s: &Store, chat: &Value) -> Vec<Turn> {
    malakt_core::chats::turns(chat)
        .filter_map(|turn| Turn::restored(turn, |files| Some(parts(&asked(s, "", &files)))))
        .collect()
}
