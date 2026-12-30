use serde_json::Value;

pub const MARK: &str = "$file";
pub const CLIPBOARD: &str = "$clipboard";

pub fn clips(args: &Value) -> bool {
    fn within(value: &Value) -> bool {
        match value {
            Value::Object(map) => map.contains_key(CLIPBOARD) || map.values().any(within),
            Value::Array(items) => items.iter().any(within),
            _ => false,
        }
    }
    within(&args["input"])
}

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
pub use filling::{conversions, fill, Clip, Filled, Made};

fn converts(form: &str) -> bool {
    form.contains("__")
}

#[cfg(feature = "files")]
mod filling {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use malakt_words::say;
    use serde_json::{json, Map, Value};

    use super::{converts, CLIPBOARD, MARK};
    use crate::files;
    use crate::tools::expand_dir;

    const VEIL_FROM: usize = 64;
    const VEIL_CLIPPED_FROM: usize = 4;

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    pub enum Clip {
        File(PathBuf),
        Image { name: String, bytes: Vec<u8> },
        Text(String),
    }

    impl Clip {
        fn kind(&self) -> &'static str {
            match self {
                Clip::File(_) => "file",
                Clip::Image { .. } => "image",
                Clip::Text(_) => "text",
            }
        }

        fn size(&self) -> u64 {
            match self {
                Clip::File(path) => std::fs::metadata(path).map_or(0, |m| m.len()),
                Clip::Image { bytes, .. } => bytes.len() as u64,
                Clip::Text(text) => text.len() as u64,
            }
        }

