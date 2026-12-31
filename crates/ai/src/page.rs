use malakt_words::say;
use serde_json::Value;

use crate::{forge, github, slack};

pub const MAX_CHARS: usize = 20_000;

pub const POLL: &str = "JSON.stringify(window.__malaktRead || null)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub url: String,
    pub script: String,
    pub settle: bool,
}

pub fn github(link: &github::Link) -> Read {
    Read {
        url: link.url(),
        script: GITHUB_SCRIPT.to_owned(),
        settle: true,
    }
}

const GITHUB_SCRIPT: &str = r##"(() => {
  const login = document.querySelector('meta[name="user-login"]');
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

const SIGN_IN_PATHS: [&str; 4] = ["/users/sign_in", "/user/login", "/login", "/session"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miss<'a> {
    SignedOut(&'a str),
    Empty(&'a str),
    GithubElsewhere(&'a str),
    GithubGone(&'a str),
    SlackSignedOut,
    SlackElsewhere,
    SlackOffline,
    SlackScript,
    SlackUnreadable,
}

impl Miss<'_> {
    pub fn headline(self) -> String {
        match self {
            Self::SignedOut(name) => {
                say!("アプリ内ブラウザで {name} にログインしていません", name)
            }
            Self::Empty(name) => say!("{name} のページに文字がありませんでした", name),
            Self::GithubElsewhere(url) => say!("GitHub ではないページに移りました: {url}", url),
            Self::GithubGone(url) => say!("GitHub にページがありませんでした: {url}", url),
            Self::SlackSignedOut => say!("アプリ内ブラウザで Slack にログインしてください").into(),
            Self::SlackElsewhere => say!("Slack ではないページに移りました").into(),
            Self::SlackOffline => say!("Slack に接続できませんでした").into(),
            Self::SlackScript => say!("Slack を読むスクリプトが失敗しました").into(),
            Self::SlackUnreadable => say!("Slack の返事を読めませんでした").into(),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        crate::brief(error) == self.headline()
    }
}

pub fn forge_text(link: &forge::Link, page: &Value) -> Result<String, String> {
    let text = |key: &str| page.get(key).and_then(Value::as_str).unwrap_or_default();
    let (url, title, body) = (text("url"), text("title"), text("text").trim());
    let name = link.service.name();
    let signed_out = Miss::SignedOut(name).headline();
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
        return Err(Miss::Empty(name).headline());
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
        url: format!("https://{}/robots.txt", link.host),
        script,
        settle: false,
    }
}

const SLACK_SCRIPT: &str = r#"(() => {
  const finish = (value) => { window.__malaktRead = Object.assign({ done: true }, value); };
  try {
    const host = __HOST__;
    if (location.host !== host) return finish({ error: "moved", url: location.href });
    window.__malaktRead = { done: false };
    fetch("/ssb/redirect", { credentials: "include" })
      .then((response) => response.text())
      .then((page) => {
        const found = /"api_token":"([^"]+)"/.exec(page);
        if (!found) return finish({ error: "signed_out" });
        const body = new URLSearchParams(__PARAMS__);
        body.set("token", found[1]);
        return fetch("/api/conversations.replies", { method: "POST", body, credentials: "include" })
          .then((response) => response.text())
          .then((text) => finish({ body: text }));
      })
      .catch(() => finish({ error: "network" }));
  } catch (_) {
    finish({ error: "script" });
  }
})()"#;

pub fn parse_poll(raw: &str) -> Option<Value> {
    let value = match serde_json::from_str::<Value>(raw).ok()? {
        Value::String(text) => serde_json::from_str(&text).ok()?,
        value => value,
    };
    (value.get("done").and_then(Value::as_bool) == Some(true)).then_some(value)
}

