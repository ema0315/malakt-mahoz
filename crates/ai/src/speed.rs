use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{json, Value};

use crate::control::{is_on, value_label, Choice, Control, Param, FAST};
use crate::provider::Provider;
use crate::seat;
use crate::usage;
use crate::wire::{self, Wire};

const PERSISTENT: &str = "persistent";
const PERSISTENT_MODEL: &str = "gpt-6.3-astra";

pub const PERSISTENT_WAIT: Duration = Duration::from_secs(25 * 60 * 60);

pub fn outlasts(body: &Value) -> bool {
    !body["reasoning"]["experimental"]["persistent"].is_null()
}

pub fn request_body(
    provider: Provider,
    wire: Wire,
    request: &wire::Request<'_>,
    speed: Speed,
) -> Value {
    let mut body = wire::body(wire, request);
    speed.put(&mut body);
    if wire == Wire::Chat {
        body["stream"] = true.into();
        if usage::asks_usage(provider) {
            body["stream_options"] = json!({"include_usage": true});
        }
    }
    body
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Speed {
    pub fast: bool,
    pub persistent: bool,
}

pub fn controls(model: &str) -> Vec<Control> {
    let switch = |id: &str, label: &str| Control {
        id: id.to_owned(),
        label: label.to_owned(),
        switch: true,
        choices: ["false", "true"]
            .into_iter()
            .map(|value| Choice {
                value: value.to_owned(),
                label: label.to_owned(),
            })
            .collect(),
    };
    let mut controls = vec![switch(FAST, "Fast")];
    if model == PERSISTENT_MODEL {
        controls.push(switch(PERSISTENT, "Persistent"));
    }
    controls
}

pub fn knobs(model: &str) -> Vec<Value> {
    controls(model)
        .iter()
        .map(|control| {
            let choices = control.choices.iter().map(|choice| {
                let name = value_label(control, &choice.value);
                let on = is_on(&choice.value);
                json!({"id": choice.value, "name": name, "on": on})
            });
            json!({
                "id": control.id, "name": control.label, "switch": control.switch,
                "value": "false", "usual": "false", "choices": choices.collect::<Vec<_>>(),
            })
        })
        .collect()
}

fn chosen(params: &BTreeMap<String, String>, model: &str) -> BTreeMap<String, String> {
    params
        .get(&seat::effort_key(Provider::ChatGpt, model))
        .and_then(|saved| serde_json::from_str(saved).ok())
        .unwrap_or_default()
}

pub fn values(params: &BTreeMap<String, String>, model: &str) -> Vec<Param> {
    let chosen = chosen(params, model);
    controls(model)
        .iter()
        .map(|control| {
            let value = chosen.get(&control.id).map_or("false", String::as_str);
            Param::new(&control.id, value)
        })
        .collect()
}

impl Speed {
    pub fn of(params: &BTreeMap<String, String>, model: &str) -> Self {
        let on = |id: &str| {
            values(params, model)
                .iter()
                .any(|p| p.id == id && is_on(&p.value))
        };
        Self {
            fast: on(FAST),
            persistent: on(PERSISTENT),
        }
    }

    pub fn put(self, body: &mut Value) {
        if self.fast {
            body["service_tier"] = "fast".into();
        }
        if self.persistent {
            body["reasoning"] = json!({"experimental": {"persistent": {"deadline": "24h"}}});
            body["include"] = json!(["reasoning.encrypted_content"]);
            if let Some(tools) = body["tools"].as_array_mut() {
                tools.push(json!({"type": "clock"}));
            }
        }
    }

    pub fn without_refused(self, error: &str) -> Option<(Self, String)> {
        let error = error.to_lowercase();
        let says = |words: &[&str]| words.iter().any(|word| error.contains(word));
        let mut kept = self;
        let mut dropped = Vec::new();
        if self.fast && says(&["service_tier"]) {
            kept.fast = false;
            dropped.push("Fast");
        }
        if self.persistent && says(&["persistent", "clock", "reasoning", "tools["]) {
            kept.persistent = false;
            dropped.push("Persistent");
        }
        (kept != self).then(|| (kept, dropped.join(" / ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(model: &str, chosen: Value) -> BTreeMap<String, String> {
        [(format!("chatgpt:{model}"), chosen.to_string())].into()
    }

    #[test]
    fn both_are_off_until_picked_and_persistent_is_only_for_astra() {
        assert_eq!(
            Speed::of(&BTreeMap::new(), PERSISTENT_MODEL),
            Speed::default()
        );
        let picked = json!({"fast": "true", "persistent": "true"});
        let both = Speed::of(&params(PERSISTENT_MODEL, picked.clone()), PERSISTENT_MODEL);
        assert_eq!((both.fast, both.persistent), (true, true));
        let other = Speed::of(&params("gpt-6.2-sol", picked), "gpt-6.2-sol");
        assert_eq!((other.fast, other.persistent), (true, false));
    }

    #[test]
    fn the_picked_ones_are_put_into_the_request() {
        let mut body = json!({"tools": [], "reasoning": {"effort": "high"}});
        Speed::default().put(&mut body);
        assert_eq!(body, json!({"tools": [], "reasoning": {"effort": "high"}}));
        let both = Speed {
            fast: true,
            persistent: true,
        };
        both.put(&mut body);
        assert_eq!(body["service_tier"], "fast");
        assert_eq!(
            body["reasoning"]["experimental"]["persistent"]["deadline"],
            "24h"
        );
        assert!(body["reasoning"]["effort"].is_null());
        assert_eq!(body["tools"], json!([{"type": "clock"}]));
    }

    #[test]
    fn a_chat_request_is_streamed_and_the_picked_speed_goes_with_every_request() {
        let request = wire::Request {
            model: "q7xk2mvp",
            effort: crate::provider::Effort::Default,
            system: "",
            turns: &[],
            tools: &[],
            fallbacks: false,
            prefix_ttl: None,
            media: wire::Media::None,
            plan: false,
        };
        let fast = Speed {
            fast: true,
            persistent: false,
        };
        let chat = request_body(Provider::OpenCode, Wire::Chat, &request, Speed::default());
        assert_eq!(chat["stream"], true);
        assert_eq!(chat["stream_options"]["include_usage"], true);
        let responses = request_body(Provider::ChatGpt, Wire::Responses, &request, fast);
        assert_eq!(responses["service_tier"], "fast");
        assert!(responses["stream_options"].is_null());
    }

    #[test]
    fn only_a_persistent_request_waits_past_its_deadline() {
        let mut body = json!({});
        Speed::default().put(&mut body);
        assert!(!outlasts(&body));
        let persistent = Speed {
            fast: false,
            persistent: true,
        };
        persistent.put(&mut body);
        assert!(outlasts(&body));
        assert!(PERSISTENT_WAIT > Duration::from_secs(24 * 60 * 60));
    }

    #[test]
    fn only_the_refused_one_is_taken_off() {
        let both = Speed {
            fast: true,
            persistent: true,
        };
        let (kept, dropped) = both.without_refused("x\nservice_tier").unwrap();
        assert_eq!(
            (kept.fast, kept.persistent, dropped.as_str()),
            (false, true, "Fast")
        );
        let (kept, dropped) = both.without_refused("x\ntools[1].type").unwrap();
        assert_eq!(
            (kept.fast, kept.persistent, dropped.as_str()),
            (true, false, "Persistent")
        );
        assert_eq!(both.without_refused("x\nmodel"), None);
    }
}
