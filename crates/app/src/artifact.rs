//! アーティファクト（AI bot が作るページ）を、アプリ内ブラウザに渡す。
//!
//! ページは `artifact://a<ID>/` という場所で開く。アーティファクトごとにホスト名が違うので、
//! localStorage などの保存先はアーティファクトごとに分かれる。中身は OS のブラウザの部品が
//! 取りに来たときにデータベースから読んで返すので、手元のファイルにはならず、ページからファイルは読めない。

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::time::Duration;

use gpui_kit::{App, AsyncApp};
use malakt_core::artifact::{self as core, Artifact};
use malakt_core::Store;

/// ページの場所のスキーム。
pub const SCHEME: &str = "artifact";
const PREFIX: &str = "artifact://";
/// Windows の WebView2 での、同じ場所の書き方（`artifact://x/` が `http://artifact.x/` になる）。
const WINDOWS_PREFIX: &str = "http://artifact.";

/// アーティファクトのページの場所。
pub fn page_url(id: &str) -> String {
    format!("{PREFIX}a{}/", id.to_ascii_lowercase())
}

/// アーティファクトのページの場所か。
pub fn is_page(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with(PREFIX)
}

/// OS の部品が知らせた場所を、アプリの中での書き方（`artifact://…`）にする。
pub fn canonical(url: &str) -> Cow<'_, str> {
    match strip_ignore_case(url, WINDOWS_PREFIX) {
        Some(rest) => Cow::Owned(format!("{PREFIX}{rest}")),
        None => Cow::Borrowed(url),
    }
}

/// アプリの中での場所を、OS の部品に渡す書き方にする。
pub fn for_engine(url: &str) -> Cow<'_, str> {
    if cfg!(windows) {
        if let Some(rest) = strip_ignore_case(url, PREFIX) {
            return Cow::Owned(format!("{WINDOWS_PREFIX}{rest}"));
        }
    }
    Cow::Borrowed(url)
}

fn strip_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// 場所のホスト名（`artifact://a01ab/x` なら `a01ab`）。アーティファクトのページでなければ `None`。
pub fn host(url: &str) -> Option<String> {
    let url = canonical(url.trim());
    let rest = strip_ignore_case(&url, PREFIX)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// ページの場所が指すアーティファクトの ID（小文字）。
pub fn id_in(url: &str) -> Option<String> {
    let host = host(url)?;
    let id = host.strip_prefix('a')?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())).then(|| id.to_owned())
}

/// 文章に書くリンク（`malakt-mahoz://artifact/<ID>`）か、ページの場所が指すアーティファクトのページの場所。
pub fn target(text: &str) -> Option<String> {
    if let Some(id) = core::id_of(text) {
        return Some(page_url(id));
    }
    id_in(text).map(|id| page_url(&id))
}

/// アプリ内ブラウザで開いたことのあるアーティファクトの ID（小文字、JSON の並び）を覚える設定。
/// 開いたアーティファクトにだけ、ページの保存先（localStorage など）ができる。
pub const OPENED_SETTING: &str = "artifacts.opened";

/// 開いたことのあるアーティファクトの ID（小文字）。
pub fn opened(store: &Store) -> malakt_core::Result<BTreeSet<String>> {
    Ok(store
        .setting(OPENED_SETTING)?
        .and_then(|text| serde_json::from_str::<BTreeSet<String>>(&text).ok())
        .unwrap_or_default())
}

fn store_opened(store: &mut Store, ids: &BTreeSet<String>) -> malakt_core::Result<()> {
    let text = serde_json::to_string(ids).unwrap_or_else(|_| "[]".into());
    store.set_setting(OPENED_SETTING, Some(&text))
}

/// アーティファクト `id` を開いたことを覚える。もう覚えていれば、書き込まない。
pub fn remember_opened(store: &mut Store, id: &str) -> malakt_core::Result<()> {
    let mut ids = opened(store)?;
    if ids.insert(id.to_ascii_lowercase()) {
        store_opened(store, &ids)?;
    }
    Ok(())
}

/// 開いたことがあり、今はもうないアーティファクト。ページの保存先が残っている。
pub fn orphans(store: &Store) -> malakt_core::Result<Vec<String>> {
    let alive: BTreeSet<String> = store
        .artifacts()?
        .into_iter()
        .map(|a| a.id.to_ascii_lowercase())
        .collect();
    Ok(opened(store)?
        .into_iter()
        .filter(|id| !alive.contains(id))
        .collect())
}

/// 消し終わった ID を、覚えている並びから外す。
fn forget_opened(store: &mut Store, done: &[String]) -> malakt_core::Result<()> {
    let mut ids = opened(store)?;
    let before = ids.len();
    for id in done {
        ids.remove(id);
    }
    if ids.len() != before {
        store_opened(store, &ids)?;
    }
    Ok(())
}

/// 消したアーティファクトのページで動かし、保存先（localStorage・sessionStorage・IndexedDB・
/// Cache Storage）を空にする。終わると [`malakt_ai::page::POLL`] で読める印を置く。
pub const CLEAR_SCRIPT: &str = "(async () => {\
  try {\
    localStorage.clear();\
    sessionStorage.clear();\
    if (window.indexedDB && indexedDB.databases) {\
      for (const db of await indexedDB.databases()) { if (db.name) indexedDB.deleteDatabase(db.name); }\
    }\
    if (window.caches) { for (const key of await caches.keys()) await caches.delete(key); }\
    window.__malaktRead = { done: true };\
  } catch (e) {\
    window.__malaktRead = { done: true, error: String(e) };\
  }\
})();";

