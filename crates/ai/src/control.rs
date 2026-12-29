use malakt_words::say;
use serde::{Deserialize, Serialize};

pub(crate) const FAST: &str = "fast";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Param {
    pub id: String,
    pub value: String,
}

impl Param {
    pub fn new(id: &str, value: &str) -> Self {
        Self {
            id: id.to_owned(),
            value: value.to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    pub id: String,
    pub label: String,
    pub switch: bool,
    pub choices: Vec<Choice>,
}

pub fn is_on(value: &str) -> bool {
    value == "true" || value == "on"
}

pub fn value_label(control: &Control, value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    if control.switch {
        if is_on(value) {
            return control.label.clone();
        }
        if control.id == FAST {
            return "Standard".into();
        }
        return say!("{label} なし", label = control.label);
    }
    control
        .choices
        .iter()
        .find(|c| c.value == value)
        .map(|c| c.label.clone())
        .unwrap_or_else(|| param_for_ui(&Param::new(&control.id, value)))
}

pub fn param_value<'a>(params: &'a [Param], id: &str) -> Option<&'a str> {
    params.iter().find(|p| p.id == id).map(|p| p.value.as_str())
}

pub(crate) fn param_for_ui(param: &Param) -> String {
    match (param.id.as_str(), param.value.as_str()) {
        (FAST, "true") => "Fast".into(),
        (FAST, "false") => "Standard".into(),
        (_, "xhigh" | "extra-high") => "Extra High".into(),
        (_, "high") => "High".into(),
        (id, "true") => id.to_owned(),
        (id, "false") => format!("{id}: off"),
        (_, value) => value.to_owned(),
    }
}
