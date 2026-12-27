use super::chat::services;
use malakt_ai::seat::{seated, Offered, Wish};
use malakt_ai::shelf::{asks_setup, is_set, shelve, Needs, Signs, UNSET};
use malakt_words::{say, tell};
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
            return Some(say!("モデルを選んでください"));
        }
        if provider == Some(PLAN) || provider.is_none() && account {
            return (!account).then_some(say!("ChatGPT アカウントでサインインしてください"));
        }
        if self.endpoint == services::AGENT {
            return None;
        }
        let address = services::address(provider.unwrap_or_default(), &self.endpoint);
        address.is_none().then_some(tell(services::UNKNOWN_ADDRESS))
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
pub(crate) struct Shown {
    id: String,
    group: String,
    #[serde(default)]
    unset: bool,
    #[serde(default)]
    agent: bool,
    link: Option<Link>,
}

impl Shown {
    fn needs(&self) -> Needs {
        match self.link.as_ref().map(|link| link.kind.as_str()) {
            Some("plan" | "api") => Needs::Key,
            Some("agent") => Needs::Agent,
            None if self.agent => Needs::Agent,
            _ => Needs::Address,
        }
    }

    fn set(&self, signed: bool, agents: Option<&[String]>) -> bool {
        let Some(link) = &self.link else {
            return !self.unset;
        };
        let needs = self.needs();
        let signs = Signs {
            keyed: if link.kind == "plan" {
                signed
            } else {
                link.key
            },
            addressed: !link.endpoint.trim().is_empty(),
            linked: false,
            agents,
        };
        is_set(&self.id, needs, signs)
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
    Shelf {
        services: Vec<Shown>,
        #[serde(default)]
        signed: bool,
        agents: Option<Vec<String>>,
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
            Self::Shelf {
                services,
                signed,
                agents,
            } => {
                let set = |row: &Shown| row.set(signed, agents.as_deref());
                let groups = shelve(services, |row| row.group.clone(), set).into_iter();
                let groups = groups.map(|(name, rows)| {
                    let asked = rows.iter().filter(|row| asks_setup(row.needs(), set(row)));
                    let bare: Vec<_> = asked.map(|row| row.id.clone()).collect();
                    let ids: Vec<_> = rows.into_iter().map(|row| row.id).collect();
                    let unset = name == malakt_words::tell(UNSET);
                    json!({"unset": unset, "name": name, "ids": ids, "bare": bare})
                });
                json!({ "groups": groups.collect::<Vec<_>>() })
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

    fn shelved(ask: Value) -> Value {
        let told = serde_json::from_value::<Judge>(ask).unwrap().run();
        let groups = told["groups"].as_array().unwrap().iter();
        groups
            .map(|group| json!([group["name"], group["ids"], group["unset"]]))
            .collect()
    }

    #[test]
    fn services_without_their_settings_are_listed_last() {
        let row =
            |id: &str, group: &str, link: Value| json!({"id": id, "group": group, "link": link});
        let at = "https://y9fz3wqd.example/v1";
        let services = json!([
            row("chatgpt", "g1", link("plan", at, false)),
            row("claude", "g2", link("api", at, false)),
            row("openai", "g2", link("api", at, true)),
            row("acp-codex", "g3", link("agent", services::AGENT, false)),
            row("acp-claude", "g3", link("agent", services::AGENT, false)),
            row("custom-3", "g3", link("agent", services::AGENT, false)),
            row("local", "g4", link("local", "", false)),
            row("custom", "g2", link("custom", at, false)),
        ]);
        let ask = json!({"judge": "shelf", "services": services, "agents": ["acp-codex"]});
        assert_eq!(
            shelved(ask),
            json!([
                ["g2", ["openai", "custom"], false],
                ["g3", ["acp-codex", "custom-3"], false],
                ["未設定", ["chatgpt", "claude", "acp-claude", "local"], true],
            ])
        );
        let signed = json!([row("chatgpt", "g1", link("plan", at, false))]);
        let ask = json!({"judge": "shelf", "services": signed, "signed": true});
        assert_eq!(shelved(ask), json!([["g1", ["chatgpt"], false]]));
    }

    #[test]
    fn an_agent_without_a_sign_of_it_is_chosen_without_asking_for_settings() {
        let at = "https://y9fz3wqd.example/v1";
        let services = json!([
            {"id": "claude", "group": "g1", "link": link("api", at, false)},
            {"id": "acp-claude", "group": "g2", "link": link("agent", services::AGENT, false)},
            {"id": "acp-opencode", "group": "g2", "unset": true, "agent": true},
            {"id": "openai", "group": "g1", "unset": true},
        ]);
        let ask = json!({"judge": "shelf", "services": services, "agents": []});
        let told = serde_json::from_value::<Judge>(ask).unwrap().run();
        assert_eq!(
            told["groups"][0]["ids"],
            json!(["claude", "acp-claude", "acp-opencode", "openai"])
        );
        assert_eq!(told["groups"][0]["bare"], json!(["claude", "openai"]));
    }

    #[test]
    fn the_services_of_a_pc_are_listed_as_the_pc_says() {
        let services = json!([
            {"id": "claude", "group": "g2", "unset": true},
            {"id": "openai", "group": "g2", "unset": false},
        ]);
        let ask = json!({"judge": "shelf", "services": services});
        assert_eq!(
            shelved(ask),
            json!([["g2", ["openai"], false], ["未設定", ["claude"], true]])
        );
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
