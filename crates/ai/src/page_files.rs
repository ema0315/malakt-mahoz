use serde_json::Value;

pub const MARK: &str = "$file";

pub fn paths(args: &Value) -> Vec<String> {
    let mut found = Vec::new();
    collect(&args["input"], &mut found);
    found
}

fn collect(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => match map.get(MARK) {
            Some(path) => found.extend(path.as_str().map(str::to_owned)),
            None => map.values().for_each(|v| collect(v, found)),
        },
        Value::Array(items) => items.iter().for_each(|v| collect(v, found)),
        _ => {}
    }
}

#[cfg(feature = "files")]
pub use filling::{conversions, fill, Filled, Made};

fn converts(form: &str) -> bool {
    form.contains("__")
}

#[cfg(feature = "files")]
mod filling {
    use malakt_words::say;
    use serde_json::{json, Map, Value};
    use std::collections::BTreeMap;

    use super::{converts, MARK};
    use crate::files;
    use crate::tools::expand_dir;

    const VEIL_FROM: usize = 64;

    #[derive(Debug, Clone, PartialEq)]
    pub struct Filled {
        pub input: Value,
        encoded: Vec<String>,
    }

    impl Filled {
        pub fn veil(&self, told: String) -> String {
            self.encoded.iter().fold(told, |told, sent| {
                told.replace(sent.as_str(), say!("（送ったファイルの中身）"))
            })
        }
    }

    pub type Made = BTreeMap<(String, String), String>;

    pub fn conversions(input: &Value) -> Vec<(String, String)> {
        let mut found = Vec::new();
        asked(input, &mut found);
        found.sort();
        found.dedup();
        found
    }

    fn asked(value: &Value, found: &mut Vec<(String, String)>) {
        match value {
            Value::Object(map) if map.contains_key(MARK) => {
                let text = |key: &str| map.get(key).and_then(Value::as_str);
                if let (Some(path), Some(form), 2) = (text(MARK), text("as"), map.len()) {
                    if converts(form) {
                        let path = expand_dir(path).to_string_lossy().into_owned();
                        found.push((form.to_owned(), path));
                    }
                }
            }
            Value::Object(map) => map.values().for_each(|v| asked(v, found)),
            Value::Array(items) => items.iter().for_each(|v| asked(v, found)),
            _ => {}
        }
    }

    fn veiled(value: &Value, encoded: &mut Vec<String>) {
        match value {
            Value::String(text) if text.len() >= VEIL_FROM => encoded.push(text.clone()),
            Value::Object(map) => map.values().for_each(|v| veiled(v, encoded)),
            Value::Array(items) => items.iter().for_each(|v| veiled(v, encoded)),
            _ => {}
        }
    }

    pub fn fill(input: &Value, made: &Made) -> Result<Filled, String> {
        let mut filled = Filled {
            input: input.clone(),
            encoded: Vec::new(),
        };
        replace(&mut filled.input, made, &mut filled.encoded)?;
        Ok(filled)
    }

