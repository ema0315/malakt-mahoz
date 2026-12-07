use std::borrow::Cow;

use malakt_core::artifact::{self as core, Artifact};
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
    pub body: Vec<u8>,
}

const NOT_FOUND: &str = "<!doctype html><meta charset=\"utf-8\"><title>アーティファクト</title>\
<style>:root{color-scheme:light dark}body{font:15px system-ui,sans-serif;display:grid;place-items:center;height:100vh;margin:0;opacity:.7}</style>\
<p>アーティファクトが見つかりません</p>";

fn not_found() -> Reply {
    Reply {
        status: 404,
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
})();"#;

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

pub fn reply(
    host: &str,
    path: &str,
    read: impl FnOnce(&str) -> malakt_core::Result<Artifact>,
) -> Reply {
    let Some(id) = id_in(&format!("{PREFIX}{host}/")) else {
        return not_found();
    };
    if !matches!(path, "" | "/" | "/index.html") {
        return not_found();
    }
    match read(&id) {
        Ok(artifact) => Reply {
            status: 200,
            body: core::page(&artifact).into_bytes(),
        },
        Err(malakt_core::Error::NotFound(_)) => not_found(),
        Err(error) => Reply {
            status: 500,
            body: format!(
                "<!doctype html><meta charset=\"utf-8\"><title>アーティファクト</title>\
                 <p>アーティファクトを読めませんでした: {}</p>",
                error.to_string().replace('&', "&amp;").replace('<', "&lt;")
            )
            .into_bytes(),
        },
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
        let page = reply(&host, "/", |id| store.artifact(id));
        assert_eq!(page.status, 200);
        let html = String::from_utf8(page.body).unwrap();
        assert!(html.contains("<title>かっ</title>") && html.contains("<h1>かっ</h1>"));
        assert_eq!(
            reply(&host, "/index.html", |id| store.artifact(id)).status,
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
            let got = reply(host, path, |id| store.artifact(id));
            assert_eq!(got.status, 404, "{host}{path}");
            assert!(!String::from_utf8(got.body).unwrap().contains("かっ"));
        }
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
