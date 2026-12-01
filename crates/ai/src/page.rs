//! GitHub・GitLab などの Git ホスティング・Slack のリンクを、アプリ内ブラウザのログインで読む。
//!
//! `gh` や Slack CLI で読めなかったときの、もう 1 つの読み方。ここではページの場所と、
//! ページの中で動かすスクリプト、その結果の読み方だけを作る。ページを開くのはアプリの側。
//!
//! スクリプトは結果を `window.__malaktRead` に置き、アプリは [`POLL`] で置かれるまで見に行く
//! （ブラウザの部品は、通信を待つスクリプトの結果を返さない）。

use serde_json::Value;

use crate::{forge, github, slack};

/// AI に渡すページの文字の上限。
pub const MAX_CHARS: usize = 20_000;

/// 結果が置かれたかを見るスクリプト。
pub const POLL: &str = "JSON.stringify(window.__malaktRead || null)";

/// Slack にログインしたブラウザが、ワークスペースごとのログインを置いている場所。
/// ここを開いて、ページの中から Slack の API を呼ぶ（軽いページなので、Slack の画面は起動しない）。
const SLACK_PAGE: &str = "https://app.slack.com/robots.txt";

/// 1 回の読み取り。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// 開くページ。
    pub url: String,
    /// 読み込みが終わったあとに、ページの中で 1 回動かすスクリプト。
    pub script: String,
    /// 読み込みが終わったあと、ページが中身を並べ終わるのを待つか。
    /// ページの中身を読まない（API を呼ぶだけの）ときは待たない。
    pub settle: bool,
}

/// GitHub のページを開いて、本文の文字を読む。
pub fn github(link: &github::Link) -> Read {
    Read {
        url: link.url(),
        script: GITHUB_SCRIPT.to_owned(),
        settle: true,
    }
}

const GITHUB_SCRIPT: &str = r##"(() => {
  const login = document.querySelector('meta[name="user-login"]');
  // リポジトリのメニューを除いた、ページの中身。なければページ全体
  const main = document.querySelector("#repo-content-pjax-container, #repo-content-turbo-frame")
    || document.querySelector("main")
    || document.body;
  window.__malaktRead = {
    done: true,
    url: location.href,
    title: document.title,
    signedIn: !!(login && login.content),
    text: main ? main.innerText : ""
  };
})()"##;

/// GitLab などの Git ホスティングと Subversion（http / https のもの）のページを開いて、本文の文字を読む。
pub fn forge(link: &forge::Link) -> Read {
    Read {
        url: link.url(),
        script: FORGE_SCRIPT.to_owned(),
        settle: true,
    }
}

const FORGE_SCRIPT: &str = r##"(() => {
  const main = document.querySelector("main, #content-body, [role=main]") || document.body;
  window.__malaktRead = {
    done: true,
    url: location.href,
    title: document.title,
    text: main ? main.innerText : ""
  };
})()"##;

/// ログインのページのパス（GitLab、Gitea / Forgejo、Bitbucket Data Center）。
const SIGN_IN_PATHS: [&str; 4] = ["/users/sign_in", "/user/login", "/login", "/session"];

/// Git ホスティングのページを読んだ結果を、AI に渡す文章にする。
pub fn forge_text(link: &forge::Link, page: &Value) -> Result<String, String> {
    let text = |key: &str| page.get(key).and_then(Value::as_str).unwrap_or_default();
    let (url, title, body) = (text("url"), text("title"), text("text").trim());
    let name = link.service.name();
    let signed_out = format!("アプリ内ブラウザで {name} にログインしていません");
    let host = |u: &str| {
        u.split_once("://")
            .map(|(_, rest)| {
                rest.split(['/', '?', '#'])
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase()
            })
            .unwrap_or_default()
    };
    // ログインのために、別のホスト（Atlassian や Microsoft のログイン）へ移った
    if host(url) != host(&link.url()) {
        return Err(signed_out);
    }
    let path = url
        .split_once("://")
        .and_then(|(_, rest)| rest.find('/').map(|at| &rest[at..]))
        .unwrap_or_default()
        .to_ascii_lowercase();
    if SIGN_IN_PATHS.iter().any(|p| path.contains(p)) {
        return Err(signed_out);
    }
    if body.is_empty() {
        return Err(format!("{name} のページに文字がありませんでした"));
    }
    let total = body.chars().count();
    let mut out = format!("{title}\n{url}\n\n");
    out.extend(body.chars().take(MAX_CHARS));
    if total > MAX_CHARS {
        out.push_str(&format!(
            "\n…（全 {total} 文字のうち、はじめの {MAX_CHARS} 文字）"
        ));
    }
    Ok(out)
}

