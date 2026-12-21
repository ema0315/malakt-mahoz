use serde_json::Value;

pub fn current(option: &Value) -> String {
    match &option["currentValue"] {
        Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

pub fn values(option: &Value) -> Vec<(String, String)> {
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