    fn replace(value: &mut Value, made: &Made, encoded: &mut Vec<String>) -> Result<(), String> {
        match value {
            Value::Object(map) if map.contains_key(MARK) => *value = read(map, made, encoded)?,
            Value::Object(map) => {
                for v in map.values_mut() {
                    replace(v, made, encoded)?;
                }
            }
            Value::Array(items) => {
                for v in items {
                    replace(v, made, encoded)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn read(
        mark: &Map<String, Value>,
        made: &Made,
        encoded: &mut Vec<String>,
    ) -> Result<Value, String> {
        let wrong = || {
            say!(
                "ファイルは、$file にパス、as に base64・data_url・text・bytes かプラグインのツールの名前を入れた 2 項目だけで指定してください: {mark}",
                mark = Value::Object(mark.clone())
            )
        };
        let text = |key: &str| mark.get(key).and_then(Value::as_str);
        let (Some(asked), Some(form), 2) = (text(MARK), text("as"), mark.len()) else {
            return Err(wrong());
        };
        if !converts(form) && !matches!(form, "base64" | "data_url" | "text" | "bytes") {
            return Err(wrong());
        }
        let path = expand_dir(asked);
        if !path.is_absolute() {
            return Err(say!(
                "ファイルは絶対パスで指定してください（先頭の ~ はホーム）: {path}",
                path = asked
            ));
        }
        if converts(form) {
            let key = (form.to_owned(), path.to_string_lossy().into_owned());
            let told = made
                .get(&key)
                .ok_or_else(|| say!("{name} というツールはありません", name = form))?;
            let value = serde_json::from_str(told).unwrap_or_else(|_| Value::String(told.clone()));
            veiled(&value, encoded);
            return Ok(value);
        }
        let failed = |e: std::io::Error| {
            say!(
                "ファイルを読めません（{path}）: {e}",
                path = path.display(),
                e
            )
        };
        if !std::fs::metadata(&path).map_err(failed)?.is_file() {
            return Err(say!(
                "ファイルではありません: {path}",
                path = path.display()
            ));
        }
        let bytes = std::fs::read(&path).map_err(failed)?;
        Ok(match form {
            "bytes" => json!(bytes),
            "text" => Value::String(files::decode_text(&bytes).ok_or_else(|| {
                say!(
                    "テキストではないので、as を base64・data_url・bytes のどれかにしてください: {path}",
                    path = path.display()
                )
            })?),
            _ => {
                let data = files::base64(&bytes);
                if data.len() >= VEIL_FROM {
                    encoded.push(data.clone());
                }
                Value::String(if form == "base64" {
                    data
                } else {
                    let name = path.to_string_lossy();
                    let mime = files::image_mime(&bytes).unwrap_or_else(|| files::mime_of(&name));
                    files::data_url(mime, &bytes)
                })
            }
        })
    }
}

#[cfg(feature = "files")]
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> String {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn marked_files_become_the_asked_form_and_plain_strings_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir, "q7xk2mvp.svg", b"<svg/>");
        let input = json!({
            "k3vb8wza": path,
            "y9fz3wqd": [
                {"$file": path, "as": "base64"},
                {"$file": path, "as": "data_url"},
                {"$file": path, "as": "text"},
                {"$file": path, "as": "bytes"},
            ],
        });
        assert_eq!(
            fill(&input, &Made::new()).unwrap().input,
            json!({
                "k3vb8wza": path,
                "y9fz3wqd": [
                    "PHN2Zy8+",
                    "data:image/svg+xml;base64,PHN2Zy8+",
                    "<svg/>",
                    [60, 115, 118, 103, 47, 62],
                ],
            })
        );
        assert_eq!(paths(&json!({"input": input})), vec![path; 4]);
        assert!(paths(&json!({"input": {"k3vb8wza": "/q7xk2mvp"}})).is_empty());
    }

    #[test]
    fn a_data_url_of_an_image_names_the_type_of_its_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir, "q7xk2mvp.bin", b"\x89PNG\r\n\x1a\n");
        let filled = fill(&json!({"$file": path, "as": "data_url"}), &Made::new()).unwrap();
        assert_eq!(filled.input, "data:image/png;base64,iVBORw0KGgo=");
    }

    #[test]
    fn a_file_that_cannot_be_sent_tells_what_to_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir, "q7xk2mvp.bin", &[0, 1, 2]);
        let told = |mark: Value| fill(&mark, &Made::new()).unwrap_err();
        assert!(told(json!({"$file": path})).contains("\"as\""));
        assert!(told(json!({"$file": path, "as": "k3vb8wza"})).contains("\"as\""));
        assert!(told(json!({"$file": "q7xk2mvp.bin", "as": "base64"})).contains("絶対パス"));
        assert!(told(json!({"$file": path, "as": "text"})).contains("bytes"));
        let missing = dir.path().join("y9fz3wqd").to_string_lossy().into_owned();
        assert!(told(json!({"$file": missing, "as": "base64"})).contains("y9fz3wqd"));
    }

    #[test]
    fn an_echo_of_the_sent_content_is_hidden_from_the_answer() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir, "q7xk2mvp.bin", &[7; 48]);
        let filled = fill(&json!({"$file": path, "as": "base64"}), &Made::new()).unwrap();
        let sent = filled.input.as_str().unwrap().to_owned();
        let told = filled.veil(format!("k3vb8wza {sent}"));
        assert!(
            told.starts_with("k3vb8wza ") && !told.contains(&sent),
            "{told}"
        );
    }

    #[test]
    fn a_plugin_tool_named_as_the_form_fills_in_what_it_made() {
        let tool = "q7xk2mvp__k3vn8rtc";
        let input = json!({"h3nd8wzr": {"$file": "/t4hz9w", "as": tool}});
        assert_eq!(
            conversions(&input),
            [(tool.to_owned(), "/t4hz9w".to_owned())]
        );
        assert!(conversions(&json!({"$file": "/t4hz9w", "as": "base64"})).is_empty());
        let long = "a".repeat(64);
        let made = Made::from([(
            (tool.to_owned(), "/t4hz9w".to_owned()),
            format!(r#"{{"n4rj9w": "{long}"}}"#),
        )]);
        let filled = fill(&input, &made).unwrap();
        assert_eq!(filled.input, json!({"h3nd8wzr": {"n4rj9w": long}}));
        assert!(!filled.veil(format!("w2hd5qpe {long}")).contains(&long));
        assert!(fill(&input, &Made::new()).unwrap_err().contains(tool));
    }
}
