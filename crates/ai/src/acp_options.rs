#[cfg(feature = "desktop")]
use malakt_words::say;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::provider::Provider;
#[cfg(feature = "desktop")]
use crate::provider::{CatalogModel, Effort};

pub const MODELS_SETTING: &str = "ai.agent_models";

const MODEL: &str = "model";
const THOUGHT_LEVEL: &str = "thought_level";
const BESIDE_THE_MODEL: [&str; 4] = [MODEL, "model_config", "speed", THOUGHT_LEVEL];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setting {
    pub id: String,
    pub label: String,
    pub boolean: bool,
    pub current: String,
    pub choices: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentModel {
    pub current: bool,
    pub settings: Option<Vec<Setting>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

pub fn current(option: &Value) -> String {
    match &option["currentValue"] {
        Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

pub fn values(option: &Value) -> Vec<(String, String)> {
    if is_boolean(option) {
        return vec![
            ("false".to_owned(), "Off".to_owned()),
            ("true".to_owned(), "On".to_owned()),
        ];
    }
    let mut out = Vec::new();
    for entry in option["options"].as_array().into_iter().flatten() {
        let inner = entry["options"].as_array();
        for value in inner.map_or_else(|| vec![entry], |v| v.iter().collect()) {
            if let Some(id) = value["value"].as_str() {
                let name = value["name"].as_str().unwrap_or(id);
                out.push((id.to_owned(), name.to_owned()));
            }
        }
    }
    out
}

pub fn is_boolean(option: &Value) -> bool {
    option["type"] == "boolean"
}

pub fn is_switch<'a>(values: impl IntoIterator<Item = &'a str>) -> bool {
    values
        .into_iter()
        .all(|value| ["true", "false", "on", "off"].contains(&value))
}

fn category(option: &Value) -> &str {
    match option["category"].as_str() {
        Some(category) => category,
        None => match option["id"].as_str().unwrap_or_default() {
            "effort" | "reasoning_effort" | "thinking_effort" => THOUGHT_LEVEL,
            id => id,
        },
    }
}

fn switches(option: &Value) -> bool {
    let values = values(option);
    is_switch(values.iter().map(|(value, _)| value.as_str()))
}

pub fn model_option(options: &[Value]) -> Option<&Value> {
    options
        .iter()
        .find(|option| category(option) == MODEL && option["type"] == "select")
}

pub fn effort_option(options: &[Value]) -> Option<&Value> {
    options.iter().find(|option| {
        category(option) == THOUGHT_LEVEL && option["type"] == "select" && !switches(option)
    })
}

pub fn settings(options: &[Value]) -> Vec<Setting> {
    let apart = [
        model_option(options).map(|option| &option["id"]),
        effort_option(options).map(|option| &option["id"]),
    ];
    options
        .iter()
        .filter(|option| {
            (is_boolean(option) || option["type"] == "select")
                && (option["category"].is_null() && category(option) != "mode"
                    || BESIDE_THE_MODEL.contains(&category(option)))
                && !apart.contains(&Some(&option["id"]))
        })
        .filter_map(|option| {
            let id = option["id"].as_str()?;
            let choices = values(option);
            (choices.len() > 1).then(|| Setting {
                id: id.to_owned(),
                label: option["name"].as_str().unwrap_or(id).to_owned(),
                boolean: is_boolean(option),
                current: current(option),
                choices,
            })
        })
        .collect()
}

pub fn models_key(provider: Provider, shell: Option<&str>) -> String {
    let listed = crate::seat::listed_key(provider);
    format!("{listed}|{}", shell.unwrap_or_default())
}

#[cfg(feature = "desktop")]
pub fn entry<'a>(models: &'a [CatalogModel], model: &str) -> Option<&'a CatalogModel> {
    models.iter().find(|m| {
        if model.is_empty() {
            m.agent.as_ref().is_some_and(|a| a.current)
        } else {
            m.id == model
        }
    })
}

#[cfg(feature = "desktop")]
pub fn has_settings(models: &[CatalogModel], model: &str) -> bool {
    match entry(models, model) {
        Some(found) => found.agent.as_ref().is_some_and(|a| a.settings.is_some()),
        None => true,
    }
}

#[cfg(feature = "desktop")]
pub fn efforts(models: &[CatalogModel], model: &str) -> Vec<Effort> {
    let Some(found) = entry(models, model).filter(|_| has_settings(models, model)) else {
        return Effort::ALL.to_vec();
    };
    if found.efforts.is_empty() {
        return Vec::new();
    }
    std::iter::once(Effort::Default)
        .chain(found.efforts.iter().map(|e| Effort::read(e)))
        .collect()
}

#[cfg(feature = "desktop")]
pub fn default_label(models: &[CatalogModel]) -> String {
    entry(models, "")
        .filter(|m| !["", "default", "auto"].contains(&m.id.as_str()))
        .map(|m| m.name.clone().unwrap_or_else(|| m.id.clone()))
        .unwrap_or_else(|| say!("標準のモデル").into())
}

pub fn legacy_models(models: &Value) -> Vec<(String, String)> {
    models["availableModels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| {
            let id = model["modelId"].as_str()?;
            let name = model["name"].as_str().unwrap_or(id);
            Some((id.to_owned(), name.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_model_shows_every_setting_except_the_model_the_effort_and_the_modes() {
        let on_off = json!([{"value": "off", "name": "Off"}, {"value": "on", "name": "On"}]);
        let options = json!([
            {"id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "y9fz3wqd",
             "options": [{"value": "y9fz3wqd", "name": "Y9fz"}, {"value": "p2wd7ksn", "name": "P2wd"}]},
            {"id": "thinking", "name": "Thinking", "category": "thought_level", "type": "select", "currentValue": "true",
             "options": [{"value": "false", "name": "Off"}, {"value": "true", "name": "On"}]},
            {"id": "effort", "name": "Effort", "category": "thought_level", "type": "select", "currentValue": "high",
             "options": [{"value": "low", "name": "Low"}, {"value": "high", "name": "High"}]},
            {"id": "fast", "name": "Fast mode", "category": "speed", "type": "select", "currentValue": "off", "options": on_off},
            {"id": "context", "name": "Context", "category": "model_config", "type": "select", "currentValue": "h3nd",
             "options": [{"group": "k3vn", "name": "K3vn", "options": [{"value": "h3nd", "name": "H3nd"}, {"value": "q7xk", "name": "Q7xk"}]}]},
            {"id": "z4ty6bqs", "name": "Z4ty", "type": "boolean", "currentValue": true},
            {"id": "t6bn", "name": "T6bn", "category": "model_config", "type": "select", "currentValue": "a",
             "options": [{"value": "a", "name": "A"}]},
            {"id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": "off", "options": on_off},
            {"id": "mode", "name": "Mode", "type": "select", "currentValue": "off", "options": on_off}
        ]);
        let options = options.as_array().unwrap();
        assert_eq!(model_option(options).unwrap()["id"], "model");
        assert_eq!(effort_option(options).unwrap()["id"], "effort");
        let shown: Vec<(String, String, bool, String, usize)> = settings(options)
            .into_iter()
            .map(|s| (s.id, s.label, s.boolean, s.current, s.choices.len()))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "thinking".into(),
                    "Thinking".into(),
                    false,
                    "true".into(),
                    2
                ),
                ("fast".into(), "Fast mode".into(), false, "off".into(), 2),
                ("context".into(), "Context".into(), false, "h3nd".into(), 2),
                ("z4ty6bqs".into(), "Z4ty".into(), true, "true".into(), 2),
            ]
        );
    }

    #[test]
    fn an_effort_without_a_category_is_found_by_its_id() {
        let options = [
            json!({"id": "reasoning_effort", "name": "Effort", "type": "select", "currentValue": "low",
                   "options": [{"value": "low", "name": "Low"}, {"value": "ultra", "name": "Ultra"}]}),
        ];
        assert_eq!(effort_option(&options).unwrap()["id"], "reasoning_effort");
        assert!(settings(&options).is_empty());
        assert!(model_option(&options).is_none());
    }
}
