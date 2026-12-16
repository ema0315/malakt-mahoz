use std::borrow::Cow;

use malakt_core::artifact as core;
use malakt_core::Store;

pub const SCHEME: &str = "artifact";
const PREFIX: &str = "artifact://";
const WINDOWS_PREFIX: &str = "http://artifact.";

pub fn page_url(id: &str) -> String {
    format!("{PREFIX}a{}/", id.to_ascii_lowercase())
}

pub fn is_page(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with(PREFIX)
}

const SERVED: [(&str, &str); 2] = [
    (PREFIX, WINDOWS_PREFIX),
    (
        crate::attachment_page::PREFIX,
        crate::attachment_page::WINDOWS_PREFIX,
    ),
];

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
    let id = host.strip_prefix('a')?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())).then(|| id.to_owned())
}

pub fn target(text: &str) -> Option<String> {
    if let Some(id) = core::id_of(text) {
        return Some(page_url(id));
    }
    id_in(text).map(|id| page_url(&id))
}

pub struct Reply {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

const HTML: &str = "text/html; charset=utf-8";

const NOT_FOUND: &str = "<!doctype html><meta charset=\"utf-8\"><title>アーティファクト</title>\
<style>:root{color-scheme:light dark}body{font:15px system-ui,sans-serif;display:grid;place-items:center;height:100vh;margin:0;opacity:.7}</style>\
<p>アーティファクトが見つかりません</p>";

fn not_found() -> Reply {
    Reply {
        status: 404,
        content_type: HTML,
        body: NOT_FOUND.as_bytes().to_vec(),
    }
}

pub const DATA_PREFIX: &str = "data:";

pub const DATA_SCRIPT: &str = r#"(() => {
  const here = location.protocol === "artifact:" ||
    (location.protocol === "http:" && /^artifact\.a[0-9a-z]+$/i.test(location.hostname));
  if (!here || window.top !== window) return;
  const waiting = new Map();
  let next = 0;
  Object.defineProperty(window, "__malaktData", {
    value: (id, reply) => {
      const wait = waiting.get(id);
      if (!wait) return;
      waiting.delete(id);
      if (reply && "ok" in reply) wait.resolve(reply.ok);
      else wait.reject(new Error((reply && reply.error) || "読めませんでした"));
    },
  });
  const call = (name, args) => new Promise((resolve, reject) => {
    if (typeof name !== "string") { reject(new TypeError("name は文字にしてください")); return; }
    const id = ++next;
    waiting.set(id, { resolve, reject });
    try {
      window.ipc.postMessage("data:" + JSON.stringify({ id, name, args: args || {} }));
    } catch (e) {
      waiting.delete(id);
      reject(e);
    }
  });
  Object.defineProperty(window, "malakt", { value: Object.freeze({ call }) });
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
    if (request.signal && request.signal.aborted) throw new DOMException("中止しました", "AbortError");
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
      readText: () => Promise.reject(new DOMException("クリップボードは読めません", "NotAllowedError")),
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

pub fn answer(text: &str, store: &mut Store, unlocked: bool) -> Option<String> {
    let asked: serde_json::Value = serde_json::from_str(text).ok()?;
    let id = asked.get("id")?.as_u64()?;
    let reply = match data_call(&asked, store, unlocked) {
        Ok(value) => serde_json::json!({ "ok": value }),
        Err(error) => serde_json::json!({ "error": error }),
    };
    Some(format!("window.__malaktData({id}, {reply});"))
}

fn data_call(
    asked: &serde_json::Value,
    store: &mut Store,
    unlocked: bool,
) -> Result<serde_json::Value, String> {
    if !unlocked {
        return Err("アプリがロックされています".into());
    }
    let name = asked
        .get("name")
        .and_then(serde_json::Value::as_str)
        .ok_or("name が必要です")?;
    let args = match asked.get("args") {
        None | Some(serde_json::Value::Null) => serde_json::json!({}),
        Some(args) if args.is_object() => args.clone(),
        Some(_) => return Err("args はオブジェクトにしてください".into()),
    };
    if crate::plugins::allowed(name, &[malakt_plugins::Permission::Read]).is_err() {
        return Err(format!(
            "{name} は使えません。アーティファクトのページから使えるのは、list_ と get_ で始まる読むツールです"
        ));
    }
    let text = store
        .read_only(|store| malakt_ai::tools::execute(store, None, name, &args))
        .map_err(|e| e.to_string())??;
    Ok(serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text)))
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
        body: format!(
            "<!doctype html><meta charset=\"utf-8\"><title>アーティファクト</title>\
             <p>アーティファクトを読めませんでした: {}</p>",
            error.to_string().replace('&', "&amp;").replace('<', "&lt;")
        )
        .into_bytes(),
    }
}

type Unsaved = Vec<(String, String)>;

static UNSAVED: std::sync::Mutex<Vec<(String, Unsaved)>> = std::sync::Mutex::new(Vec::new());

