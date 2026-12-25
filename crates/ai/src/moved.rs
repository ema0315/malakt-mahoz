use malakt_core::{chats, Store};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::provider::{normalize_base, Compat, Provider, Shape};
use crate::seat::{BOTS, CUSTOM, EFFORTS, PROVIDER, ROUTINES};

pub const LOCAL_URL: &str = "ai.local.url";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Login {
    pub service: String,
    pub url: String,
    pub model: String,
    pub name: String,
    pub key: String,
    pub chosen: bool,
}

fn shape(service: &str) -> Option<Shape> {
    match service {
        "custom" => Some(Shape::OpenAi),
        "custom-claude" => Some(Shape::Claude),
        "custom-gemini" => Some(Shape::Gemini),
        _ => None,
    }
}

fn rename(store: &mut Store, from: &str, to: &str) -> Result<(), String> {
    let fault = |e: malakt_core::Error| e.to_string();
    if store.setting(PROVIDER).map_err(fault)?.as_deref() == Some(from) {
        store.set_setting(PROVIDER, Some(to)).map_err(fault)?;
    }
    let model = format!("ai.model.{from}");
    if let Some(kept) = store.setting(&model).map_err(fault)? {
        let next = format!("ai.model.{to}");
        store.set_setting(&next, Some(&kept)).map_err(fault)?;
        store.set_setting(&model, None).map_err(fault)?;
    }
    for table in [BOTS, ROUTINES] {
        let Some(mut seats) = table_of(store, table)? else {
            continue;
        };
        for seat in seats.as_object_mut().into_iter().flatten() {
            if seat.1["provider"] == from {
                seat.1["provider"] = json!(to);
            }
        }
        let text = seats.to_string();
        store.set_setting(table, Some(&text)).map_err(fault)?;
    }
    for key in store.setting_keys(&chats::key("*")).map_err(fault)? {
        let Some(mut chat) = table_of(store, &key)? else {
            continue;
        };
        if chat["ai"]["provider"] == from {
            chat["ai"]["provider"] = json!(to);
            let text = chat.to_string();
            store.set_setting(&key, Some(&text)).map_err(fault)?;
        }
    }
    if let Some(Value::Object(efforts)) = table_of(store, EFFORTS)? {
        let head = format!("{from}:");
        let efforts: serde_json::Map<String, Value> = efforts
            .into_iter()
            .map(|(name, effort)| match name.strip_prefix(&head) {
                Some(model) => (format!("{to}:{model}"), effort),
                None => (name, effort),
            })
            .collect();
        let text = Value::Object(efforts).to_string();
        store.set_setting(EFFORTS, Some(&text)).map_err(fault)?;
    }
    Ok(())
}

fn table_of(store: &Store, key: &str) -> Result<Option<Value>, String> {
    let saved = store.setting(key).map_err(|e| e.to_string())?;
    let read = |text: String| serde_json::from_str(&text).map_err(|e| e.to_string());
    saved.map(read).transpose()
}

fn add_custom(store: &mut Store, login: &Login, shape: Shape) -> Result<String, String> {
    let mut all = match table_of(store, CUSTOM)? {
        Some(Value::Array(all)) => all,
        _ => Vec::new(),
    };
    let last = all.iter().filter_map(|one| one["n"].as_u64()).max();
    let number = last.unwrap_or(0) + 1;
    let url = normalize_base(&login.url);
    let host = url.split("://").last().unwrap_or(&url);
    let host = host.split('/').next().unwrap_or(host);
    let name = match login.name.trim() {
        "" => host,
        name => name,
    };
    all.push(json!({"n": number, "name": name, "url": url, "api": shape.as_str()}));
    let text = Value::Array(all).to_string();
    store
        .set_setting(CUSTOM, Some(&text))
        .map_err(|e| e.to_string())?;
    Ok(format!("{}{number}", Compat::CUSTOM))
}