/// Slack のメッセージとスレッドを、ブラウザのログインで Slack の API から読む。
/// 返ってくる JSON は Slack CLI と同じ形なので、[`slack::Link::format_response`] で読める。
pub fn slack(link: &slack::Link) -> Read {
    let params: Vec<[String; 2]> = link
        .api_params()
        .into_iter()
        .map(|(key, value)| [key.to_owned(), value])
        .collect();
    let script = SLACK_SCRIPT
        .replace("__HOST__", &Value::from(link.host.as_str()).to_string())
        .replace(
            "__PARAMS__",
            &serde_json::to_string(&params).unwrap_or_else(|_| "[]".into()),
        );
    Read {
        url: SLACK_PAGE.to_owned(),
        script,
        settle: false,
    }
}

/// ログインの印（トークン）はページの外に出さない。ページの中で API を呼び、返事だけを置く。
const SLACK_SCRIPT: &str = r#"(() => {
  const finish = (value) => { window.__malaktRead = Object.assign({ done: true }, value); };
  try {
    const host = __HOST__;
    if (location.host !== "app.slack.com") return finish({ error: "moved", url: location.href });
    const config = JSON.parse(localStorage.getItem("localConfig_v2") || "null");
    const teams = config && config.teams ? Object.values(config.teams).filter((t) => t && t.token) : [];
    const hostOf = (team) => { try { return new URL(team.url).host; } catch (_) { return ""; } };
    const team = teams.find((t) => hostOf(t) === host)
      || teams.find((t) => t.domain + ".slack.com" === host)
      || (teams.length === 1 ? teams[0] : null);
    if (!team) return finish({ error: teams.length ? "workspace" : "signed_out" });
    const body = new URLSearchParams(__PARAMS__);
    body.set("token", team.token);
    window.__malaktRead = { done: false };
    fetch(new URL("/api/conversations.replies", team.url || ("https://" + host + "/")), {
      method: "POST",
      body,
      credentials: "include"
    })
      .then((response) => response.text())
      .then((text) => finish({ body: text }), (e) => finish({ error: "network", detail: String(e) }));
  } catch (e) {
    finish({ error: "script", detail: String(e) });
  }
})()"#;

/// [`POLL`] の結果。まだ置かれていなければ `None`。
pub fn parse_poll(raw: &str) -> Option<Value> {
    // スクリプトの結果は、文字列を JSON にしたもの（さらに JSON の文字列に包まれる）
    let value = match serde_json::from_str::<Value>(raw).ok()? {
        Value::String(text) => serde_json::from_str(&text).ok()?,
        value => value,
    };
    (value.get("done").and_then(Value::as_bool) == Some(true)).then_some(value)
}

/// GitHub のページを読んだ結果を、AI に渡す文章にする。
pub fn github_text(link: &github::Link, page: &Value) -> Result<String, String> {
    let text = |key: &str| page.get(key).and_then(Value::as_str).unwrap_or_default();
    let signed_in = page.get("signedIn").and_then(Value::as_bool) == Some(true);
    let (url, title, body) = (text("url"), text("title"), text("text").trim());
    let path = url
        .strip_prefix("https://github.com")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let signed_out = "アプリ内ブラウザで GitHub にログインしていません".to_owned();
    if !url.starts_with("https://github.com/") {
        return Err(format!("GitHub ではないページに移りました: {url}"));
    }
    if path.starts_with("/login") || path.starts_with("/session") {
        return Err(signed_out);
    }
    if title.starts_with("Page not found") {
        return Err(if signed_in {
            format!("GitHub にページがありませんでした: {}", link.url())
        } else {
            signed_out
        });
    }
    if body.is_empty() {
        return Err("GitHub のページに文字がありませんでした".into());
    }
    let total = body.chars().count();
    let mut out = format!("{title}\n{url}\n\n");
    out.extend(body.chars().take(MAX_CHARS));
    if total > MAX_CHARS {
        out.push_str(&format!(
            "\n…（全 {total} 文字のうち、はじめの {MAX_CHARS} 文字）"
        ));
    }
    Ok(out)
}

