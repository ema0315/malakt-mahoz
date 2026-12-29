use super::documents::Version;
use anyhow::{ensure, Context, Result};
use malakt_ai::artifact::{self as page, direct, Draft, Wrote};
use malakt_core::{artifact, commentlink, lock, tasklink, wslink, Store};
use malakt_words::say;
use serde_json::{json, Value};
use std::{fs::File, io::Write, path::Path};

const GROUND: &str = "body{margin:0;background:var(--bg);";
const FITS: &str =
    "<meta data-malakt-own name=\"viewport\" content=\"width=device-width,initial-scale=1\">";

pub fn open(s: &Store, id: &str, n: Option<&Version>) -> Result<Value> {
    let shown = s.artifact(id)?;
    let url = match n {
        Some(n) => {
            let (part, n) = n.of(&shown.id)?;
            page::version_url(id, part, n)
        }
        None => page::page_url(id),
    };
    let host = page::host(&url).context(say!("アーティファクトが見つかりません"))?;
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
        "mark":format!("{host}:{stamp}"),"host":host,"script":page::data_script(),
        "ground":grounded.then_some(GROUND),
        "edit":direct::EDIT_PATH,"toggle":direct::TOGGLE
    }))
}

fn doctype_end(text: &str) -> usize {
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    while let Some(comment) = rest.strip_prefix("<!--") {
        let Some((_, after)) = comment.split_once("-->") else {
            return 0;
        };
        rest = after.trim_start();
    }
    let kind = rest.get(..9).unwrap_or_default();
    match rest.find('>') {
        Some(end) if kind.eq_ignore_ascii_case("<!doctype") => text.len() - rest.len() + end + 1,
        _ => 0,
    }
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
        None => {
            let (kind, rest) = text.split_at(doctype_end(&text));
            format!("{kind}{FITS}{rest}").into_bytes()
        }
    }
}

pub fn body(s: &Store, host: &str, path: &str, out: &Path) -> Result<Value> {
    let from = s
        .path()
        .context(say!("アーティファクトを読めませんでした"))?;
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

pub fn writes(text: &str) -> bool {
    let asked: Value = serde_json::from_str(text).unwrap_or_default();
    [page::SAVE_PART, direct::SAVE].contains(&asked["name"].as_str().unwrap_or_default())
}

pub fn say(s: &mut Store, host: &str, path: &str, text: &str, draft: &Value) -> Result<Value> {
    let from = format!("{}://{host}{path}", page::SCHEME);
    ensure!(
        page::id_in(&from).is_some(),
        say!("アーティファクトが見つかりません")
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
    let answer = answer.context(say!("ページからの依頼を読めませんでした"))?;
    Ok(
        json!({"script":answer.script,"quiet":answer.wrote == Wrote::Quietly,"wrote":answer.wrote != Wrote::Nothing}),
    )
}

pub fn link(s: &Store, url: &str) -> Value {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_keeps_its_doctype_first_when_it_is_fitted_to_the_phone() {
        let shown = |html: &str| String::from_utf8(fitted(html.into())).unwrap();
        assert_eq!(
            shown("<!DOCTYPE html>\n<html><body>q7xk2m</body></html>"),
            format!("<!DOCTYPE html>{FITS}\n<html><body>q7xk2m</body></html>")
        );
        assert_eq!(
            shown("<!-- t4hz9w -->\n<!doctype html><p>q7xk2m</p>"),
            format!("<!-- t4hz9w -->\n<!doctype html>{FITS}<p>q7xk2m</p>")
        );
        assert_eq!(shown("<p>q7xk2m</p>"), format!("{FITS}<p>q7xk2m</p>"));
        assert!(FITS.contains("data-malakt-own"));
    }

    #[test]
    fn a_web_address_is_opened_as_a_url() {
        let s = Store::open_in_memory().unwrap();
        let url = "https://q7xk2mvp.example/h3nd8wzr";
        assert_eq!(link(&s, url), json!({"go":"url","url":url}));
    }
}