pub fn settle(store: &mut Store, logins: &[Login]) -> Result<Vec<(String, String)>, String> {
    let mut keys = Vec::new();
    for login in logins {
        let service = match (shape(&login.service), Provider::parse(&login.service)) {
            (Some(_), _) if login.url.trim().is_empty() => continue,
            (Some(shape), _) => {
                let service = add_custom(store, login, shape)?;
                rename(store, &login.service, &service)?;
                service
            }
            (None, Some(_)) => login.service.clone(),
            (None, None) => continue,
        };
        let mut fill = |key: &str, value: &str| -> Result<(), String> {
            let kept = store.setting(key).map_err(|e| e.to_string())?;
            if kept.is_some() || value.is_empty() {
                return Ok(());
            }
            store
                .set_setting(key, Some(value))
                .map_err(|e| e.to_string())
        };
        fill(&format!("ai.model.{service}"), &login.model)?;
        if service == Provider::Local.as_str() {
            fill(LOCAL_URL, &normalize_base(&login.url))?;
        }
        if login.chosen {
            fill(PROVIDER, &service)?;
        }
        if !login.key.is_empty() && service != Provider::ChatGpt.as_str() {
            keys.push((format!("api-key-{service}"), login.key.clone()));
        }
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seat::Seats;

    fn login(service: &str, url: &str, key: &str) -> Login {
        Login {
            service: service.into(),
            url: url.into(),
            model: "q7xk2mvp".into(),
            key: key.into(),
            ..Login::default()
        }
    }

    #[test]
    fn a_key_moves_to_the_same_service() {
        let mut s = Store::open_in_memory().unwrap();
        let mut one = login("claude", "https://n4rj9w.example/v1", "r5vbn8qk");
        one.chosen = true;
        let keys = settle(&mut s, &[one]).unwrap();
        assert_eq!(keys, [("api-key-claude".into(), "r5vbn8qk".into())]);
        let get = |key: &str| s.setting(key).unwrap();
        assert_eq!(get(PROVIDER).as_deref(), Some("claude"));
        assert_eq!(get("ai.model.claude").as_deref(), Some("q7xk2mvp"));
    }

    #[test]
    fn an_own_server_becomes_a_numbered_service_everywhere_it_is_used() {
        let mut s = Store::open_in_memory().unwrap();
        let seat = json!({"b3xv7t": {"provider": "custom", "model": "q7xk2mvp", "effort": "low"}});
        s.set_setting(BOTS, Some(&seat.to_string())).unwrap();
        s.set_setting(PROVIDER, Some("custom")).unwrap();
        s.set_setting(EFFORTS, Some(r#"{"custom:q7xk2mvp":"low"}"#))
            .unwrap();
        s.set_setting(
            CUSTOM,
            Some(r#"[{"n":1,"name":"k92cvb","url":"https://k92cvb.example","api":"claude"}]"#),
        )
        .unwrap();
        let at = "https://n4rj9w.example/v1/chat/completions";
        let keys = settle(&mut s, &[login("custom", at, "h3nd8w")]).unwrap();
        assert_eq!(keys, [("api-key-custom-2".into(), "h3nd8w".into())]);
        let seats = Seats::load(&s).seats;
        assert_eq!(seats.customs.len(), 2);
        let added = seats.customs[1].compat().unwrap();
        assert_eq!(added.base, "https://n4rj9w.example/v1");
        assert_eq!(added.name, "n4rj9w.example");
        assert_eq!(seats.bots["b3xv7t"].provider, "custom-2");
        assert!(seats.efforts.contains_key("custom-2:q7xk2mvp"));
        assert_eq!(s.setting(PROVIDER).unwrap().as_deref(), Some("custom-2"));
    }

    #[test]
    fn a_chat_keeps_the_service_and_model_it_was_using() {
        for from in ["custom", "custom-claude", "custom-gemini"] {
            let mut s = Store::open_in_memory().unwrap();
            let chat = |service: &str| {
                let own = json!({"provider": service, "model": "q7xk2mvp", "effort": "low"});
                json!({"id": "c5drx9", "items": [{"text": "吾輩は猫である"}], "ai": own})
            };
            let plain = json!({"id": "m5zx82", "items": []});
            chats::save(&mut s, "c5drx9", &chat(from)).unwrap();
            chats::save(&mut s, "r7dp4x", &chat("claude")).unwrap();
            chats::save(&mut s, "m5zx82", &plain).unwrap();
            settle(&mut s, &[login(from, "https://n4rj9w.example/v1", "")]).unwrap();
            let kept = |id: &str| chats::load(&s, id).unwrap().unwrap();
            assert_eq!(kept("c5drx9"), chat("custom-1"));
            assert_eq!(kept("r7dp4x"), chat("claude"));
            assert_eq!(kept("m5zx82"), plain);
        }
    }

    #[test]
    fn a_local_server_keeps_its_address() {
        let mut s = Store::open_in_memory().unwrap();
        let at = "http://192.168.1.2:1234/v1";
        assert!(settle(&mut s, &[login("local", at, "")])
            .unwrap()
            .is_empty());
        assert_eq!(s.setting(LOCAL_URL).unwrap().as_deref(), Some(at));
    }
}
