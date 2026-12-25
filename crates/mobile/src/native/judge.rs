use super::chat::services;
use malakt_ai::seat::{seated, Offered, Wish};
use serde::Deserialize;
use serde_json::{json, Value};

const PLAN: &str = "chatgpt";

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Link {
    kind: String,
    endpoint: String,
    model: String,
    provider: Option<String>,
    key: bool,
}

impl Link {
    fn fault(&self) -> Option<&'static str> {
        let provider = self.provider.as_deref();
        let account = self.endpoint == crate::account::RESPONSES_URL && !self.key;
        if self.model.trim().is_empty() {
            return Some("モデルを選んでください");
        }
        if provider == Some(PLAN) || provider.is_none() && account {
            return (!account).then_some("ChatGPT アカウントでサインインしてください");
        }
        if self.endpoint == services::AGENT {
            return None;
        }
        let address = services::address(provider.unwrap_or_default(), &self.endpoint);
        address.is_none().then_some(services::UNKNOWN_ADDRESS)
    }

    fn ready(&self, signed: bool) -> bool {
        let entered = match self.kind.as_str() {
            "plan" => signed,
            "api" => self.key,
            _ => true,
        };
        entered && self.fault().is_none()
    }

    fn lists(&self, signed: bool) -> bool {
        let secure = self.endpoint.starts_with("https://");
        match self.kind.as_str() {
            "plan" => signed,
            "api" => self.key,
            "local" => secure || self.endpoint.starts_with("http://"),
            "custom" => secure,
            _ => self.ready(signed),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Service {
    #[serde(flatten)]
    offered: Offered,
    link: Link,
}

#[derive(Deserialize)]
#[serde(tag = "judge", rename_all = "snake_case")]
pub(crate) enum Judge {
    Link {
        link: Link,
        #[serde(default)]
        signed: bool,
    },
    Seat {
        services: Vec<Service>,
        signed: bool,
        wish: Wish,
    },
}

impl Judge {
    pub fn run(self) -> Value {
        match self {
            Self::Link { link, signed } => json!({
                "ready": link.ready(signed),
                "lists": link.lists(signed),
                "fault": link.fault().unwrap_or_default(),
            }),
            Self::Seat {
                services,
                signed,
                wish,
            } => {
                let fill = |Service { offered, link }: Service| Offered {
                    ready: link.ready(signed),
                    model: link.model,
                    ..offered
                };
                let services: Vec<_> = services.into_iter().map(fill).collect();
                json!(seated(&services, &wish))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(link: Value, signed: bool) -> (bool, bool, String) {
        let ask = json!({"judge": "link", "link": link, "signed": signed});
        let told = serde_json::from_value::<Judge>(ask).unwrap().run();
        let flag = |key: &str| told[key].as_bool().unwrap();
        let fault = told["fault"].as_str().unwrap().to_owned();
        (flag("ready"), flag("lists"), fault)
    }

    fn link(kind: &str, endpoint: &str, key: bool) -> Value {
        json!({"kind": kind, "endpoint": endpoint, "model": "q7xk2mvp", "provider": kind, "key": key})
    }

    fn ok(ready: bool, lists: bool) -> (bool, bool, String) {
        (ready, lists, String::new())
    }

    #[test]
    fn a_service_with_a_key_is_ready_once_the_key_is_entered() {
        let at = "https://y9fz3wqd.example/v1";
        assert_eq!(told(link("api", at, false), false), ok(false, false));
        assert_eq!(told(link("api", at, true), false), ok(true, true));
        let mut unnamed = link("api", at, true);
        unnamed["model"] = json!(" ");
        let fault = "モデルを選んでください".to_owned();
        assert_eq!(told(unnamed, false), (false, true, fault));
    }

    #[test]
    fn an_account_is_ready_while_it_is_signed_in() {
        let mut account = link("plan", crate::account::RESPONSES_URL, false);
        account["provider"] = json!(PLAN);
        assert_eq!(told(account.clone(), true), ok(true, true));
        assert_eq!(told(account, false), ok(false, false));
    }

    #[test]
    fn only_a_local_server_is_reached_without_encryption() {
        let open = "http://y9fz3wqd.example:1234";
        assert_eq!(told(link("local", open, false), false), ok(true, true));
        let fault = services::UNKNOWN_ADDRESS.to_owned();
        assert_eq!(
            told(link("custom", open, false), false),
            (false, false, fault)
        );
        let secure = "https://y9fz3wqd.example";
        assert_eq!(told(link("custom", secure, false), false), ok(true, true));
    }

    #[test]
    fn an_agent_of_a_pc_needs_no_address_or_key() {
        let agent = link("agent", services::AGENT, false);
        assert_eq!(told(agent, false), ok(true, true));
    }

    #[test]
    fn the_screen_is_told_the_service_model_and_effort_in_use() {
        let at = "https://y9fz3wqd.example/v1";
        let service = |id: &str, key: bool| json!({"id": id, "effort": true, "free": false, "depths": ["default", "high"], "told": {}, "link": link("api", at, key)});
        let ask = json!({
            "judge": "seat",
            "signed": false,
            "services": [service("claude", true), service("openai", false)],
            "wish": {"service": "openai", "model": "m4rt8zkc", "efforts": {"claude:q7xk2mvp": "high"}},
        });
        let told = serde_json::from_value::<Judge>(ask).unwrap().run();
        assert_eq!(
            told,
            json!({"service": "claude", "model": "q7xk2mvp", "effort": "high", "ready": true, "kept": false})
        );
    }
}