        pub fn described(&self) -> String {
            let size = files::size_label(self.size());
            match self {
                Clip::File(path) => say!(
                    "クリップボードのファイル: {path}（{size}）",
                    path = path.display(),
                    size
                ),
                Clip::Image { bytes, .. } => match dimensions(bytes) {
                    Some((width, height)) => say!(
                        "クリップボードの画像: {width}×{height}（{size}）",
                        width,
                        height,
                        size
                    ),
                    None => say!("クリップボードの画像（{size}）", size),
                },
                Clip::Text(text) => say!(
                    "クリップボードの文字: {n} 文字（{size}）",
                    n = text.chars().count(),
                    size
                ),
            }
        }
    }

    fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
        image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()
    }

    #[derive(Debug, Clone, PartialEq)]
    pub struct Filled {
        pub input: Value,
        encoded: Vec<String>,
        pub clipboard: Option<Value>,
    }

    impl Filled {
        pub fn veil(&self, told: String) -> String {
            if self.encoded.is_empty() {
                return told;
            }
            match serde_json::from_str::<Value>(&told) {
                Ok(mut value) => {
                    self.veil_value(&mut value);
                    value.to_string()
                }
                Err(_) => self.veil_text(&told),
            }
        }

        fn veil_value(&self, value: &mut Value) {
            match value {
                Value::String(text) => *text = self.veil_text(text),
                Value::Array(_) if self.encoded.contains(&value.to_string()) => {
                    *value = Value::String(say!("（送った中身）").into())
                }
                Value::Array(items) => items.iter_mut().for_each(|v| self.veil_value(v)),
                Value::Object(map) => {
                    *map = std::mem::take(map)
                        .into_iter()
                        .map(|(key, mut value)| {
                            self.veil_value(&mut value);
                            (self.veil_text(&key), value)
                        })
                        .collect();
                }
                _ => {}
            }
        }

        fn veil_text(&self, told: &str) -> String {
            self.encoded.iter().fold(told.to_owned(), |told, sent| {
                let veiled = say!("（送った中身）");
                let quoted = Value::String(sent.clone()).to_string();
                told.replace(sent.as_str(), veiled)
                    .replace(&quoted[1..quoted.len() - 1], veiled)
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
            Value::String(text) => veil_later(text.clone(), VEIL_FROM, encoded),
            Value::Object(map) => map.values().for_each(|v| veiled(v, encoded)),
            Value::Array(items) => items.iter().for_each(|v| veiled(v, encoded)),
            _ => {}
        }
    }

    pub fn fill(input: &Value, clip: Option<&Clip>, made: &Made) -> Result<Filled, String> {
        let clipboard = clip
            .filter(|_| super::clips(&json!({ "input": input })))
            .map(|clip| json!({"kind": clip.kind(), "size": clip.size()}));
        let mut input = input.clone();
        let mut encoded = Vec::new();
        replace(&mut input, clip, made, &mut encoded)?;
        Ok(Filled {
            input,
            encoded,
            clipboard,
        })
    }

    fn replace(
        value: &mut Value,
        clip: Option<&Clip>,
        made: &Made,
        encoded: &mut Vec<String>,
    ) -> Result<(), String> {
        match value {
            Value::Object(map) if map.contains_key(MARK) || map.contains_key(CLIPBOARD) => {
                *value = read(map, clip, made, encoded)?
            }
            Value::Object(map) => {
                for v in map.values_mut() {
                    replace(v, clip, made, encoded)?;
                }
            }
            Value::Array(items) => {
                for v in items {
                    replace(v, clip, made, encoded)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn read(
        mark: &Map<String, Value>,
        clip: Option<&Clip>,
        made: &Made,
        encoded: &mut Vec<String>,
    ) -> Result<Value, String> {
        let wrong = || {
            say!(
                "ファイルは $file にパス、クリップボードは $clipboard に true を入れ、as の base64・data_url・text・bytes のどれかと 2 項目だけで指定してください: {mark}",
                mark = Value::Object(mark.clone())
            )
        };
        let form = mark
            .get("as")
            .and_then(Value::as_str)
            .filter(|form| {
                matches!(*form, "base64" | "data_url" | "text" | "bytes")
                    || converts(form) && mark.contains_key(MARK)
            })
            .filter(|_| mark.len() == 2)
            .ok_or_else(wrong)?;
        if let Some(asked) = mark.get(MARK) {
            let path = named(asked.as_str().ok_or_else(wrong)?)?;
            if converts(form) {
                return converted(made, form, &path, encoded);
            }
            return shaped(load(&path)?, &path, form, VEIL_FROM, encoded);
        }
        if mark.get(CLIPBOARD) != Some(&Value::Bool(true)) {
            return Err(wrong());
        }
        match clip {
            None => {
                Err(say!("クリップボードに、送れる画像・文字・ファイル 1 つがありません").into())
            }
            Some(Clip::File(path)) => shaped(load(path)?, path, form, VEIL_CLIPPED_FROM, encoded),
            Some(Clip::Image { name, bytes }) => shaped(
                bytes.clone(),
                Path::new(name),
                form,
                VEIL_CLIPPED_FROM,
                encoded,
            ),
            Some(Clip::Text(text)) => Ok(typed(text, form, encoded)),
        }
    }

    fn converted(
        made: &Made,
        tool: &str,
        path: &Path,
        encoded: &mut Vec<String>,
    ) -> Result<Value, String> {
        let key = (tool.to_owned(), path.to_string_lossy().into_owned());
        let told = made
            .get(&key)
            .ok_or_else(|| say!("{name} というツールはありません", name = tool))?;
        let value = serde_json::from_str(told).unwrap_or_else(|_| Value::String(told.clone()));
        veiled(&value, encoded);
        Ok(value)
    }

    fn typed(text: &str, form: &str, encoded: &mut Vec<String>) -> Value {
        let url = text.trim();
        let payload = url
            .strip_prefix("data:")
            .and_then(|rest| rest.split_once(";base64,"))
            .map(|(_, data)| data);
        let sent = match (form, payload) {
            ("bytes", _) => {
                veil_later(text.to_owned(), VEIL_CLIPPED_FROM, encoded);
                return veiled_bytes(text.as_bytes(), VEIL_CLIPPED_FROM, encoded);
            }
            ("text", _) => text.to_owned(),
            ("data_url", Some(_)) => url.to_owned(),
            ("base64", Some(data)) => data.to_owned(),
            ("data_url", None) => files::data_url("text/plain", text.as_bytes()),
            _ => files::base64(text.as_bytes()),
        };
        veil_later(sent.clone(), VEIL_CLIPPED_FROM, encoded);
        Value::String(sent)
    }

    fn veil_later(sent: String, from: usize, encoded: &mut Vec<String>) {
        if sent.len() >= from {
            encoded.push(sent);
        }
    }

    fn veiled_bytes(bytes: &[u8], from: usize, encoded: &mut Vec<String>) -> Value {
        let sent = json!(bytes);
        if bytes.len() >= from {
            encoded.push(sent.to_string());
        }
        sent
    }

    fn named(asked: &str) -> Result<PathBuf, String> {
        let path = expand_dir(asked);
        if !path.is_absolute() {
            return Err(say!(
                "ファイルは絶対パスで指定してください（先頭の ~ はホーム）: {path}",
                path = asked
            ));
        }
        Ok(path)
    }

    fn load(path: &Path) -> Result<Vec<u8>, String> {
        let failed = |e: std::io::Error| {
            say!(
                "ファイルを読めません（{path}）: {e}",
                path = path.display(),
                e
            )
        };
        if !std::fs::metadata(path).map_err(failed)?.is_file() {
            return Err(say!(
                "ファイルではありません: {path}",
                path = path.display()
            ));
        }
        std::fs::read(path).map_err(failed)
    }

    fn shaped(
        bytes: Vec<u8>,
        path: &Path,
        form: &str,
        veil_from: usize,
        encoded: &mut Vec<String>,
    ) -> Result<Value, String> {
        Ok(match form {
            "bytes" => veiled_bytes(&bytes, veil_from, encoded),
            "text" => {
                let text = files::decode_text(&bytes).ok_or_else(|| {
                    say!(
                        "テキストではないので、as を base64・data_url・bytes のどれかにしてください: {path}",
                        path = path.display()
                    )
                })?;
                if veil_from == VEIL_CLIPPED_FROM {
                    veil_later(text.clone(), veil_from, encoded);
                }
                Value::String(text)
            }
            _ => {
                let data = files::base64(&bytes);
                veil_later(data.clone(), veil_from, encoded);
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
            fill(&input, None, &Made::new()).unwrap().input,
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
        let filled = fill(
            &json!({"$file": path, "as": "data_url"}),
            None,
            &Made::new(),
        )
        .unwrap();
        assert_eq!(filled.input, "data:image/png;base64,iVBORw0KGgo=");
    }

    #[test]
    fn a_file_that_cannot_be_sent_tells_what_to_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir, "q7xk2mvp.bin", &[0, 1, 2]);
        let told = |mark: Value| fill(&mark, None, &Made::new()).unwrap_err();
        let forms = "as の base64・data_url・text・bytes";
        assert!(told(json!({"$file": path})).contains(forms));
        assert!(told(json!({"$file": path, "as": "k3vb8wza"})).contains(forms));
        assert!(told(json!({"$file": "q7xk2mvp.bin", "as": "base64"})).contains("絶対パス"));
        assert!(told(json!({"$file": path, "as": "text"})).contains("bytes"));
        let missing = dir.path().join("y9fz3wqd").to_string_lossy().into_owned();
        assert!(told(json!({"$file": missing, "as": "base64"})).contains("y9fz3wqd"));
    }

    #[test]
    fn an_echo_of_the_sent_content_is_hidden_from_the_answer() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir, "q7xk2mvp.bin", &[7; 48]);
        let filled = fill(&json!({"$file": path, "as": "base64"}), None, &Made::new()).unwrap();
        let sent = filled.input.as_str().unwrap().to_owned();
        let told = filled.veil(format!("k3vb8wza {sent}"));
        assert!(
            told.starts_with("k3vb8wza ") && !told.contains(&sent),
            "{told}"
        );
    }

    #[test]
    fn the_clipboard_is_sent_in_the_asked_form_without_encoding_twice() {
        let ask = |form: &str| json!({"$clipboard": true, "as": form});
        let sent =
            |clip: &Clip, form: &str| fill(&ask(form), Some(clip), &Made::new()).unwrap().input;
        let url = Clip::Text("data:image/png;base64,iVBORw0KGgo=".into());
        assert_eq!(sent(&url, "text"), "data:image/png;base64,iVBORw0KGgo=");
        assert_eq!(sent(&url, "data_url"), "data:image/png;base64,iVBORw0KGgo=");
        assert_eq!(sent(&url, "base64"), "iVBORw0KGgo=");
        let image = Clip::Image {
            name: "q7xk2mvp.svg".into(),
            bytes: b"<svg/>".to_vec(),
        };
        assert_eq!(
            sent(&image, "data_url"),
            "data:image/svg+xml;base64,PHN2Zy8+"
        );
        assert!(fill(&ask("base64"), None, &Made::new()).is_err());
        assert!(clips(&json!({"input": ask("text")})));
        assert!(!clips(&json!({"input": {"k3vb8wza": "$clipboard"}})));
    }

    #[test]
    fn the_answer_tells_only_the_kind_and_size_of_the_clipboard() {
        let clip = Clip::Text("y9fz3wqd\nk3vb8wza".into());
        let filled = fill(
            &json!({"$clipboard": true, "as": "text"}),
            Some(&clip),
            &Made::new(),
        )
        .unwrap();
        assert_eq!(filled.clipboard, Some(json!({"kind": "text", "size": 17})));
        let told = filled.veil(r#"{"echo":"y9fz3wqd\nk3vb8wza"}"#.into());
        assert!(!told.contains("y9fz3wqd"), "{told}");
        assert!(!clip.described().contains("y9fz3wqd"));
    }

    #[test]
    fn a_sent_word_is_hidden_only_inside_strings_of_the_answer() {
        let clip = Clip::Text("true".into());
        let ask = json!({"$clipboard": true, "as": "text"});
        let filled = fill(&ask, Some(&clip), &Made::new()).unwrap();
        let told: Value =
            serde_json::from_str(&filled.veil(r#"{"ok":true,"echo":"true"}"#.into())).unwrap();
        assert_eq!(told["ok"], true);
        assert_ne!(told["echo"], "true");
    }

    #[test]
    fn an_echo_of_the_sent_bytes_is_hidden_from_the_answer() {
        let clip = Clip::Text("y9fz3wqd".into());
        let ask = json!({"$clipboard": true, "as": "bytes"});
        let filled = fill(&ask, Some(&clip), &Made::new()).unwrap();
        let told = filled.veil(json!({"echo": filled.input}).to_string());
        assert!(!told.contains(&filled.input.to_string()), "{told}");
    }

    #[test]
    fn a_plugin_tool_named_as_the_form_fills_in_what_it_made() {
        let tool = "q7xk2mvp__k3vn8rtc";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t4hz9w").to_string_lossy().into_owned();
        let input = json!({"h3nd8wzr": {"$file": path, "as": tool}});
        let asked = (tool.to_owned(), path.clone());
        assert_eq!(conversions(&input), std::slice::from_ref(&asked));
        assert!(conversions(&json!({"$file": path, "as": "base64"})).is_empty());
        let long = "a".repeat(64);
        let made = Made::from([(asked, format!(r#"{{"n4rj9w": "{long}"}}"#))]);
        let filled = fill(&input, None, &made).unwrap();
        assert_eq!(filled.input, json!({"h3nd8wzr": {"n4rj9w": long}}));
        assert!(!filled.veil(format!("w2hd5qpe {long}")).contains(&long));
        assert!(fill(&input, None, &Made::new()).unwrap_err().contains(tool));
    }
}
