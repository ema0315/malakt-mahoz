use malakt_words::say;
use std::sync::{Arc, Mutex, PoisonError};

use malakt_core::Store;
use serde_json::Value;

use super::Line;
use crate::provider::{self, Endpoint, Provider};
use crate::wire::Turn;
use crate::{brief, fresh, http, keys, local};

pub struct Service {
    endpoint: Endpoint,
    store: Arc<Mutex<Store>>,
}

impl Service {
    pub fn open(store: Arc<Mutex<Store>>, provider: Provider, model: &str) -> Result<Self, String> {
        let key = keys::lookup(&keys::Keychain, provider, |name| std::env::var(name).ok())?
            .map(|(key, _)| key)
            .or_else(|| (!provider.needs_key()).then(String::new))
            .ok_or_else(|| {
                say!(
                    "{service} の API キーがありません",
                    service = provider.label()
                )
            })?;
        let endpoint = match provider {
            Provider::Local => {
                let url = store
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .setting("ai.local.url")
                    .map_err(|e| e.to_string())?
                    .ok_or(say!("ローカル AI の URL を設定に入れてください"))?;
                let probe = |url: &str, headers: &[(&str, String)]| http::probe(url, headers);
                let server =
                    local::identify(&probe, &url, &key).map_err(|why| brief(&why).to_owned())?;
                local::endpoint(&server, &key)
            }
            _ => provider::endpoint(provider, model, &key)?,
        };
        Ok(Self { endpoint, store })
    }
}

impl Line for Service {
    fn endpoint(&self) -> Result<Endpoint, String> {
        Ok(self.endpoint.clone())
    }

    fn send(
        &self,
        endpoint: &Endpoint,
        body: &Value,
        on_text: &dyn Fn(&str),
    ) -> Result<Value, String> {
        http::post_json_with(&endpoint.url, &endpoint.headers, body, on_text)
    }

    fn fresh_artifacts(&self, turns: &[Turn]) -> Option<String> {
        let store = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        fresh::note(&store, turns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::ToolCall;
    use malakt_core::artifact::Patch;
    use serde_json::json;

    #[test]
    fn the_service_tells_what_the_user_rewrote_after_the_bot_made_it() {
        let mut store = Store::open_in_memory().unwrap();
        let args = json!({"title": "q7xk2mvp", "kind": "markdown", "content": "吾輩は猫である。"});
        let output = crate::tools::execute(&mut store, None, "create_artifact", &args).unwrap();
        let made: Value = serde_json::from_str(&output).unwrap();
        let turns = [
            Turn::Assistant {
                text: String::new(),
                calls: vec![ToolCall {
                    id: "t4hz9w".into(),
                    name: "create_artifact".into(),
                    args,
                }],
                raw: None,
            },
            Turn::Tool {
                id: "t4hz9w".into(),
                name: "create_artifact".into(),
                output,
                is_error: false,
            },
        ];
        let patch = Patch {
            body: Some("名前はまだ無い。".into()),
            ..Patch::default()
        };
        store
            .update_artifact(made["id"].as_str().unwrap(), &patch)
            .unwrap();
        let service = Service {
            endpoint: provider::endpoint(Provider::Claude, "claude-opus-5-6", "k3v8").unwrap(),
            store: Arc::new(Mutex::new(store)),
        };
        let note = service.fresh_artifacts(&turns).unwrap();
        assert!(note.contains("名前はまだ無い。"), "{note}");
    }
}