/// アプリを開いてから、片付けを始めるまで待つ長さ。開いてすぐの仕事の邪魔をしない。
const SWEEP_AFTER: Duration = Duration::from_secs(20);

/// 消したアーティファクトのページの保存先を、アプリを開いたときに片付ける。
///
/// 消したアーティファクトは `Ctrl/⌘ + Z` で戻せるので、消したときには片付けない。戻せる記録は
/// メモリの中にだけあり、アプリを閉じると消えるので、次にアプリを開いたときに片付ける。
/// ページを見せずに開いて（[`crate::browser::read_hidden`]）、ページの中で保存先を空にする。
pub fn sweep_storage(cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SWEEP_AFTER).await;
        sweep_now(cx).await;
    })
    .detach();
}

/// 消したアーティファクトのページの保存先を、今すぐ片付ける。消せなかったものは覚えたままにし、
/// 次にアプリを開いたときにもう一度消す。失敗は画面のエラーに出す。
pub async fn sweep_now(cx: &mut AsyncApp) {
    let db = cx.update(|cx| crate::db::shared(cx));
    let found = db.read_with(cx, |db, _| orphans(&db.store));
    let ids = match found {
        Ok(ids) => ids,
        Err(error) => {
            report(
                &db,
                format!("消したアーティファクトを調べられませんでした: {error}"),
                cx,
            );
            return;
        }
    };
    let mut done = Vec::new();
    let mut failed = Vec::new();
    for id in ids {
        let read = malakt_ai::page::Read {
            url: page_url(&id),
            script: CLEAR_SCRIPT.to_owned(),
            settle: false,
        };
        match crate::browser::read_hidden(read, cx).await {
            Ok(result) => match result.get("error").and_then(serde_json::Value::as_str) {
                Some(error) => failed.push(format!("{id}: {error}")),
                None => done.push(id),
            },
            Err(error) => failed.push(format!("{id}: {error}")),
        }
    }
    let forgot = db.update(cx, |db, _| forget_opened(&mut db.store, &done));
    if let Err(error) = forgot {
        failed.push(format!("片付けたことを保存できませんでした: {error}"));
    }
    if !failed.is_empty() {
        report(
            &db,
            format!(
                "消したアーティファクトのページの保存先を消せませんでした（次にアプリを開いたときにもう一度消します）: {}",
                failed.join("、")
            ),
            cx,
        );
    }
}

fn report(db: &gpui_kit::Entity<crate::db::Db>, error: String, cx: &mut AsyncApp) {
    db.update(cx, |db, cx| {
        let n = db.artifact_error.as_ref().map_or(0, |(n, _)| *n) + 1;
        db.artifact_error = Some((n, error));
        cx.notify();
    });
}

/// OS の部品に返すもの。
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

/// アーティファクトのページがアプリに送る、データを読む頼みの頭。
pub const DATA_PREFIX: &str = "data:";

/// アーティファクトのページに `window.malakt.call(name, args)` を置くスクリプト。ほかのページでは何もしない。
/// 頼みは `data:{"id": 1, "name": "list_tasks", "args": {}}` でアプリに送り、アプリが
/// `window.__malaktData(id, {"ok": …} か {"error": "…"})` を動かして答える。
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

/// ページからの頼み（[`DATA_PREFIX`] の後ろ）に答えるスクリプト。読むツール（`list_` と `get_` で
/// 始まるもの。PC のファイルを読むものと、アプリの中の AI だけのものは除く）だけを、読むだけの
/// データベースで動かす。ロック中は読ませない。答えの ID が読めない頼みには `None`。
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

/// `host` と `path` の場所に返すページ。`read` は ID からアーティファクトを読む。
/// ページは 1 枚だけで、ほかのパスには何も置いていない。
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
        // Windows の部品が知らせる書き方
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
        // 文章に書くリンクからも、ページの場所からも、同じ場所になる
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
            .create_artifact(None, "と信", Kind::Html, "<h1>と信</h1>")
            .unwrap();
        let host = host(&page_url(&made.id)).unwrap();
        let page = reply(&host, "/", |id| store.artifact(id));
        assert_eq!(page.status, 200);
        let html = String::from_utf8(page.body).unwrap();
        assert!(html.contains("<title>と信</title>") && html.contains("<h1>と信</h1>"));
        assert_eq!(
            reply(&host, "/index.html", |id| store.artifact(id)).status,
            200
        );
        // ほかのパス、ほかのホスト、ない ID には何も返さない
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
            assert!(!String::from_utf8(got.body).unwrap().contains("と信"));
        }
    }

    /// ページからは読むツールだけが動き、書くツール・PC のファイルを読むツール・アプリの中の AI
    /// だけのツールは断る。ロック中は何も読ませない。
    #[test]
    fn pages_read_task_data_and_change_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let task = store
            .create_task(
                None,
                &malakt_core::TaskDraft {
                    title: "深く自覚す".into(),
                    ..Default::default()
                },
            )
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
        assert_eq!(listed["ok"]["tasks"][0]["title"], "深く自覚す", "{listed}");
        let got = reply(
            &mut store,
            serde_json::json!({"id": 7, "name": "get_task", "args": {"id": task.id}}),
            true,
        );
        assert_eq!(got["ok"]["title"], "深く自覚す");
        // 引数を省いてもよい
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
        // ツールの失敗は、そのまま返す
        let missing = reply(
            &mut store,
            serde_json::json!({"id": 7, "name": "get_task", "args": {"id": "nosuch"}}),
            true,
        );
        assert!(missing["error"].is_string(), "{missing}");
        // 答える先の ID がない頼みには答えない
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
