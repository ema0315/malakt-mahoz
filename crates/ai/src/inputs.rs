use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, RwLock};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::provider::Provider;

type Catalog = HashMap<String, HashMap<String, Model>>;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Model {
    input: Vec<String>,
    cost: f64,
    retired: bool,
}

const UNPICKED: [&str; 5] = ["free", "contributor", "preview", "alpha", "beta"];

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
        Provider::Cursor | Provider::GrokBuild | Provider::Local => return None,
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
                    let input = inputs.iter().filter_map(Value::as_str).map(str::to_owned);
                    let price = |of: &str| model["cost"][of].as_f64().unwrap_or_default();
                    let model = Model {
                        input: input.collect(),
                        cost: price("input") + price("output"),
                        retired: model["status"] == "deprecated",
                    };
                    Some((id.clone(), model))
                })
                .collect();
            (service.clone(), models)
        })
        .collect()
}

type Listed = HashMap<String, HashMap<String, Vec<String>>>;

fn saved(bytes: &[u8]) -> Option<(Catalog, bool)> {
    if let Ok(catalog) = serde_json::from_slice::<Catalog>(bytes) {
        return Some((catalog, true));
    }
    let listed = serde_json::from_slice::<Listed>(bytes).ok()?;
    let catalog = listed.into_iter().map(|(service, models)| {
        let models = models.into_iter().map(|(id, input)| {
            let model = Model {
                input,
                cost: 0.0,
                retired: false,
            };
            (id, model)
        });
        (service, models.collect())
    });
    Some((catalog.collect(), false))
}

fn learn(catalog: Catalog) {
    *CATALOG.write().unwrap_or_else(|e| e.into_inner()) = catalog;
}

fn found(catalog: &Catalog, provider: Provider, model: &str, input: &str) -> Option<bool> {
    let models = catalog.get(service_of(provider)?)?;
    let bare = model.strip_prefix("models/").unwrap_or(model);
    let model = models
        .get(bare)
        .or_else(|| models.get(bare.rsplit_once('/')?.1))?;
    Some(model.input.iter().any(|i| i == input))
}

fn cheapest_seeing(catalog: &Catalog, provider: Provider, model: &str) -> Option<String> {
    if found(catalog, provider, model, "image") != Some(false) {
        return None;
    }
    let models = catalog.get(service_of(provider)?)?;
    let picked = models.iter().filter(|(id, model)| {
        !model.retired
            && model.cost > 0.0
            && model.input.iter().any(|i| i == "image")
            && !UNPICKED.iter().any(|word| id.contains(word))
    });
    picked
        .min_by(|a, b| a.1.cost.total_cmp(&b.1.cost).then_with(|| a.0.cmp(b.0)))
        .map(|(id, _)| id.clone())
}

pub fn seer(provider: Provider, model: &str) -> Option<String> {
    let catalog = CATALOG.read().unwrap_or_else(|e| e.into_inner());
    cheapest_seeing(&catalog, provider, model)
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
        let kept = std::fs::read(&path).ok().and_then(|bytes| saved(&bytes));
        let fresh = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_some_and(|age| age < AGE);
        let have = kept.as_ref().is_some_and(|(_, current)| *current);
        if let Some((kept, _)) = kept {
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

    #[test]
    fn images_are_read_by_the_cheapest_paid_model_of_the_same_service() {
        let model = |input: &[&str], cost: f64| json!({"modalities": {"input": input}, "cost": {"input": cost, "output": cost}});
        let seeing = ["text", "image"];
        let catalog = read(&json!({
            "opencode-go": {"models": {
                "h4nd8sfa": model(&["text"], 1.0),
                "q7xk2mvp": model(&seeing, 2.0),
                "z3pw9rtc": model(&seeing, 1.0),
                "t4hz9w-free": model(&seeing, 0.1),
                "p6wd2k": model(&seeing, 0.0),
            }},
            "openai": {"models": {"y64ncr": model(&seeing, 0.1)}},
        }));
        let seer = |model| cheapest_seeing(&catalog, Provider::OpenCodeGo, model);
        assert_eq!(seer("h4nd8sfa").as_deref(), Some("z3pw9rtc"));
        assert_eq!(seer("q7xk2mvp"), None);
        assert_eq!(seer("rsv9ct"), None);
    }

    #[test]
    fn the_price_of_a_model_is_what_goes_in_and_comes_out_together() {
        let model = |input: f64, output: f64| json!({"modalities": {"input": ["image"]}, "cost": {"input": input, "output": output}});
        let catalog = read(&json!({
            "opencode-go": {"models": {
                "q7xk2mvp": model(1.0, 9.0),
                "z3pw9rtc": model(4.0, 4.0),
                "h4nd8sfa": {"modalities": {"input": ["text"]}},
            }},
        }));
        assert_eq!(
            cheapest_seeing(&catalog, Provider::OpenCodeGo, "h4nd8sfa").as_deref(),
            Some("z3pw9rtc")
        );
    }
}