/// Slack の API をページの中から呼んだ結果を、AI に渡す文章にする。
pub fn slack_text(
    link: &slack::Link,
    page: &Value,
    time: impl Fn(i64) -> String,
) -> Result<String, String> {
    let text = |key: &str| page.get(key).and_then(Value::as_str).unwrap_or_default();
    match text("error") {
        "" => {}
        "signed_out" => return Err("アプリ内ブラウザで Slack にログインしていません".into()),
        "workspace" => {
            return Err(format!(
                "アプリ内ブラウザで {} にログインしていません",
                link.host
            ))
        }
        "moved" => return Err(format!("Slack ではないページに移りました: {}", text("url"))),
        "network" => return Err(format!("Slack に接続できませんでした: {}", text("detail"))),
        _ => {
            return Err(format!(
                "Slack を読むスクリプトが失敗しました: {}",
                text("detail")
            ))
        }
    }
    link.format_response(text("body"), time)
        .map_err(|e| e.replace("Slack CLI の出力", "Slack の返事"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn slack_link() -> slack::Link {
        slack::parse_link("https://t54mo7v4.slack.com/archives/C0123ABCD/p1700000000123456")
            .unwrap()
    }

    fn github_link() -> github::Link {
        github::parse_link("https://github.com/v45vilpg/app/issues/12").unwrap()
    }

    #[test]
    fn a_git_host_page_becomes_text() {
        let link = forge::parse_link("https://gitlab.com/v45vilpg/app/-/issues/12").unwrap();
        let read = forge(&link);
        assert_eq!(read.url, "https://gitlab.com/v45vilpg/app/-/issues/12");
        assert!(read.settle);
        let page = |url: &str, text: &str| json!({"done": true, "url": url, "title": "を行使しその", "text": text});
        let ok = forge_text(
            &link,
            &page("https://gitlab.com/v45vilpg/app/-/issues/12", " 本文 "),
        )
        .unwrap();
        assert_eq!(
            ok,
            "を行使しその\nhttps://gitlab.com/v45vilpg/app/-/issues/12\n\n本文"
        );
        assert_eq!(
            forge_text(&link, &page("https://gitlab.com/users/sign_in", "ログイン")).unwrap_err(),
            "アプリ内ブラウザで GitLab にログインしていません"
        );
        let bitbucket = forge::parse_link("https://bitbucket.org/w/r/pull-requests/1").unwrap();
        assert_eq!(
            forge_text(&bitbucket, &page("https://id.atlassian.com/login", "x")).unwrap_err(),
            "アプリ内ブラウザで Bitbucket にログインしていません"
        );
        assert_eq!(
            forge_text(
                &link,
                &page("https://gitlab.com/v45vilpg/app/-/issues/12", "")
            )
            .unwrap_err(),
            "GitLab のページに文字がありませんでした"
        );
    }

    #[test]
    fn the_slack_script_asks_for_the_thread_of_the_link() {
        let read = slack(&slack_link());
        assert_eq!(read.url, "https://app.slack.com/robots.txt");
        assert!(read
            .script
            .contains(r#"const host = "t54mo7v4.slack.com";"#));
        assert!(read.script.contains(r#"["channel","C0123ABCD"]"#));
        assert!(read.script.contains(r#"["ts","1700000000.123456"]"#));
        assert!(!read.script.contains("__HOST__") && !read.script.contains("__PARAMS__"));
    }

    #[test]
    fn the_poll_waits_until_the_result_is_there() {
        assert_eq!(parse_poll("null"), None);
        assert_eq!(parse_poll(r#""null""#), None);
        assert_eq!(parse_poll(r#""{\"done\":false}""#), None);
        let done = parse_poll(r#""{\"done\":true,\"body\":\"x\"}""#).unwrap();
        assert_eq!(done["body"], "x");
        // 部品によっては、包まずに返す
        assert!(parse_poll(r#"{"done":true}"#).is_some());
    }

    #[test]
    fn a_slack_thread_reads_like_the_cli() {
        let body = json!({"ok": true, "messages": [
            {"ts": "1700000000.123456", "user": "U1", "text": "われらはこれに反す"},
        ]})
        .to_string();
        let text = slack_text(&slack_link(), &json!({"done": true, "body": body}), |_| {
            "11/15".into()
        })
        .unwrap();
        assert!(text.contains("われらはこれに反す"), "{text}");
    }

    #[test]
    fn slack_failures_say_what_is_missing() {
        let link = slack_link();
        let fail = |page: Value| slack_text(&link, &page, |_| String::new()).unwrap_err();
        assert_eq!(
            fail(json!({"done": true, "error": "signed_out"})),
            "アプリ内ブラウザで Slack にログインしていません"
        );
        assert_eq!(
            fail(json!({"done": true, "error": "workspace"})),
            "アプリ内ブラウザで t54mo7v4.slack.com にログインしていません"
        );
        let refused = json!({"ok": false, "error": "channel_not_found"}).to_string();
        assert_eq!(
            fail(json!({"done": true, "body": refused})),
            "Slack が断りました: channel_not_found"
        );
        assert_eq!(
            fail(json!({"done": true, "body": "<html>"})),
            "Slack の返事を読めませんでした"
        );
    }

    #[test]
    fn a_github_page_becomes_text() {
        let page = json!({
            "done": true,
            "url": "https://github.com/v45vilpg/app/issues/12",
            "title": "を行使しその · Issue #12 · v45vilpg/app",
            "signedIn": true,
            "text": "を行使しその\nらは平和…",
        });
        let text = github_text(&github_link(), &page).unwrap();
        assert!(text.starts_with(
            "を行使しその · Issue #12 · v45vilpg/app\nhttps://github.com/v45vilpg/app/issues/12\n\n"
        ));
        assert!(text.ends_with("らは平和…"));
    }

    #[test]
    fn a_long_github_page_is_clipped() {
        let page = json!({
            "done": true,
            "url": "https://github.com/v45vilpg/app/issues/12",
            "title": "t",
            "signedIn": true,
            "text": "あ".repeat(MAX_CHARS + 5),
        });
        let text = github_text(&github_link(), &page).unwrap();
        assert!(text.ends_with(&format!(
            "…（全 {} 文字のうち、はじめの {MAX_CHARS} 文字）",
            MAX_CHARS + 5
        )));
    }

    #[test]
    fn github_failures_say_what_is_missing() {
        let link = github_link();
        let page = |url: &str, title: &str, signed_in: bool| json!({"done": true, "url": url, "title": title, "signedIn": signed_in, "text": "x"});
        let signed_out = "アプリ内ブラウザで GitHub にログインしていません";
        assert_eq!(
            github_text(
                &link,
                &page("https://github.com/login?return_to=x", "Sign in", false)
            ),
            Err(signed_out.to_owned())
        );
        assert_eq!(
            github_text(&link, &page(&link.url(), "Page not found · GitHub", false)),
            Err(signed_out.to_owned())
        );
        assert_eq!(
            github_text(&link, &page(&link.url(), "Page not found · GitHub", true)),
            Err(
                "GitHub にページがありませんでした: https://github.com/v45vilpg/app/issues/12"
                    .to_owned()
            )
        );
        assert_eq!(
            github_text(&link, &page("https://ij8nrifm.example/", "x", false)),
            Err("GitHub ではないページに移りました: https://ij8nrifm.example/".to_owned())
        );
    }
}