pub fn github_text(link: &github::Link, page: &Value) -> Result<String, String> {
    let text = |key: &str| page.get(key).and_then(Value::as_str).unwrap_or_default();
    let signed_in = page.get("signedIn").and_then(Value::as_bool) == Some(true);
    let (url, title, body) = (text("url"), text("title"), text("text").trim());
    let path = url
        .strip_prefix("https://github.com")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let signed_out = Miss::SignedOut("GitHub").headline();
    if !url.starts_with("https://github.com/") {
        return Err(Miss::GithubElsewhere(url).headline());
    }
    if path.starts_with("/login") || path.starts_with("/session") {
        return Err(signed_out);
    }
    if title.starts_with("Page not found") {
        return Err(if signed_in {
            Miss::GithubGone(&link.url()).headline()
        } else {
            signed_out
        });
    }
    if body.is_empty() {
        return Err(Miss::Empty("GitHub").headline());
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

pub fn slack_text(
    link: &slack::Link,
    page: &Value,
    time: impl Fn(i64) -> String,
) -> Result<String, String> {
    let text = |key: &str| page.get(key).and_then(Value::as_str).unwrap_or_default();
    match text("error") {
        "" => {}
        "signed_out" => {
            return Err(crate::fault(
                &Miss::SlackSignedOut.headline(),
                say!(
                    "アプリ内ブラウザで {name} にログインしていません",
                    name = link.host
                ),
            ))
        }
        "moved" => return Err(crate::fault(&Miss::SlackElsewhere.headline(), text("url"))),
        "network" => return Err(Miss::SlackOffline.headline()),
        _ => return Err(Miss::SlackScript.headline()),
    }
    let body = text("body");
    slack::reply_in(body).ok_or(Miss::SlackUnreadable.headline())?;
    link.format_response(body, time)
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
        let page = |url: &str, text: &str| json!({"done": true, "url": url, "title": "な種族であっ", "text": text});
        let ok = forge_text(
            &link,
            &page("https://gitlab.com/v45vilpg/app/-/issues/12", " 本文 "),
        )
        .unwrap();
        assert_eq!(
            ok,
            "な種族であっ\nhttps://gitlab.com/v45vilpg/app/-/issues/12\n\n本文"
        );
        let error =
            forge_text(&link, &page("https://gitlab.com/users/sign_in", "ログイン")).unwrap_err();
        assert!(Miss::SignedOut("GitLab").shows(&error), "{error}");
        let bitbucket = forge::parse_link("https://bitbucket.org/w/r/pull-requests/1").unwrap();
        let error =
            forge_text(&bitbucket, &page("https://id.atlassian.com/login", "x")).unwrap_err();
        assert!(Miss::SignedOut("Bitbucket").shows(&error), "{error}");
        let error = forge_text(
            &link,
            &page("https://gitlab.com/v45vilpg/app/-/issues/12", ""),
        )
        .unwrap_err();
        assert!(Miss::Empty("GitLab").shows(&error), "{error}");
    }

    #[test]
    fn the_slack_script_asks_for_the_thread_of_the_link() {
        let read = slack(&slack_link());
        assert_eq!(read.url, "https://t54mo7v4.slack.com/robots.txt");
        assert!(read
            .script
            .contains(r#"const host = "t54mo7v4.slack.com";"#));
        assert!(read.script.contains(r#"["channel","C0123ABCD"]"#));
        assert!(read.script.contains(r#"["ts","1700000000.123456"]"#));
        assert!(read.script.contains(r#"fetch("/ssb/redirect""#));
        assert!(read
            .script
            .contains(r#"fetch("/api/conversations.replies""#));
        assert!(!read.script.contains("__HOST__") && !read.script.contains("__PARAMS__"));
    }

    #[test]
    fn the_poll_waits_until_the_result_is_there() {
        assert_eq!(parse_poll("null"), None);
        assert_eq!(parse_poll(r#""null""#), None);
        assert_eq!(parse_poll(r#""{\"done\":false}""#), None);
        let done = parse_poll(r#""{\"done\":true,\"body\":\"x\"}""#).unwrap();
        assert_eq!(done["body"], "x");
        assert!(parse_poll(r#"{"done":true}"#).is_some());
    }

    #[test]
    fn a_slack_thread_reads_like_the_cli() {
        let body = json!({"ok": true, "messages": [
            {"ts": "1700000000.123456", "user": "U1", "text": "当時は何という考も"},
        ]})
        .to_string();
        let text = slack_text(&slack_link(), &json!({"done": true, "body": body}), |_| {
            "11/15".into()
        })
        .unwrap();
        assert!(text.contains("当時は何という考も"), "{text}");
    }

    #[test]
    fn slack_failures_say_what_is_missing() {
        let link = slack_link();
        let fail = |page: Value| slack_text(&link, &page, |_| String::new()).unwrap_err();
        let error = fail(json!({"done": true, "error": "signed_out"}));
        assert!(Miss::SlackSignedOut.shows(&error), "{error}");
        assert!(error.contains("t54mo7v4.slack.com"), "{error}");
        let error = fail(json!({"done": true, "error": "network"}));
        assert!(Miss::SlackOffline.shows(&error), "{error}");
        let refused = json!({"ok": false, "error": "channel_not_found"}).to_string();
        let error = fail(json!({"done": true, "body": refused}));
        assert!(slack::Setback::NoChannel.shows(&error), "{error}");
        assert!(error.ends_with("channel_not_found"), "{error}");
        let error = fail(json!({"done": true, "body": "<html>"}));
        assert!(Miss::SlackUnreadable.shows(&error), "{error}");
    }

    #[test]
    fn a_github_page_becomes_text() {
        let page = json!({
            "done": true,
            "url": "https://github.com/v45vilpg/app/issues/12",
            "title": "な種族であっ · Issue #12 · v45vilpg/app",
            "signedIn": true,
            "text": "な種族であっ\nワした感…",
        });
        let text = github_text(&github_link(), &page).unwrap();
        assert!(text.starts_with(
            "な種族であっ · Issue #12 · v45vilpg/app\nhttps://github.com/v45vilpg/app/issues/12\n\n"
        ));
        assert!(text.ends_with("ワした感…"));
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
        let signed_out = Miss::SignedOut("GitHub").headline();
        assert_eq!(
            github_text(
                &link,
                &page("https://github.com/login?return_to=x", "Sign in", false)
            ),
            Err(signed_out.clone())
        );
        assert_eq!(
            github_text(&link, &page(&link.url(), "Page not found · GitHub", false)),
            Err(signed_out)
        );
        assert_eq!(
            github_text(&link, &page(&link.url(), "Page not found · GitHub", true)),
            Err(Miss::GithubGone(&link.url()).headline())
        );
        let elsewhere = "https://ij8nrifm.example/";
        assert_eq!(
            github_text(&link, &page(elsewhere, "x", false)),
            Err(Miss::GithubElsewhere(elsewhere).headline())
        );
    }

    #[test]
    fn a_github_link_is_read_from_its_page_after_it_settles() {
        let read = github(&github_link());
        assert_eq!(read.url, "https://github.com/v45vilpg/app/issues/12");
        assert!(read.settle);
        assert!(read.script.contains("window.__malaktRead"));
        assert!(read.script.contains("meta[name=\"user-login\"]"));
    }

    #[test]
    fn a_long_git_host_page_is_clipped() {
        let link =
            forge::parse_link("https://gitlab.v8rm3kqz.example/x4bn/q9cz/-/issues/12").unwrap();
        let page = json!({
            "done": true,
            "url": "https://gitlab.v8rm3kqz.example/x4bn/q9cz/-/issues/12",
            "title": "t",
            "text": "あ".repeat(MAX_CHARS + 3),
        });
        let text = forge_text(&link, &page).unwrap();
        assert!(text.ends_with(&format!(
            "…（全 {} 文字のうち、はじめの {MAX_CHARS} 文字）",
            MAX_CHARS + 3
        )));
        assert_eq!(text.chars().filter(|c| *c == 'あ').count(), MAX_CHARS);
    }
}
