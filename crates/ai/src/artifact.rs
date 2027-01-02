use malakt_words::{mark, say};
use std::borrow::Cow;

use malakt_core::artifact as core;
use malakt_core::Store;

pub mod direct;
pub mod net;
#[cfg(feature = "reach")]
pub mod snapshot;

pub const SCHEME: &str = "artifact";
pub const ATTACHMENTS: (&str, &str) = ("attachment://", "http://attachment.");
pub const FETCH: &str = "fetch";
const PREFIX: &str = "artifact://";
const WINDOWS_PREFIX: &str = "http://artifact.";

pub fn page_url(id: &str) -> String {
    format!("{PREFIX}a{}/", id.to_ascii_lowercase())
}

pub fn editing(url: &str) -> bool {
    let url = canonical(url.trim());
    let path = strip_ignore_case(&url, PREFIX).and_then(|rest| Some(&rest[rest.find('/')?..]));
    path.is_some_and(|path| path.starts_with(direct::EDIT_PATH))
}

const VERSION_MARK: &str = "-v";

pub fn version_url(page: &str, id: &str, n: i64) -> String {
    format!(
        "{PREFIX}a{}{VERSION_MARK}{}-{n}/",
        page.to_ascii_lowercase(),
        id.to_ascii_lowercase()
    )
}

pub fn version_in(url: &str) -> Option<(String, i64)> {
    let host = host(url)?;
    let (_, version) = host.split_once(VERSION_MARK)?;
    let (id, n) = version.split_once('-')?;
    let n = n.parse().ok()?;
    alphanumeric(id).then(|| (id.to_owned(), n))
}

fn alphanumeric(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())
}

pub const EDIT_LABEL: &str = mark!("編集");

pub fn page_menu_edit(url: &str) -> bool {
    id_in(url).is_some() && !editing(url)
}

pub fn shown_url(url: &str) -> Cow<'_, str> {
    match id_in(url).filter(|_| editing(url)) {
        Some(id) => Cow::Owned(page_url(&id)),
        None => Cow::Borrowed(url),
    }
}

pub fn is_page(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with(PREFIX)
}

const SERVED: [(&str, &str); 2] = [(PREFIX, WINDOWS_PREFIX), ATTACHMENTS];

pub fn canonical(url: &str) -> Cow<'_, str> {
    for (prefix, windows) in SERVED {
        if let Some(rest) = strip_ignore_case(url, windows) {
            return Cow::Owned(format!("{prefix}{rest}"));
        }
    }
    Cow::Borrowed(url)
}

pub fn for_engine(url: &str) -> Cow<'_, str> {
    if cfg!(windows) {
        for (prefix, windows) in SERVED {
            if let Some(rest) = strip_ignore_case(url, prefix) {
                return Cow::Owned(format!("{windows}{rest}"));
            }
        }
    }
    Cow::Borrowed(url)
}

fn strip_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

pub fn host(url: &str) -> Option<String> {
    let url = canonical(url.trim());
    let rest = strip_ignore_case(&url, PREFIX)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

pub fn id_in(url: &str) -> Option<String> {
    let host = host(url)?;
    let page = host.strip_prefix('a')?;
    let id = match page.split_once(VERSION_MARK) {
        Some((id, _)) if version_in(url).is_some() => id,
        _ => page,
    };
    alphanumeric(id).then(|| id.to_owned())
}

pub fn target(text: &str) -> Option<String> {
    if let Some(id) = core::id_of(text) {
        return Some(page_url(id));
    }
    if let (Some(id), Some((version, n))) = (id_in(text), version_in(text)) {
        return Some(version_url(&id, &version, n));
    }
    id_in(text).map(|id| page_url(&id))
}

pub struct Reply {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    pub inert: bool,
}

const HTML: &str = "text/html; charset=utf-8";

const NOTE_STYLE: &str = "<style>:root{color-scheme:light dark}body{font:15px system-ui,sans-serif;display:grid;place-items:center;height:100vh;margin:0;opacity:.7}</style>";

fn note(style: &str, text: &str) -> Vec<u8> {
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>{}</title>{style}<p>{text}</p>",
        say!("アーティファクト")
    )
    .into_bytes()
}

fn not_found() -> Reply {
    Reply {
        status: 404,
        content_type: HTML,
        body: note(NOTE_STYLE, say!("アーティファクトが見つかりません")),
        inert: false,
    }
}

pub const DATA_PREFIX: &str = "data:";

pub fn data_script() -> String {
    let says = serde_json::json!({
        "unread": say!("読めませんでした"),
        "name": say!("name は文字にしてください"),
        "stopped": say!("中止しました"),
        "clipboard": say!("クリップボードは読めません"),
    });
    DATA_SCRIPT.replace("__SAYS__", &says.to_string())
}

