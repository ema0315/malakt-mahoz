use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::Value;

use crate::chatgpt::GetFn;

pub const MODELS_URL: &str = "https://api.cursor.com/v1/models";

pub fn models(key: &str, get: &GetFn) -> Result<Vec<(String, Option<String>)>, String> {
    let text = get(
        MODELS_URL,
        &[
            ("authorization", basic_auth(key)),
            ("accept", "application/json".to_owned()),
        ],
    )?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Cursor のモデルの一覧が JSON として読めません: {e}"))?;
    parse_models(&value)
}

fn basic_auth(key: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{key}:")))
}

fn parse_models(value: &Value) -> Result<Vec<(String, Option<String>)>, String> {
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .ok_or("Cursor のモデルの一覧に items がありません")?;
    Ok(items
        .iter()
        .filter_map(|m| {
            let id = m.get("id")?.as_str()?.trim();
            (!id.is_empty()).then(|| {
                (
                    id.to_owned(),
                    m.get("displayName")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned),
                )
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn models_are_listed_with_the_key_as_basic_auth() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let get = move |url: &str, headers: &[(&'static str, String)]| {
            seen.lock()
                .unwrap()
                .push((url.to_owned(), headers.to_vec()));
            Ok(json!({"items": [
                {"id": "q7xk2mvp", "displayName": "Q7xk 2mvp", "variants": []},
                {"id": "h3nd8wzr"},
            ]})
            .to_string())
        };
        let models = models("k9vt4bqe", &get).unwrap();
        assert_eq!(
            models,
            [
                ("q7xk2mvp".to_owned(), Some("Q7xk 2mvp".to_owned())),
                ("h3nd8wzr".to_owned(), None)
            ]
        );
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].0, "https://api.cursor.com/v1/models");
        assert!(asked[0]
            .1
            .contains(&("authorization", "Basic azl2dDRicWU6".to_owned())));
    }
}