pub fn view_key() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    format!(
        "page-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

pub fn set_unsaved(view: &str, bodies: Unsaved) {
    let mut all = UNSAVED.lock().unwrap_or_else(|held| held.into_inner());
    all.retain(|(of, _)| of != view);
    if !bodies.is_empty() {
        all.push((view.to_owned(), bodies));
    }
}

pub fn unsaved(view: &str, id: &str) -> Option<String> {
    let all = UNSAVED.lock().unwrap_or_else(|held| held.into_inner());
    all.iter()
        .filter(|(of, _)| of == view)
        .flat_map(|(_, bodies)| bodies)
        .find(|(of, _)| of.eq_ignore_ascii_case(id))
        .map(|(_, body)| body.clone())
}

pub fn reply(
    host: &str,
    path: &str,
    page: impl FnOnce(&str) -> malakt_core::Result<String>,
    read_file: impl FnOnce(&str, &str) -> malakt_core::Result<Option<Vec<u8>>>,
) -> Reply {
    let Some(id) = id_in(&format!("{PREFIX}{host}/")) else {
        return not_found();
    };
    if !matches!(path, "" | "/" | "/index.html") {
        let Some(file) = decoded(path).and_then(|p| core::clean_path(&p).ok()) else {
            return not_found();
        };
        return match read_file(&id, &file) {
            Ok(Some(body)) => Reply {
                status: 200,
                content_type: core::content_type(&file),
                body,
            },
            Ok(None) | Err(malakt_core::Error::NotFound(_)) => not_found(),
            Err(error) => failed(&error),
        };
    }
    match page(&id) {
        Ok(html) => Reply {
            status: 200,
            content_type: HTML,
            body: html.into_bytes(),
        },
        Err(malakt_core::Error::NotFound(_)) => not_found(),
        Err(error) => failed(&error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_core::artifact::Kind;
    use malakt_core::Store;

    #[test]
    fn what_one_page_is_writing_shows_in_that_page_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let made = store
            .create_artifact(None, "q7xk2mvp", Kind::Markdown, "吾輩は猫である。")
            .unwrap();
        let (one, other) = (view_key(), view_key());
        assert_ne!(one, other);
        set_unsaved(&one, vec![(made.id.clone(), "名前はまだ無い。".into())]);
        set_unsaved(&other, vec![(made.id.clone(), "どこで生れたか".into())]);
        let page = |view: &str| {
            let unsaved = |id: &str| unsaved(view, id);
            malakt_core::artifact::page_over(&path, &made.id, &unsaved).unwrap()
        };
        assert!(page(&one).contains("名前はまだ無い。"));
        assert!(!page(&one).contains("どこで生れたか"));
        assert!(page(&other).contains("どこで生れたか"));
        assert_eq!(
            unsaved(&one, &made.id.to_ascii_uppercase()).as_deref(),
            Some("名前はまだ無い。")
        );
        set_unsaved(&one, Vec::new());
        assert!(page(&one).contains("吾輩は猫である。"));
        assert!(page(&other).contains("どこで生れたか"));
        set_unsaved(&other, Vec::new());
        assert!(page(&other).contains("吾輩は猫である。"));
    }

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
        let page = reply(&host, "/", |id| store.artifact_page(id), |_, _| Ok(None));
        assert_eq!(page.status, 200);
        let html = String::from_utf8(page.body).unwrap();
        assert!(html.contains("<title>かっ</title>") && html.contains("<h1>かっ</h1>"));
        assert_eq!(
            reply(
                &host,
                "/index.html",
                |id| store.artifact_page(id),
                |_, _| Ok(None)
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
            let got = reply(host, path, |id| store.artifact_page(id), |_, _| Ok(None));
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
                |id| store.artifact_page(id),
                |id, file| store.artifact_served_file(id, file),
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
                |id| store.artifact_page(id),
                |id, file| store.artifact_served_file(id, file),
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

    #[test]
    fn pages_copy_text_through_the_app() {
        assert!(DATA_SCRIPT.contains("navigator.clipboard"));
        assert!(DATA_SCRIPT.contains(&format!("call(\"{}\"", crate::artifact_net::FETCH)));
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
    fn pages_read_task_data_and_change_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let task = store
            .create_task(None, &malakt_core::TaskDraft::titled("ここで始め"))
            .unwrap();
        let reply = |store: &mut Store, asked: serde_json::Value, unlocked: bool| {
            let script = answer(&asked.to_string(), store, unlocked).unwrap();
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
                refused["error"].as_str().unwrap().contains("list_ と get_"),
                "{name}: {refused}"
            );
        }
        let locked = reply(
            &mut store,
            serde_json::json!({"id": 7, "name": "list_tasks"}),
            false,
        );
        assert_eq!(locked["error"], "アプリがロックされています");
        let bad = reply(
            &mut store,
            serde_json::json!({"id": 7, "name": "list_tasks", "args": [1]}),
            true,
        );
        assert_eq!(bad["error"], "args はオブジェクトにしてください");
        let missing = reply(
            &mut store,
            serde_json::json!({"id": 7, "name": "get_task", "args": {"id": "nosuch"}}),
            true,
        );
        assert!(missing["error"].is_string(), "{missing}");
        assert_eq!(answer("{}", &mut store, true), None);
        assert_eq!(answer("not json", &mut store, true), None);
        assert_eq!(
            store
                .tasks(malakt_core::Scope::All, &Default::default())
                .unwrap()
                .len(),
            1
        );
    }
}