const DATA_SCRIPT: &str = r#"(() => {
  const here = location.protocol === "artifact:" ||
    (/^https?:$/.test(location.protocol) && /^artifact\.a[0-9a-z]+(-v[0-9a-z]+-[0-9]+)?$/i.test(location.hostname));
  if (!here || window.top !== window) return;
  const says = __SAYS__;
  const waiting = new Map();
  let next = Date.now() * 1000;
  Object.defineProperty(window, "__malaktData", {
    value: (id, reply) => {
      const wait = waiting.get(id);
      if (!wait) return;
      waiting.delete(id);
      if (reply && "ok" in reply) wait.resolve(reply.ok);
      else wait.reject(new Error((reply && reply.error) || says.unread));
    },
  });
  const call = (name, args) => new Promise((resolve, reject) => {
    if (typeof name !== "string") { reject(new TypeError(says.name)); return; }
    const id = ++next;
    waiting.set(id, { resolve, reject });
    try {
      window.ipc.postMessage("data:" + JSON.stringify({ id, name, args: args || {} }));
    } catch (e) {
      waiting.delete(id);
      reject(e);
    }
  });
  const read = new Map();
  const parts = () => call("parts").then((all) => {
    all.forEach((part) => read.set(part.id, part.updated_at));
    return all;
  });
  const shows = (id) => Array.from(document.querySelectorAll("iframe[data-malakt-part]"))
    .filter((view) => view.dataset.malaktPart.toLowerCase() === String(id).toLowerCase());
  const save = async (id, content, options) => {
    if (!read.has(id)) await parts();
    const views = shows(id);
    const reload = options && "reload" in options ? options.reload !== false : views.length === 0;
    const saved = await call("save_part", { id, content: String(content), at: read.get(id), reload });
    read.set(id, saved.updated_at);
    if (!reload) views.forEach((view) => { view.src = view.getAttribute("src"); });
    return saved;
  };
  const render = (markdown) => call("render_markdown", { markdown: String(markdown) });
  const SCROLL = "malakt-direct-scroll";
  const edit = () => {
    try { sessionStorage.setItem(SCROLL, String(window.scrollY || 0)); } catch (_) {}
    const page = location.host.replace(/-v[0-9a-z]+-[0-9]+$/i, "");
    location.replace(location.protocol + "//" + page + "/.edit/");
  };
  if (location.pathname !== "/.edit/") {
    window.addEventListener("load", () => {
      let y = 0;
      try {
        y = Number(sessionStorage.getItem(SCROLL)) || 0;
        sessionStorage.removeItem(SCROLL);
      } catch (_) {}
      if (y) window.scrollTo(0, y);
    });
  }
  Object.defineProperty(window, "malakt", { value: Object.freeze({ call, parts, save, render, edit }) });
  const toBase64 = (bytes) => {
    let text = "";
    for (let at = 0; at < bytes.length; at += 0x8000) {
      text += String.fromCharCode.apply(null, bytes.subarray(at, at + 0x8000));
    }
    return btoa(text);
  };
  const fromBase64 = (text) => {
    const raw = atob(text);
    const bytes = new Uint8Array(raw.length);
    for (let at = 0; at < raw.length; at++) bytes[at] = raw.charCodeAt(at);
    return bytes;
  };
  const pageFetch = window.fetch.bind(window);
  const relay = async (input, init) => {
    const request = new Request(input, init);
    const url = new URL(request.url, location.href);
    const web = url.protocol === "https:" || url.protocol === "http:";
    if (!web || url.origin === location.origin) return pageFetch(input, init);
    if (request.signal && request.signal.aborted) throw new DOMException(says.stopped, "AbortError");
    const sends = request.method !== "GET" && request.method !== "HEAD";
    const body = sends ? new Uint8Array(await request.arrayBuffer()) : null;
    const headers = [];
    request.headers.forEach((value, name) => headers.push([name, value]));
    let reply;
    try {
      reply = await call("fetch", {
        url: url.href,
        method: request.method,
        headers,
        body: body && body.length ? toBase64(body) : null,
      });
    } catch (e) {
      throw new TypeError(e.message);
    }
    const empty = request.method === "HEAD" || [101, 103, 204, 205, 304].includes(reply.status);
    const response = new Response(empty ? null : fromBase64(reply.body), {
      status: reply.status,
      statusText: reply.statusText,
      headers: reply.headers,
    });
    Object.defineProperty(response, "url", { value: url.href });
    return response;
  };
  Object.defineProperty(window, "fetch", { value: relay, writable: true, configurable: true });
  if (!(navigator.clipboard && navigator.clipboard.writeText)) {
    const clipboard = Object.freeze({
      writeText: (text) => call("copy_text", { text: String(text) }).then(() => undefined),
      readText: () => Promise.reject(new DOMException(says.clipboard, "NotAllowedError")),
    });
    Object.defineProperty(navigator, "clipboard", { value: clipboard, configurable: true });
  }
})();"#;

pub const COPY_TEXT: &str = "copy_text";

pub fn copy_asked(text: &str) -> Option<(u64, String)> {
    let asked: serde_json::Value = serde_json::from_str(text).ok()?;
    if asked.get("name")?.as_str()? != COPY_TEXT {
        return None;
    }
    let id = asked.get("id")?.as_u64()?;
    let copied = asked.get("args")?.get("text")?.as_str()?.to_owned();
    Some((id, copied))
}

pub fn copied(id: u64) -> String {
    format!("window.__malaktData({id}, {{\"ok\":null}});")
}

