use malakt_words::say;
use std::sync::{Arc, Mutex, PoisonError};

use malakt_core::Store;
use serde_json::Value;

use super::Line;
use crate::provider::{self, Endpoint, Provider, Wire};
use crate::wire::Turn;
use crate::{brief, fresh, http, keys, local, usage};

pub struct Service {
    endpoint: Endpoint,
    store: Arc<Mutex<Store>>,
    provider: Provider,
    model: String,
    key: String,
    chat: Option<String>,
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
        Ok(Self {
            endpoint,
            store,
            provider,
            model: model.to_owned(),
            key,
            chat: None,
        })
    }

    pub fn paid_by(mut self, chat: &str) -> Self {
        self.chat = Some(chat.to_owned());
        self
    }
}

impl Line for Service {
    fn service(&self) -> String {
        self.provider.label().to_owned()
    }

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

    fn seer(&self) -> Option<String> {
        crate::inputs::seer(self.provider, &self.model)
    }

    fn see(&self, seer: &str, asked: &[Turn]) -> Result<(Wire, Value), String> {
        let endpoint = provider::endpoint(self.provider, seer, &self.key)?;
        let body = super::asked_to_see(seer, &endpoint, asked);
        let said = self.send(&endpoint, &body, &|_| {})?;
        if let Some(tokens) = usage::tokens(endpoint.wire, &said) {
            let store = self.store.lock().unwrap_or_else(PoisonError::into_inner);
            let chat = self.chat.as_deref();
            if let Err(error) = usage::charge(&store, chat, self.provider, seer, &tokens) {
                eprintln!("{seer}: {error}");
            }
        }
        Ok((endpoint.wire, said))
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
            provider: Provider::Claude,
            model: "claude-opus-5-6".into(),
            key: "k3v8".into(),
            chat: None,
        };
        let note = service.fresh_artifacts(&turns).unwrap();
        assert!(note.contains("名前はまだ無い。"), "{note}");
    }
}
