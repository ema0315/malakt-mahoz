use std::{fs::File, io::Write};

use malakt_ai::artifact::snapshot::{self, Got};
use serde::Deserialize;
use serde_json::{json, Value};
use url::Url;

const GROUND_MARK: &str = "--malakt-ground:1;";
const GROUND: &str = "background:var(--bg);";

#[derive(Deserialize)]
#[serde(tag = "snapshot", rename_all = "snake_case")]
pub(crate) enum Snapshot {
    Script,
    Look {
        answer: String,
        title: String,
    },
    Write {
        answer: String,
        title: String,
        path: String,
    },
}

impl Snapshot {
    pub fn run(&self) -> Value {
        self.with(&mut snapshot::fetch)
            .unwrap_or_else(|e| json!({"error":e}))
    }

    fn with(&self, fetch: &mut dyn FnMut(&Url) -> Result<Got, String>) -> Result<Value, String> {
        Ok(match self {
            Self::Script => json!({"start":snapshot::START,"poll":snapshot::POLL}),
            Self::Look { answer, title } => match snapshot::polled(answer) {
                None => json!({"ready":false}),
                Some(Ok(_)) => json!({"ready":true}),
                Some(Err(e)) => return Err(snapshot::failed(title, &e)),
            },
            Self::Write {
                answer,
                title,
                path,
            } => {
                let failed = |e: String| snapshot::failed(title, &e);
                let shot = snapshot::polled(answer).ok_or_else(|| failed(answer.clone()))?;
                let html = shot.and_then(|shot| shot.filled(fetch)).map_err(failed)?;
                let html = html.replace(GROUND_MARK, GROUND);
                File::create_new(path)
                    .and_then(|mut file| file.write_all(html.as_bytes()))
                    .map_err(|e| failed(e.to_string()))?;
                json!({})
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_page_is_written_with_the_ground_the_phone_took_away() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7.html");
        let answer = json!({"html":"<style>body{margin:0;--malakt-ground:1;}</style>","wants":[],"mark":"h3"});
        let ask = Snapshot::Write {
            answer: answer.to_string(),
            title: "q7".into(),
            path: path.to_string_lossy().into_owned(),
        };
        assert_eq!(ask.with(&mut |_| Err("q7".into())), Ok(json!({})));
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "<style>body{margin:0;background:var(--bg);}</style>"
        );
    }

    #[test]
    fn a_page_still_being_read_is_not_ready() {
        let ask = Snapshot::Look {
            answer: "null".into(),
            title: "q7".into(),
        };
        assert_eq!(ask.run(), json!({"ready":false}));
    }
}
