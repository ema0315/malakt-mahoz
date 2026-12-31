use super::Values;
use malakt_ai::imagine::{self, Web};
use malakt_ai::reach;
use malakt_ai::reply;
use malakt_ai::tools::{GENERATE_IMAGE, GENERATE_SPEECH};
use malakt_ai::usage::Tokens;
use malakt_core::now_ms;
use malakt_words::{mark, say, tell};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

pub(super) const TOOLS: [&str; 2] = [GENERATE_IMAGE, GENERATE_SPEECH];
const KEY: &str = "openaiKey";
const NEEDS_KEY: &str = mark!(
    "画像と音声の生成には OpenAI の API キーが必要です。AI の設定の「ChatGPT (API)」にキーを入れてください"
);
const WAIT: Duration = Duration::from_secs(5 * 60);
const LIMIT: u64 = 64 * 1024 * 1024;
const MAKING: &str = "making";

pub(super) struct Made {
    pub file: Value,
    pub model: String,
    pub tokens: Option<Tokens>,
}

pub(super) fn makes(name: &str) -> bool {
    TOOLS.contains(&name)
}

pub(super) fn row(file: &Value) -> Value {
    json!({"k": "made", "f": [file], "at": now_ms()})
}

pub(super) fn billed(v: &Values) -> Values {
    let mut billed = v.clone();
    billed.insert("provider".into(), "openai".into());
    billed
}

pub(super) fn make(
    name: &str,
    args: &Value,
    v: &Values,
    dir: &Path,
    web: &Web,
) -> Result<Made, String> {
    let key = v.get(KEY).map(|key| key.trim()).unwrap_or_default();
    if key.is_empty() {
        return Err(tell(NEEDS_KEY).into());
    }
    let making = dir.join(MAKING);
    let made = match name {
        GENERATE_IMAGE => imagine::run(args, key, &making, web),
        _ => imagine::speak(args, key, &making, web),
    }?;
    Ok(Made {
        file: shelved(dir, &made.path)?,
        model: made.model,
        tokens: made.tokens,
    })
}

fn shelved(dir: &Path, made: &Path) -> Result<Value, String> {
    let name = made.file_name().unwrap_or_default().to_string_lossy();
    let failed = |e: std::io::Error| {
        say!(
            "{path} に保存できませんでした: {e}",
            path = made.display(),
            e
        )
        .to_string()
    };
    let hash = malakt_core::attachment::hash_of(&std::fs::read(made).map_err(failed)?);
    let folder = dir.join(&hash[..hash.len().min(16)]);
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let path = folder.join(name.as_ref());
    std::fs::rename(made, &path).map_err(failed)?;
    if let Some(left) = made.parent() {
        let _ = std::fs::remove_dir(left);
    }
    let image = name.ends_with(".png");
    Ok(json!({"name": name, "path": path, "hash": hash, "image": image}))
}

fn answered(url: &str, headers: &[(&str, String)], body: Option<&Value>) -> Result<String, String> {
    let agent = crate::web();
    let unreached = |e: ureq::Error| reach::Cause::of(&e).told_by_phone();
    let mut response = match body {
        Some(body) => {
            let mut request = agent
                .post(url)
                .config()
                .https_only(true)
                .http_status_as_error(false)
                .max_redirects(0)
                .timeout_global(Some(WAIT))
                .build();
            for (name, value) in headers {
                request = request.header(*name, value.as_str());
            }
            request.send_json(body).map_err(unreached)?
        }
        None => {
            let mut request = agent
                .get(url)
                .config()
                .https_only(true)
                .http_status_as_error(false)
                .max_redirects(0)
                .timeout_global(Some(WAIT))
                .build();
            for (name, value) in headers {
                request = request.header(*name, value.as_str());
            }
            request.call().map_err(unreached)?
        }
    };
    let status = response.status();
    let text = response
        .body_mut()
        .with_config()
        .limit(LIMIT)
        .read_to_string()
        .map_err(|e| say!("サーバーの返事を読めませんでした（{e}）", e).to_string())?;
    if status.is_success() {
        return Ok(text);
    }
    Err(malakt_ai::brief(&reply::describe(status.as_u16(), &text)).to_owned())
}

pub(super) fn web() -> Web<'static> {
    Web {
        get: &|url, headers| answered(url, headers, None),
        post: &|url, headers, body| {
            let text = answered(url, headers, Some(body))?;
            serde_json::from_str(&text)
                .map_err(|e| say!("サーバーの返事を読めませんでした（{e}）", e))
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_made_image_is_kept_on_the_shelf_under_its_hash() {
        let dir = tempfile::tempdir().unwrap();
        let web = Web {
            get: &|_, _| Ok(r#"{"data":[{"id":"gpt-image-2.6-flare"}]}"#.to_owned()),
            post: &|_, _, _| Ok(json!({"data": [{"b64_json": "cTd4azJtdnA="}]})),
        };
        let args = json!({"prompt": "吾輩は猫である。"});
        let v = Values::from([(KEY.to_owned(), "h3nd8wzr".to_owned())]);
        let made = make(GENERATE_IMAGE, &args, &v, dir.path(), &web).unwrap();
        let hash = malakt_core::attachment::hash_of(b"q7xk2mvp");
        let kept = dir.path().join(&hash[..16]).join("吾輩は猫である。.png");
        assert_eq!(made.file["path"], json!(kept));
        assert_eq!(made.file["hash"], json!(hash));
        assert_eq!(made.file["image"], true);
        assert_eq!(std::fs::read(kept).unwrap(), b"q7xk2mvp");
        assert_eq!(row(&made.file)["k"], "made");
        assert_eq!(billed(&v)["provider"], "openai");
    }

    #[test]
    fn nothing_is_made_without_an_openai_key() {
        let dir = tempfile::tempdir().unwrap();
        let web = Web {
            get: &|_, _| unreachable!(),
            post: &|_, _, _| unreachable!(),
        };
        let args = json!({"prompt": "吾輩は猫である。"});
        let why = make(GENERATE_IMAGE, &args, &Values::new(), dir.path(), &web);
        assert_eq!(why.err().unwrap(), tell(NEEDS_KEY));
    }

    #[test]
    fn the_tools_that_make_a_picture_or_speech_are_told_apart() {
        assert!(makes(GENERATE_IMAGE));
        assert!(makes(GENERATE_SPEECH));
        assert!(!makes("q7xk2mvp"));
    }
}