pub const PARTS: &str = "parts";
pub const SAVE_PART: &str = "save_part";
pub const RENDER_MARKDOWN: &str = "render_markdown";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrote {
    Nothing,
    Reloading,
    Quietly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub script: String,
    pub wrote: Wrote,
    pub rest: Vec<malakt_core::direct::Area>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Draft {
    Keep(Option<malakt_core::direct::Draft>),
    Read(Vec<malakt_core::direct::Area>),
}

pub fn draft_asked(text: &str, from: &str) -> Option<(u64, Draft)> {
    if !editing(from) {
        return None;
    }
    let asked: serde_json::Value = serde_json::from_str(text).ok()?;
    let call = asked.get("id")?.as_u64()?;
    let name = asked.get("name")?.as_str()?;
    if name == direct::KEEP {
        let draft = match asked.pointer("/args/draft") {
            None | Some(serde_json::Value::Null) => None,
            Some(draft) => Some(serde_json::from_value(draft.clone()).ok()?),
        };
        return Some((call, Draft::Keep(draft)));
    }
    if name != direct::KEPT {
        return None;
    }
    let shown = asked.pointer("/args/areas")?.clone();
    Some((call, Draft::Read(serde_json::from_value(shown).ok()?)))
}

pub fn draft_answer(call: u64, back: Option<&malakt_core::direct::Back>) -> String {
    let reply = serde_json::json!({ "ok": back });
    format!("window.__malaktData({call}, {reply});")
}

pub fn not_a_reading_tool(name: &str) -> String {
    say!("{name} は使えません。アーティファクトのページから使えるのは、list_ と get_ で始まる読むツールです", name)
}

pub fn answer(text: &str, from: &str, store: &mut Store, unlocked: bool) -> Option<Answer> {
    let asked: serde_json::Value = serde_json::from_str(text).ok()?;
    let id = asked.get("id")?.as_u64()?;
    let page = id_in(from)?;
    let (reply, wrote) = match data_call(&asked, &page, editing(from), store, unlocked) {
        Ok((value, wrote)) => (serde_json::json!({ "ok": value }), wrote),
        Err(error) => (serde_json::json!({ "error": error }), Wrote::Nothing),
    };
    let saved = reply.get("ok").is_some()
        && asked.get("name").and_then(serde_json::Value::as_str) == Some(direct::SAVE);
    let rest = saved
        .then(|| asked.pointer("/args/rest").cloned())
        .flatten()
        .and_then(|rest| serde_json::from_value(rest).ok())
        .unwrap_or_default();
    Some(Answer {
        script: format!("window.__malaktData({id}, {reply});"),
        wrote,
        rest,
    })
}

fn part_json(slot: &str, part: &core::Artifact) -> serde_json::Value {
    let mut out = serde_json::json!({
        "slot": slot,
        "id": part.id,
        "title": part.title,
        "kind": part.kind.as_str(),
        "updated_at": part.updated_at,
        "page": core::part_path(&part.id),
    });
    match part.kind {
        core::Kind::Markdown => {
            out["content"] = serde_json::json!(part.body);
            out["html"] = serde_json::json!(core::markdown_html(&part.body));
        }
        core::Kind::Html => out["content"] = serde_json::json!(part.body),
        core::Kind::Composed => {}
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Barred<'a> {
    NotPart,
    Rewritten(&'a str),
    Locked,
    ArgsShape,
}

impl Barred<'_> {
    pub fn headline(self) -> String {
        match self {
            Self::NotPart => say!("このページの部品ではないので、書けません").into(),
            Self::Rewritten(title) => say!("「{title}」が、書いている間にほかの場所で書き換えられました。ページを読み直してください", title),
            Self::Locked => say!("アプリがロックされています").into(),
            Self::ArgsShape => say!("args はオブジェクトにしてください").into(),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        crate::brief(error) == self.headline()
    }
}

fn save_part(
    args: &serde_json::Value,
    page: &str,
    store: &mut Store,
) -> Result<(serde_json::Value, Wrote), String> {
    let core = |e: malakt_core::Error| e.to_string();
    let text = |name: &str| args.get(name).and_then(serde_json::Value::as_str);
    let id = text("id").ok_or(say!("id が必要です"))?;
    let content = text("content").ok_or(say!("content が必要です"))?;
    if !store.artifact_has_part(page, id).map_err(core)? {
        return Err(Barred::NotPart.headline());
    }
    let part = store.artifact(id).map_err(core)?;
    if part.kind == core::Kind::Composed {
        return Err(say!(
            "ページから書けるのは markdown と html の部品です。「{title}」は組み合わせです",
            title = part.title
        ));
    }
    if args.get("at").and_then(serde_json::Value::as_i64) != Some(part.updated_at) {
        return Err(Barred::Rewritten(&part.title).headline());
    }
    let patch = core::Patch {
        body: Some(content.to_owned()),
        ..Default::default()
    };
    store.undo_mark().map_err(core)?;
    let saved = store.update_artifact(&part.id, &patch).map_err(core)?;
    store.undo_mark().map_err(core)?;
    let quiet = args.get("reload").and_then(serde_json::Value::as_bool) == Some(false);
    let wrote = match (saved.updated_at == part.updated_at, quiet) {
        (true, _) => Wrote::Nothing,
        (false, true) => Wrote::Quietly,
        (false, false) => Wrote::Reloading,
    };
    let mut out = serde_json::json!({ "id": saved.id, "updated_at": saved.updated_at });
    if saved.kind == core::Kind::Markdown {
        out["html"] = serde_json::json!(core::markdown_html(&saved.body));
    }
    Ok((out, wrote))
}

fn data_call(
    asked: &serde_json::Value,
    page: &str,
    editing: bool,
    store: &mut Store,
    unlocked: bool,
) -> Result<(serde_json::Value, Wrote), String> {
    if !unlocked {
        return Err(Barred::Locked.headline());
    }
    let name = asked
        .get("name")
        .and_then(serde_json::Value::as_str)
        .ok_or(say!("name が必要です"))?;
    let args = match asked.get("args") {
        None | Some(serde_json::Value::Null) => serde_json::json!({}),
        Some(args) if args.is_object() => args.clone(),
        Some(_) => return Err(Barred::ArgsShape.headline()),
    };
    match name {
        PARTS => {
            let parts = store.artifact_parts(page).map_err(|e| e.to_string())?;
            let parts = parts.iter().map(|(slot, part)| part_json(slot, part));
            return Ok((parts.collect(), Wrote::Nothing));
        }
        SAVE_PART => return save_part(&args, page, store),
        direct::SAVE => return direct::save(&args, page, editing, store),
        RENDER_MARKDOWN => {
            let markdown = args
                .get("markdown")
                .and_then(serde_json::Value::as_str)
                .ok_or(say!("markdown が必要です"))?;
            return Ok((core::markdown_html(markdown).into(), Wrote::Nothing));
        }
        _ => {}
    }
    if !(crate::api::is_data_only(name) && (name.starts_with("list_") || name.starts_with("get_")))
    {
        return Err(not_a_reading_tool(name));
    }
    let text = store
        .read_only(|store| crate::tools::execute(store, None, name, &args))
        .map_err(|e| e.to_string())??;
    let read = serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text));
    Ok((read, Wrote::Nothing))
}

fn decoded(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn failed(error: &malakt_core::Error) -> Reply {
    Reply {
        status: 500,
        content_type: HTML,
        body: note(
            "",
            &say!(
                "アーティファクトを読めませんでした: {error}",
                error = error.to_string().replace('&', "&amp;").replace('<', "&lt;")
            ),
        ),
        inert: false,
    }
}

fn part_asked<'a>(path: &'a str, prefix: &str) -> Option<(&'a str, &'a str)> {
    let rest = path.strip_prefix(prefix)?;
    let (part, rest) = rest.split_once('/').unwrap_or((rest, ""));
    let named = !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric());
    named.then_some((part, rest))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown<'a> {
    Page,
    Part(&'a str),
    Edit,
    Direct(Option<&'a str>),
    Version(&'a str, i64, Option<&'a str>),
}

impl<'a> Shown<'a> {
    pub fn part(self) -> Option<&'a str> {
        match self {
            Shown::Part(part) => Some(part),
            Shown::Direct(part) | Shown::Version(_, _, part) => part,
            _ => None,
        }
    }
}

pub fn reply(
    host: &str,
    path: &str,
    page: impl FnOnce(&str, Shown) -> malakt_core::Result<String>,
    read_file: impl FnOnce(&str, Shown, &str) -> malakt_core::Result<Option<Vec<u8>>>,
) -> Reply {
    use direct::{DIRECT_PATH, EDIT_PATH};
    let place = format!("{PREFIX}{host}/");
    let Some(id) = id_in(&place) else {
        return not_found();
    };
    let version = version_in(&place);
    let (shown, path) = if let Some((version, n)) = &version {
        match part_asked(path, core::PART_PATH) {
            Some((part, rest)) => (Shown::Version(version, *n, Some(part)), rest),
            None => (Shown::Version(version, *n, None), path),
        }
    } else if path == EDIT_PATH {
        (Shown::Edit, "")
    } else if let Some(rest) = path.strip_prefix(DIRECT_PATH) {
        (Shown::Direct(None), rest)
    } else if let Some((part, rest)) = part_asked(path, core::DIRECT_PART_PATH) {
        (Shown::Direct(Some(part)), rest)
    } else if let Some((part, rest)) = part_asked(path, core::PART_PATH) {
        (Shown::Part(part), rest)
    } else {
        (Shown::Page, path)
    };
    if !matches!(path, "" | "/" | "index.html" | "/index.html") {
        let Some(file) = decoded(path).and_then(|p| core::clean_path(&p).ok()) else {
            return not_found();
        };
        return match read_file(&id, shown, &file) {
            Ok(Some(body)) => Reply {
                status: 200,
                content_type: core::content_type(&file),
                body,
                inert: false,
            },
            Ok(None) | Err(malakt_core::Error::NotFound(_)) => not_found(),
            Err(error) => failed(&error),
        };
    }
    match page(&id, shown) {
        Ok(html) => Reply {
            status: 200,
            content_type: HTML,
            body: html.into_bytes(),
            inert: matches!(shown, Shown::Direct(_)),
        },
        Err(malakt_core::Error::NotFound(_)) => not_found(),
        Err(error) => failed(&error),
    }
}

pub fn shown_from(path: &std::path::Path, id: &str, shown: Shown) -> malakt_core::Result<String> {
    match shown {
        Shown::Page => core::page_over(path, id, None),
        Shown::Part(part) => core::page_over(path, id, Some(part)),
        Shown::Edit => Ok(direct::page(&core::editing_from(path, id)?)),
        Shown::Direct(part) => core::direct_from(path, id, part),
        Shown::Version(version, n, part) => {
            core::history::version_page_from(path, id, version, n, part)
        }
    }
}

pub fn file_from(
    path: &std::path::Path,
    id: &str,
    shown: Shown,
    file: &str,
) -> malakt_core::Result<Option<Vec<u8>>> {
    match shown {
        Shown::Version(version, n, part) => {
            core::history::version_file_from(path, id, version, n, part, file)
        }
        shown => core::read_file_from(path, id, shown.part(), file),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_core::artifact::Kind;
    use malakt_core::Store;

    #[test]
    fn page_places_are_written_and_read_the_same_on_every_os() {
        let url = page_url("01ABCxyz");
        assert_eq!(url, "artifact://a01abcxyz/");
        assert!(is_page(&url));
        assert!(!is_page("https://artifact.example/"));
        assert_eq!(id_in(&url).as_deref(), Some("01abcxyz"));
        assert_eq!(
            id_in("artifact://a01abcxyz/index.html?x#y").as_deref(),
            Some("01abcxyz")
        );
        assert_eq!(canonical("http://artifact.a01abcxyz/"), url);
        assert_eq!(
            id_in("http://artifact.a01abcxyz/").as_deref(),
            Some("01abcxyz")
        );
        assert_eq!(
            canonical("https://ij8nrifm.example/"),
            "https://ij8nrifm.example/"
        );
        if cfg!(windows) {
            assert_eq!(for_engine(&url), "http://artifact.a01abcxyz/");
        } else {
            assert_eq!(for_engine(&url), url);
        }
        assert_eq!(
            for_engine("https://ij8nrifm.example/"),
            "https://ij8nrifm.example/"
        );
        for bad in [
            "artifact:///",
            "artifact://01abc/",
            "artifact://a/",
            "artifact://a01.b/",
            "artifact://a01@evil/",
            "file:///etc/passwd",
            "https://ij8nrifm.example/",
        ] {
            assert_eq!(id_in(bad), None, "{bad}");
        }
        assert_eq!(
            target("malakt-mahoz://artifact/01ABCxyz"),
            Some(url.clone())
        );
        assert_eq!(target("http://artifact.a01abcxyz/"), Some(url.clone()));
        assert_eq!(target("malakt-mahoz://task/01ABC"), None);
        assert_eq!(target("https://ij8nrifm.example/"), None);
    }

    #[test]
    fn each_artifact_has_its_own_host() {
        let (a, b) = (page_url("01A"), page_url("01B"));
        assert_ne!(host(&a), host(&b));
        assert_eq!(host(&a).as_deref(), Some("a01a"));
    }

    #[test]
    fn only_the_page_itself_is_served() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact(None, "かっ", Kind::Html, "<h1>かっ</h1>")
            .unwrap();
        let host = host(&page_url(&made.id)).unwrap();
        let page = reply(
            &host,
            "/",
            |id, _| store.artifact_page(id),
            |_, _, _| Ok(None),
        );
        assert_eq!(page.status, 200);
        let html = String::from_utf8(page.body).unwrap();
        assert!(html.contains("<title>かっ</title>") && html.contains("<h1>かっ</h1>"));
        assert_eq!(
            reply(
                &host,
                "/index.html",
                |id, _| store.artifact_page(id),
                |_, _, _| Ok(None)
            )
            .status,
            200
        );
        for (host, path) in [
            (host.as_str(), "/../data.sqlite3"),
            (host.as_str(), "/etc/passwd"),
            (host.as_str(), "//"),
            ("a01nosuch", "/"),
            ("localhost", "/"),
            ("", "/"),
        ] {
            let got = reply(
                host,
                path,
                |id, _| store.artifact_page(id),
                |_, _, _| Ok(None),
            );
            assert_eq!(got.status, 404, "{host}{path}");
            assert!(!String::from_utf8(got.body).unwrap().contains("かっ"));
        }
    }

    #[test]
    fn files_beside_the_page_are_served_with_their_type() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact_with_files(
                None,
                "かっ",
                Kind::Html,
                "<script src=\"assets/app.js\"></script>",
                &[
                    ("assets/app.js".into(), b"let a = 1;".to_vec()),
                    ("吾輩/猫.yaml".into(), "openapi: 3.1.0".as_bytes().to_vec()),
                ],
            )
            .unwrap();
        let host = host(&page_url(&made.id)).unwrap();
        let get = |path: &str| {
            reply(
                &host,
                path,
                |id, _| store.artifact_page(id),
                |id, _, file| store.artifact_served_file(id, file),
            )
        };
        let page = get("/");
        assert_eq!((page.status, page.content_type), (200, HTML));
        let script = get("/assets/app.js");
        assert_eq!(script.status, 200);
        assert_eq!(script.content_type, "text/javascript; charset=utf-8");
        assert_eq!(script.body, b"let a = 1;");
        let yaml = get("/%E5%90%BE%E8%BC%A9/%E7%8C%AB.yaml");
        assert_eq!(yaml.status, 200);
        assert_eq!(yaml.body, "openapi: 3.1.0".as_bytes());
        for path in ["/assets/nope.js", "/../assets/app.js", "/%ZZ"] {
            assert_eq!(get(path).status, 404, "{path}");
        }
    }

    #[test]
    fn a_composed_page_is_served_with_its_parts_and_the_files_of_its_frame() {
        use malakt_core::artifact::{Composition, Part};
        let mut store = Store::open_in_memory().unwrap();
        let frame = store
            .create_artifact_with_files(
                None,
                "q7xk2mvp",
                Kind::Html,
                "<link rel=\"stylesheet\" href=\"y9fz3wqd.css\"><malakt-slot></malakt-slot>",
                &[("y9fz3wqd.css".into(), b"p{}".to_vec())],
            )
            .unwrap();
        let text = store
            .create_artifact(None, "w3n8c5rd", Kind::Markdown, "吾輩は猫である。")
            .unwrap();
        let wired = Composition {
            frame: Some(frame.id.clone()),
            parts: vec![Part {
                slot: "main".into(),
                id: text.id.clone(),
            }],
        };
        let made = store
            .create_artifact(None, "p5tj2xnc", Kind::Composed, &wired.body())
            .unwrap();
        let host = host(&page_url(&made.id)).unwrap();
        let get = |path: &str| {
            reply(
                &host,
                path,
                |id, _| store.artifact_page(id),
                |id, _, file| store.artifact_served_file(id, file),
            )
        };

        let page = get("/");
        assert_eq!((page.status, page.content_type), (200, HTML));
        let html = String::from_utf8(page.body).unwrap();
        assert!(html.contains("<title>p5tj2xnc</title>"), "{html}");
        assert!(html.contains("<p>吾輩は猫である。</p>"), "{html}");
        assert!(!html.contains("malakt-slot"), "{html}");
        let style = get("/y9fz3wqd.css");
        assert_eq!(style.status, 200);
        assert_eq!(style.content_type, "text/css; charset=utf-8");
        assert_eq!(style.body, b"p{}");
    }

    fn framed(store: &mut Store, frame: &str, title: &str, text: &str) -> (String, String) {
        let (page, part) = store
            .create_framed_markdown(None, title, text, &[], frame)
            .unwrap();
        (page.id, part.id)
    }

    fn asked(
        store: &mut Store,
        page: &str,
        name: &str,
        args: serde_json::Value,
    ) -> (serde_json::Value, Wrote) {
        let asked = serde_json::json!({"id": 5, "name": name, "args": args});
        let answer = answer(&asked.to_string(), &page_url(page), store, true).unwrap();
        let body = answer
            .script
            .strip_prefix("window.__malaktData(5, ")
            .and_then(|s| s.strip_suffix(");"))
            .unwrap_or_else(|| panic!("{}", answer.script));
        (serde_json::from_str(body).unwrap(), answer.wrote)
    }

    #[test]
    fn the_page_script_reads_saves_and_renders_through_the_app() {
        for name in [PARTS, SAVE_PART, RENDER_MARKDOWN] {
            assert!(DATA_SCRIPT.contains(&format!("call(\"{name}\"")), "{name}");
        }
        assert!(DATA_SCRIPT.contains("page + \"/.edit/\""));
        let old = version_url("q7xk2mvp", "z3r8wq", 2);
        let edit = format!("{}.edit/", page_url("q7xk2mvp"));
        let script_host = regex::Regex::new(r"/(\^artifact[^/]*\$)/i").unwrap();
        let shown = script_host.captures(DATA_SCRIPT).unwrap()[1].to_owned();
        let shown = regex::Regex::new(&format!("(?i){shown}")).unwrap();
        let windows = |url: &str| host(url).map(|h| format!("artifact.{h}")).unwrap();
        assert!(shown.is_match(&windows(&old)));
        assert!(shown.is_match(&windows(&page_url("q7xk2mvp"))));
        let back = regex::Regex::new(r"replace\(/(-v[^/]+\$)/i").unwrap();
        let back = back.captures(DATA_SCRIPT).unwrap()[1].to_owned();
        let back = regex::Regex::new(&format!("(?i){back}")).unwrap();
        let page = back
            .replace(host(&old).as_deref().unwrap(), "")
            .into_owned();
        assert_eq!(format!("artifact://{page}/.edit/"), edit);
        assert!(DATA_SCRIPT.contains("Object.freeze({ call, parts, save, render, edit })"));
    }

    #[test]
    fn a_page_reads_and_saves_the_markdown_of_its_own_parts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let layout = "<article><malakt-slot></malakt-slot></article>";
        let frame = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, layout)
            .unwrap()
            .id;
        let (page, part) = framed(&mut store, &frame, "w3n8c5rd", "# 吾輩は猫である。");
        let (other_page, other_part) = framed(&mut store, &frame, "t6rc1vbn", "名前はまだ無い。");

        let (read, wrote) = asked(&mut store, &page, PARTS, serde_json::json!({}));
        assert_eq!(wrote, Wrote::Nothing);
        let at = store.artifact(&part).unwrap().updated_at;
        assert_eq!(
            read["ok"],
            serde_json::json!([{
                "slot": "main", "id": part, "title": "w3n8c5rd", "kind": "markdown",
                "updated_at": at, "page": format!("/.part/{}/", part.to_lowercase()),
                "content": "# 吾輩は猫である。", "html": "<h1>吾輩は猫である。</h1>",
            }])
        );
        assert_eq!(store.artifact(&part).unwrap().updated_at, at);

        let (shown, wrote) = asked(
            &mut store,
            &page,
            RENDER_MARKDOWN,
            serde_json::json!({"markdown": "**どこで生れたか**"}),
        );
        assert_eq!(shown["ok"], "<p><strong>どこで生れたか</strong></p>");
        assert_eq!(wrote, Wrote::Nothing);

        let (saved, wrote) = asked(
            &mut store,
            &page,
            SAVE_PART,
            serde_json::json!({"id": part, "content": "# どこで生れたか", "at": at}),
        );
        assert_eq!(wrote, Wrote::Reloading);
        assert_eq!(saved["ok"]["html"], "<h1>どこで生れたか</h1>");
        let now = store.artifact(&part).unwrap();
        assert_eq!(now.body, "# どこで生れたか");
        assert_eq!(saved["ok"]["updated_at"], now.updated_at);
        assert!(store
            .artifact_page(&page)
            .unwrap()
            .contains("<article><h1>どこで生れたか</h1></article>"));

        let stale = serde_json::json!({"id": part, "content": "とんと見当がつかぬ。", "at": at});
        let (refused, wrote) = asked(&mut store, &page, SAVE_PART, stale);
        let error = refused["error"].as_str().unwrap();
        let title = store.artifact(&part).unwrap().title;
        assert!(Barred::Rewritten(&title).shows(error), "{refused}");
        assert_eq!(wrote, Wrote::Nothing);
        assert_eq!(store.artifact(&part).unwrap().body, "# どこで生れたか");
        let (saved, wrote) = asked(
            &mut store,
            &page,
            SAVE_PART,
            serde_json::json!({
                "id": part, "content": "とんと見当がつかぬ。", "at": now.updated_at, "reload": false,
            }),
        );
        assert_eq!(wrote, Wrote::Quietly);
        assert_eq!(saved["ok"]["html"], "<p>とんと見当がつかぬ。</p>");

        let theirs = store.artifact(&other_part).unwrap();
        let elsewhere = serde_json::json!({
            "id": other_part, "content": "何でも薄暗い", "at": theirs.updated_at,
        });
        let (refused, _) = asked(&mut store, &page, SAVE_PART, elsewhere.clone());
        assert_eq!(refused["error"], Barred::NotPart.headline());
        assert_eq!(store.artifact(&other_part).unwrap(), theirs);
        let layout_at = store.artifact(&frame).unwrap().updated_at;
        let (refused, _) = asked(
            &mut store,
            &page,
            SAVE_PART,
            serde_json::json!({"id": frame, "content": "何でも薄暗い", "at": layout_at}),
        );
        assert_eq!(refused["error"], Barred::NotPart.headline());
        assert_eq!(store.artifact(&frame).unwrap().body, layout);
        let (saved, _) = asked(&mut store, &other_page, SAVE_PART, elsewhere);
        assert_eq!(saved["ok"]["html"], "<p>何でも薄暗い</p>");

        let locked = serde_json::json!({"id": 5, "name": PARTS}).to_string();
        let locked = answer(&locked, &page_url(&page), &mut store, false).unwrap();
        assert!(locked.script.contains(&Barred::Locked.headline()));

        store.undo().unwrap();
        assert_eq!(
            store.artifact(&other_part).unwrap().body,
            "名前はまだ無い。"
        );
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.artifact(&part).unwrap().body, "とんと見当がつかぬ。");
        assert_eq!(
            store.artifact(&other_part).unwrap().body,
            "名前はまだ無い。"
        );
    }

    #[test]
    fn a_page_rewrites_the_html_it_shows_beside_itself_as_a_page() {
        let mut store = Store::open_in_memory().unwrap();
        let layout = "<textarea></textarea><malakt-slot as=\"page\"></malakt-slot>";
        let editor = store
            .create_artifact(None, "q7xk2mvp", Kind::Html, layout)
            .unwrap();
        let game = store
            .create_artifact_with_files(
                None,
                "w3n8c5rd",
                Kind::Html,
                "<canvas></canvas><script src=\"y9fz3wqd.js\"></script>",
                &[("y9fz3wqd.js".into(), b"let a = 1;".to_vec())],
            )
            .unwrap();
        let wired = malakt_core::artifact::Composition {
            frame: Some(editor.id.clone()),
            parts: vec![malakt_core::artifact::Part {
                slot: "main".into(),
                id: game.id.clone(),
            }],
        };
        let made = store
            .create_artifact(None, "p5tj2xnc", Kind::Composed, &wired.body())
            .unwrap();
        let other = store
            .create_artifact(None, "t6rc1vbn", Kind::Html, "<p>何でも薄暗い</p>")
            .unwrap();
        let host = host(&page_url(&made.id)).unwrap();
        let get = |store: &Store, path: &str| {
            reply(
                &host,
                path,
                |id, shown| match shown {
                    Shown::Part(part) => store.artifact_part_page(id, part),
                    _ => store.artifact_page(id),
                },
                |id, shown, file| match shown.part() {
                    Some(part) => store.artifact_part_file(id, part, file),
                    None => store.artifact_served_file(id, file),
                },
            )
        };
        let text = |reply: Reply| String::from_utf8(reply.body).unwrap();

        let beside = core::part_path(&game.id);
        let outer = text(get(&store, "/"));
        assert!(
            outer.contains(&format!("<textarea></textarea><iframe src=\"{beside}\"")),
            "{outer}"
        );
        assert!(!outer.contains("<canvas>"), "{outer}");
        let inner = get(&store, &beside);
        assert_eq!((inner.status, inner.content_type), (200, HTML));
        let inner = text(inner);
        assert!(
            inner.contains("<title>w3n8c5rd</title>") && inner.contains("<canvas></canvas>"),
            "{inner}"
        );
        let script = get(&store, &format!("{beside}y9fz3wqd.js"));
        assert_eq!(script.status, 200);
        assert_eq!(script.body, b"let a = 1;");
        for path in [core::part_path(&other.id), core::part_path(&editor.id)] {
            assert_eq!(get(&store, &path).status, 404, "{path}");
        }

        let (read, _) = asked(&mut store, &made.id, PARTS, serde_json::json!({}));
        assert_eq!(read["ok"][0]["kind"], "html");
        assert_eq!(read["ok"][0]["page"], beside);
        assert_eq!(read["ok"][0]["content"], game.body);
        assert_eq!(read["ok"][0].get("html"), None);
        let (saved, wrote) = asked(
            &mut store,
            &made.id,
            SAVE_PART,
            serde_json::json!({
                "id": game.id, "content": "<p>名前はまだ無い。</p>", "at": game.updated_at,
                "reload": false,
            }),
        );
        assert_eq!(wrote, Wrote::Quietly);
        assert_eq!(saved["ok"].get("html"), None);
        assert!(text(get(&store, &beside)).contains("<p>名前はまだ無い。</p>"));
        let at = store.artifact(&made.id).unwrap().updated_at;
        let (refused, _) = asked(
            &mut store,
            &made.id,
            SAVE_PART,
            serde_json::json!({"id": made.id, "content": "{}", "at": at}),
        );
        assert_eq!(refused["error"], Barred::NotPart.headline());
    }

    #[test]
    fn an_old_version_of_a_page_is_shown_with_the_files_it_had() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact_with_files(
                None,
                "q7xk2mvp",
                Kind::Html,
                "<p>w3nq</p>",
                &[("app.js".into(), b"let a = 1;".to_vec())],
            )
            .unwrap();
        store
            .update_artifact(
                &made.id,
                &core::Patch {
                    body: Some("<p>h2kd</p>".into()),
                    files: vec![("app.js".into(), b"let a = 2;".to_vec())],
                    ..Default::default()
                },
            )
            .unwrap();
        let place = version_url(&made.id, &made.id, 1);
        let lower = made.id.to_ascii_lowercase();
        assert_eq!(place, format!("artifact://a{lower}-v{lower}-1/"));
        assert_eq!(version_in(&place), Some((lower.clone(), 1)));
        assert_eq!(id_in(&place), Some(lower.clone()));
        assert_eq!(version_in(&page_url(&made.id)), None);
        assert_eq!(target(&format!("{place}app.js")), Some(place.clone()));

        let get = |place: &str, path: &str| {
            reply(
                &host(place).unwrap(),
                path,
                |id, shown| match shown {
                    Shown::Version(version, n, part) => {
                        store.artifact_version_page(id, version, n, part)
                    }
                    _ => store.artifact_page(id),
                },
                |id, shown, file| match shown {
                    Shown::Version(version, n, part) => {
                        store.artifact_version_file(id, version, n, part, file)
                    }
                    _ => store.artifact_served_file(id, file),
                },
            )
        };
        let text = |reply: Reply| String::from_utf8(reply.body).unwrap();
        let now = page_url(&made.id);
        assert!(text(get(&place, "/")).contains("<p>w3nq</p>"));
        assert_eq!(get(&place, "/app.js").body, b"let a = 1;");
        assert!(text(get(&now, "/")).contains("<p>h2kd</p>"));
        assert_eq!(get(&now, "/app.js").body, b"let a = 2;");
        assert_eq!(get(&version_url(&made.id, &made.id, 9), "/").status, 404);
    }

    #[test]
    fn pages_copy_text_through_the_app() {
        assert!(DATA_SCRIPT.contains("navigator.clipboard"));
        assert!(DATA_SCRIPT.contains(&format!("call(\"{}\"", FETCH)));
        assert!(DATA_SCRIPT.contains(COPY_TEXT));
        let asked =
            serde_json::json!({"id": 3, "name": COPY_TEXT, "args": {"text": "吾輩は猫である"}});
        assert_eq!(
            copy_asked(&asked.to_string()),
            Some((3, "吾輩は猫である".to_owned()))
        );
        assert_eq!(copied(3), "window.__malaktData(3, {\"ok\":null});");
        let other = serde_json::json!({"id": 4, "name": "list_tasks", "args": {}});
        assert_eq!(copy_asked(&other.to_string()), None);
    }

    #[test]
    fn direct_frames_load_identically_named_files_from_their_own_parts() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("q7xk2mvp.db");
        let mut store = Store::open(&db).unwrap();
        let frame = store
            .create_artifact(
                None,
                "r4ny8zqa",
                Kind::Html,
                r#"<malakt-slot as="page"></malakt-slot>"#,
            )
            .unwrap();
        let file = "w3n8c5rd/t6rc1vbn.css";
        let html = format!(r#"<link rel="stylesheet" href="{file}"><p>吾輩は猫である。</p>"#);
        let parts =
            [("y9fz3wqd", "p{color:red}"), ("p5tj2xnc", "p{color:blue}")].map(|(name, css)| {
                let part = store
                    .create_artifact_with_files(
                        None,
                        name,
                        Kind::Html,
                        &html,
                        &[(file.into(), css.as_bytes().to_vec())],
                    )
                    .unwrap();
                (
                    core::Part {
                        slot: "main".into(),
                        id: part.id,
                    },
                    css,
                )
            });
        let wired = core::Composition {
            frame: Some(frame.id.clone()),
            parts: parts.iter().map(|(part, _)| part.clone()).collect(),
        };
        let made = store
            .create_artifact(None, "k3vn8rtc", Kind::Composed, &wired.body())
            .unwrap();
        let host = host(&page_url(&made.id)).unwrap();
        let get = |path: &str| {
            reply(
                &host,
                path,
                |id, shown| shown_from(&db, id, shown),
                |id, shown, file| file_from(&db, id, shown, file),
            )
        };
        let outer = String::from_utf8(get("/.direct/").body).unwrap();
        for (part, css) in parts {
            let base = core::direct_part_path(&part.id);
            assert!(outer.contains(&format!(r#"sandbox="allow-same-origin" src="{base}""#)));
            let page = get(&base);
            assert!(page.inert);
            assert_eq!(
                String::from_utf8(page.body).unwrap(),
                format!(r#"<!doctype html><meta charset="utf-8">{html}"#)
            );
            assert_eq!(get(&format!("{base}{file}")).body, css.as_bytes());
        }
        let outside = core::direct_part_path(&frame.id);
        assert_eq!(get(&outside).status, 404);
        assert_eq!(get(&format!("{outside}{file}")).status, 404);
    }

    #[test]
    fn a_page_opens_for_rewriting_where_it_is_shown_and_saves_what_was_typed() {
        let mut store = Store::open_in_memory().unwrap();
        let written = "# 吾輩は猫である\n\n名前はまだ無い。\n";
        let made = store
            .create_artifact_with_files(
                None,
                "q7xk2mvp",
                Kind::Markdown,
                written,
                &[("k4pz.png".into(), b"w3n8".to_vec())],
            )
            .unwrap();
        let place = page_url(&made.id);
        let edit = format!("{place}.edit/");
        assert!(editing(&edit) && !editing(&place));
        assert!(page_menu_edit(&place) && !page_menu_edit(&edit));
        assert!(editing(&format!("{WINDOWS_PREFIX}a{}/.edit/", made.id)));
        assert_eq!(shown_url(&edit), place);
        assert_eq!(shown_url(&place), place);

        let host = host(&place).unwrap();
        let get = |store: &Store, path: &str| {
            reply(
                &host,
                path,
                |id, shown| match shown {
                    Shown::Edit => Ok(direct::page(&store.artifact_editing(id)?)),
                    Shown::Direct(None) => store.artifact_direct_page(id),
                    _ => store.artifact_page(id),
                },
                |id, _, file| store.artifact_served_file(id, file),
            )
        };
        let frame = String::from_utf8(get(&store, "/.edit/").body).unwrap();
        assert!(
            frame.contains("<iframe id=\"page\" sandbox=\"allow-same-origin allow-scripts\" src=\"/.direct/\">"),
            "{frame}"
        );
        let about = format!(
            "const about = {{\"id\":\"{}\",\"kind\":\"markdown\",\"at\":{},\"whole\":false,\"saveKeys\":[\"Enter\",\"s\"],\"says\":{{",
            made.id, made.updated_at
        );
        assert!(frame.contains(&about), "{frame}");
        assert!(frame.contains("<title>q7xk2mvp</title>"), "{frame}");
        assert!(!get(&store, "/.edit/").inert && !get(&store, "/").inert);
        assert!(get(&store, "/.direct/").inert);
        let inert = direct::policy(true);
        assert!(inert.ends_with("; script-src 'none'"), "{inert}");
        assert_eq!(inert.matches("script-src").count(), 1, "{inert}");
        assert_eq!(direct::policy(false), core::CSP);
        let shown = String::from_utf8(get(&store, "/.direct/").body).unwrap();
        assert!(
            shown.contains("<h1 data-md=\"0-23\">吾輩は猫である</h1>"),
            "{shown}"
        );
        assert_eq!(get(&store, "/.direct/k4pz.png").body, b"w3n8");
        assert!(!String::from_utf8(get(&store, "/").body)
            .unwrap()
            .contains("data-md"));

        let line = written.find("名前").unwrap();
        let typed = |html: &str| {
            let blocks = serde_json::json!([{"keep": [0, 23]}, {"html": html}]);
            let part = serde_json::json!({"id": made.id, "at": made.updated_at, "blocks": blocks});
            serde_json::json!({"id": 5, "name": direct::SAVE, "args": {"parts": [part]}})
        };
        let said = |answer: Answer| {
            let body = answer.script["window.__malaktData(5, ".len()..].trim_end_matches(");");
            (
                serde_json::from_str::<serde_json::Value>(body).unwrap(),
                answer.wrote,
            )
        };
        let rewritten = typed("<p>名前は<b>まだ</b>無い。</p>").to_string();
        let (refused, wrote) = said(answer(&rewritten, &place, &mut store, true).unwrap());
        assert!(refused["error"].is_string(), "{refused}");
        assert_eq!(wrote, Wrote::Nothing);
        assert_eq!(store.artifact(&made.id).unwrap(), made);

        let kept = serde_json::json!({"keep": [line, written.len() - 1]});
        let same = serde_json::json!({"id": 5, "name": direct::SAVE, "args": {"parts": [
            {"id": made.id, "at": made.updated_at, "blocks": [{"keep": [0, 23]}, kept]}
        ]}});
        let (saved, wrote) = said(answer(&same.to_string(), &edit, &mut store, true).unwrap());
        assert_eq!(saved["ok"]["saved"], 0, "{saved}");
        assert_eq!(wrote, Wrote::Nothing);
        assert_eq!(store.artifact(&made.id).unwrap(), made);

        let (saved, wrote) = said(answer(&rewritten, &edit, &mut store, true).unwrap());
        assert_eq!(saved["ok"]["saved"], 1, "{saved}");
        assert_eq!(wrote, Wrote::Reloading);
        assert_eq!(
            store.artifact(&made.id).unwrap().body,
            "# 吾輩は猫である\n\n名前は**まだ**無い。\n"
        );
        let (stale, _) = said(answer(&rewritten, &edit, &mut store, true).unwrap());
        let title = store.artifact(&made.id).unwrap().title;
        assert!(
            stale["error"]
                .as_str()
                .unwrap()
                .contains(&malakt_core::artifact::rewritten_while_writing(&title)),
            "{stale}"
        );
        assert!(store.undo().unwrap());
        assert_eq!(store.artifact(&made.id).unwrap().body, written);
    }

    #[test]
    fn only_a_save_that_went_through_hands_back_the_writing_it_did_not_send() {
        let mut store = Store::open_in_memory().unwrap();
        let made = store
            .create_artifact(None, "q7xk2mvp", Kind::Markdown, "名前はまだ無い。\n")
            .unwrap();
        let edit = format!("{}{}", page_url(&made.id), &direct::EDIT_PATH[1..]);
        let gone =
            serde_json::json!({"id": "w3n8c5rd", "nth": 0, "at": 7, "html": "<p>どこで</p>"});
        let blocks = serde_json::json!([{"html": "<p>吾輩は猫である。</p>"}]);
        let part = serde_json::json!({"id": made.id, "at": made.updated_at, "blocks": blocks});
        let asked = serde_json::json!({"id": 5, "name": direct::SAVE,
            "args": {"parts": [part], "rest": [gone]}});
        let mut rest = |from: &str| {
            answer(&asked.to_string(), from, &mut store, true)
                .unwrap()
                .rest
        };
        assert!(rest(&page_url(&made.id)).is_empty());
        let left: malakt_core::direct::Area = serde_json::from_value(gone.clone()).unwrap();
        assert_eq!(rest(&edit), [left]);
        assert!(rest(&edit).is_empty());
    }

    #[test]
    fn pages_read_task_data_and_change_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let task = store
            .create_task(None, &malakt_core::TaskDraft::titled("ここで始め"))
            .unwrap();
        let reply = |store: &mut Store, asked: serde_json::Value, unlocked: bool| {
            let answer = answer(&asked.to_string(), &page_url("nosuch"), store, unlocked).unwrap();
            assert_eq!(answer.wrote, Wrote::Nothing);
            let script = answer.script;
            let body = script
                .strip_prefix("window.__malaktData(7, ")
                .and_then(|s| s.strip_suffix(");"))
                .unwrap_or_else(|| panic!("{script}"));
            serde_json::from_str::<serde_json::Value>(body).unwrap()
        };
        let listed = reply(
            &mut store,
            serde_json::json!({"id": 7, "name": "list_tasks", "args": {}}),
            true,
        );
        assert_eq!(listed["ok"]["tasks"][0]["title"], "ここで始め", "{listed}");
        let got = reply(
            &mut store,
            serde_json::json!({"id": 7, "name": "get_task", "args": {"id": task.id}}),
            true,
        );
        assert_eq!(got["ok"]["title"], "ここで始め");
        let workspaces = reply(
            &mut store,
            serde_json::json!({"id": 7, "name": "list_workspaces"}),
            true,
        );
        assert!(workspaces.get("ok").is_some(), "{workspaces}");
        for name in [
            "create_task",
            "delete_task",
            "undo",
            "add_attachment",
            "run_shell",
            "list_nothing",
        ] {
            let refused = reply(
                &mut store,
                serde_json::json!({"id": 7, "name": name, "args": {"title": "x", "id": task.id}}),
                true,
            );
            assert!(
                refused["error"]
                    .as_str()
                    .unwrap()
                    .contains(&not_a_reading_tool(name)),
                "{name}: {refused}"
            );
        }
        let locked = reply(
            &mut store,
            serde_json::json!({"id": 7, "name": "list_tasks"}),
            false,
        );
        assert_eq!(locked["error"], Barred::Locked.headline());
        let bad = reply(
            &mut store,
            serde_json::json!({"id": 7, "name": "list_tasks", "args": [1]}),
            true,
        );
        assert_eq!(bad["error"], Barred::ArgsShape.headline());
        let missing = reply(
            &mut store,
            serde_json::json!({"id": 7, "name": "get_task", "args": {"id": "nosuch"}}),
            true,
        );
        assert!(missing["error"].is_string(), "{missing}");
        assert_eq!(answer("{}", &page_url("nosuch"), &mut store, true), None);
        assert_eq!(
            answer("not json", &page_url("nosuch"), &mut store, true),
            None
        );
        assert_eq!(
            store
                .tasks(malakt_core::Scope::All, &Default::default())
                .unwrap()
                .len(),
            1
        );
    }
}
