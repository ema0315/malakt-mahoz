use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, RwLock};
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::provider::Provider;

type Catalog = HashMap<String, HashMap<String, Vec<String>>>;

static CATALOG: LazyLock<RwLock<Catalog>> = LazyLock::new(Default::default);

const AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

fn service_of(provider: Provider) -> Option<&'static str> {
    Some(match provider {
        Provider::Claude => "anthropic",
        Provider::OpenAi | Provider::ChatGpt => "openai",
        Provider::OpenCode => "opencode",
        Provider::OpenCodeGo => "opencode-go",
        Provider::Compat(compat) => match compat.id {
            "gemini" => "google",
            "openrouter" => "openrouter",
            "xai" => "xai",
            "deepseek" => "deepseek",
            "groq" => "groq",
            "mistral" => "mistral",
            _ => return None,
        },
        Provider::Cursor | Provider::Local => return None,
    })
}

fn read(catalog: &Value) -> Catalog {
    let services = catalog.as_object().into_iter().flatten();
    services
        .map(|(service, entry)| {
            let models = entry["models"].as_object().into_iter().flatten();
            let models = models
                .filter_map(|(id, model)| {
                    let inputs = model["modalities"]["input"].as_array()?;
                    let inputs = inputs.iter().filter_map(Value::as_str).map(str::to_owned);
                    Some((id.clone(), inputs.collect()))
                })
                .collect();
            (service.clone(), models)
        })
        .collect()
}

fn learn(catalog: Catalog) {
    *CATALOG.write().unwrap_or_else(|e| e.into_inner()) = catalog;
}

fn found(catalog: &Catalog, provider: Provider, model: &str, input: &str) -> Option<bool> {
    let models = catalog.get(service_of(provider)?)?;
    let bare = model.strip_prefix("models/").unwrap_or(model);
    let inputs = models
        .get(bare)
        .or_else(|| models.get(bare.rsplit_once('/')?.1))?;
    Some(inputs.iter().any(|i| i == input))
}

pub fn takes(provider: Provider, model: &str, input: &str) -> Option<bool> {
    let catalog = CATALOG.read().unwrap_or_else(|e| e.into_inner());
    found(&catalog, provider, model, input)
}

type Get = dyn Fn(&str) -> Result<String, String> + Send;

#[cfg(feature = "desktop")]
pub fn start(path: PathBuf) {
    start_with(path, Box::new(|url| crate::http::get_text(url, &[])));
}

pub fn start_with(path: PathBuf, get: Box<Get>) {
    std::thread::spawn(move || {
        let kept = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Catalog>(&bytes).ok());
        let fresh = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_some_and(|age| age < AGE);
        let have = kept.is_some();
        if let Some(kept) = kept {
            learn(kept);
        }
        if have && fresh {
            return;
        }
        let Ok(text) = get(crate::usage::PRICES_URL) else {
            return;
        };
        let Ok(catalog) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        let catalog = read(&catalog);
        if catalog.is_empty() {
            return;
        }
        if let Ok(text) = serde_json::to_vec(&catalog) {
            if let Err(error) = std::fs::write(&path, text) {
                eprintln!("{}: {error}", path.display());
            }
        }
        learn(catalog);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_catalog_says_what_each_model_takes() {
        let catalog = read(&json!({
            "opencode-go": {"models": {
                "q7xk2mvp": {"modalities": {"input": ["text", "image", "pdf"]}},
                "h4nd8sfa": {"modalities": {"input": ["text"]}},
            }},
        }));
        let takes = |model| found(&catalog, Provider::OpenCodeGo, model, "pdf");
        assert_eq!(takes("q7xk2mvp"), Some(true));
        assert_eq!(takes("h4nd8sfa"), Some(false));
        assert_eq!(takes("z3pw9rtc"), None);
        assert_eq!(found(&catalog, Provider::Local, "q7xk2mvp", "pdf"), None);
    }
}
