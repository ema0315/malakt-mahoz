use crate::page::{self, direct, Draft, Wrote};
use anyhow::{ensure, Context, Result};
use malakt_core::{artifact, commentlink, lock, tasklink, wslink, Store};
use serde_json::{json, Value};
use std::{fs::File, io::Write, path::Path};

const GROUND: &str = "body{margin:0;background:var(--bg);";
const FITS: &str = "<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">";

pub(super) fn open(s: &Store, id: &str, n: Option<i64>) -> Result<Value> {
    let shown = s.artifact(id)?;
    let url = match n {
        Some(n) => page::version_url(id, &shown.id, n),
        None => page::page_url(id),
    };
    let host = page::host(&url).context("アーティファクトが見つかりません")?;
    let stamp = s.artifact_stamp(id)?.unwrap_or(shown.updated_at);
    let html = page::reply(
        &host,
        "/",
        |id, shown| match s.path() {
            Some(from) => page::shown_from(from, id, shown),
            None => s.artifact_page(id),
        },
        |_, _, _| Ok(None),
    );
    let grounded = String::from_utf8_lossy(&html.body).contains(GROUND);
    Ok(json!({
        "mark":format!("{host}:{stamp}"),"host":host,"script":page::DATA_SCRIPT,
        "ground":grounded.then_some(GROUND),
        "edit":direct::EDIT_PATH,"toggle":direct::TOGGLE
    }))
}

fn fitted(html: Vec<u8>) -> Vec<u8> {
    let Ok(text) = String::from_utf8(html) else {
        return Vec::new();
    };
    if text.contains("name=\"viewport\"") {
        return text.into_bytes();
    }
    match text.find("<head>").map(|at| at + "<head>".len()) {
        Some(at) => format!("{}{FITS}{}", &text[..at], &text[at..]).into_bytes(),
        None => format!("{FITS}{text}").into_bytes(),
    }
}

pub(super) fn body(s: &Store, host: &str, path: &str, out: &Path) -> Result<Value> {
    let from = s.path().context("アーティファクトを読めませんでした")?;
    let made = page::reply(
        host,
        path,
        |id, shown| page::shown_from(from, id, shown),
        |id, shown, file| page::file_from(from, id, shown, file),
    );
    let html = made.content_type.starts_with("text/html");
    let body = if html { fitted(made.body) } else { made.body };
    File::create_new(out)?.write_all(&body)?;
    let kind = made.content_type.split(';').next().unwrap_or_default();
    Ok(json!({"status":made.status,"mime":kind,"policy":direct::policy(made.inert)}))
}

pub(crate) fn writes(text: &str) -> bool {
    let asked: Value = serde_json::from_str(text).unwrap_or_default();
    [page::SAVE_PART, direct::SAVE].contains(&asked["name"].as_str().unwrap_or_default())
}

pub(super) fn say(
    s: &mut Store,
    host: &str,
    path: &str,
    text: &str,
    draft: &Value,
) -> Result<Value> {
    let from = format!("{}://{host}{path}", page::SCHEME);
    ensure!(
        page::id_in(&from).is_some(),
        "アーティファクトが見つかりません"
    );
    if let Some((call, copied)) = page::copy_asked(text) {
        return Ok(json!({"copy":copied,"script":page::copied(call)}));
    }
    match page::draft_asked(text, &from) {
        Some((call, Draft::Keep(draft))) => {
            return Ok(json!({"draft":draft,"script":page::draft_answer(call, None)}));
        }
        Some((call, Draft::Read(areas))) => {
            let kept: Option<malakt_core::direct::Draft> = serde_json::from_value(draft.clone())?;
            let back = kept.map(|kept| kept.back(&areas));
            let left = back.as_ref().and_then(|back| back.left());
            return Ok(json!({"draft":left,"script":page::draft_answer(call, back.as_ref())}));
        }
        None => {}
    }
    let answer = if writes(text) {
        lock::write_while_unlocked(s, |s| Ok(page::answer(text, &from, s, true)))?
    } else {
        page::answer(text, &from, s, true)
    };
    let answer = answer.context("ページからの依頼を読めませんでした")?;
    Ok(
        json!({"script":answer.script,"quiet":answer.wrote == Wrote::Quietly,"wrote":answer.wrote != Wrote::Nothing}),
    )
}

pub(super) fn link(s: &Store, url: &str) -> Value {
    if let Some(id) = commentlink::id_of(url) {
        let task = s.comment(id).ok().map(|comment| comment.task_id);
        return json!({"go":"task","id":task,"comment":id});
    }
    if let Some(id) = tasklink::find(url).first() {
        return json!({"go":"task","id":id});
    }
    if let Some(id) = wslink::find(url).first() {
        return json!({"go":"list","scope":id});
    }
    if let Some(id) = artifact::id_of(url) {
        return json!({"go":"artifact","id":id});
    }
    let web = ["https://", "http://", "mailto:"];
    let web = web.iter().any(|start| url.starts_with(start));
    json!({"go":web.then_some("url"),"url":url})
}
