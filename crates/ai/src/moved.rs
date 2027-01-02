use std::collections::BTreeMap;

use malakt_core::{chats, Store};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[cfg(feature = "desktop")]
use crate::keys::KeyStore;
use crate::provider::{normalize_base, Compat, Provider, Shape};
use crate::seat::{Seats, BOTS, CUSTOM, EFFORTS, PROVIDER, ROUTINES};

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
        let signed_in = [Provider::ChatGpt, Provider::GrokBuild];
        if !login.key.is_empty() && !signed_in.iter().any(|p| service == p.as_str()) {
            keys.push((format!("api-key-{service}"), login.key.clone()));
        }
    }
    Ok(keys)
}

fn loaded(store: &Store) -> Result<Seats, String> {
    let loaded = Seats::load(store);
    match loaded.error {
        Some(error) => Err(error),
        None => Ok(loaded.seats),
    }
}

#[cfg(feature = "desktop")]
pub fn gather(store: &Store, keys: &dyn KeyStore) -> Result<Vec<Login>, String> {
    let fault = |e: malakt_core::Error| e.to_string();
    let seats = loaded(store)?;
    let chosen = store.setting(PROVIDER).map_err(fault)?;
    let mut logins = Vec::new();
    for provider in seats.providers() {
        let service = provider.as_str();
        let own = provider.compat().filter(|c| c.is_custom());
        let chosen = chosen.as_deref() == Some(service);
        let local = match provider {
            Provider::Local => store.setting(LOCAL_URL).map_err(fault)?,
            _ => None,
        };
        let keyless = provider.runs_cli() || provider == Provider::ChatGpt;
        let key = match keyless {
            true => None,
            false => keys.get(provider)?,
        };
        let server = own.filter(|_| !provider.runs_cli());
        if !chosen && key.is_none() && local.is_none() && server.is_none() {
            continue;
        }
        let kept = seats.models.get(service).cloned();
        logins.push(Login {
            service: service.to_owned(),
            url: server.map_or(local.unwrap_or_default(), |c| c.base.to_owned()),
            model: kept.unwrap_or_default(),
            name: server.map_or("", |c| c.name).to_owned(),
            key: key.unwrap_or_default(),
            chosen,
        });
    }
    Ok(logins)
}

pub fn settle_on_phone(store: &mut Store) -> Result<BTreeMap<String, String>, String> {
    let fault = |e: malakt_core::Error| e.to_string();
    let chosen = store.setting(PROVIDER).map_err(fault)?;
    let mut customs = loaded(store)?.customs;
    customs.sort_by_key(|one| chosen.as_deref() != Some(one.as_str()));
    let mut names = BTreeMap::new();
    let mut placed = Vec::new();
    for custom in customs.iter().filter_map(|one| one.compat()) {
        let to = match custom.shape {
            Shape::OpenAi => "custom",
            Shape::Claude => "custom-claude",
            Shape::Gemini => "custom-gemini",
            Shape::Acp => continue,
        };
        if names.values().any(|taken| taken == to) {
            continue;
        }
        rename(store, custom.id, to)?;
        names.insert(custom.id.to_owned(), to.to_owned());
        placed.extend(custom.number());
    }
    if let Some(Value::Array(mut all)) = table_of(store, CUSTOM)? {
        all.retain(|one| {
            !placed
                .iter()
                .any(|n| one["n"].as_u64() == Some((*n).into()))
        });
        let text = (!all.is_empty()).then(|| Value::Array(all).to_string());
        store.set_setting(CUSTOM, text.as_deref()).map_err(fault)?;
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[cfg(feature = "desktop")]
    #[test]
    fn the_services_in_use_leave_the_pc_with_their_keys() {
        use crate::keys::MemoryKeys;
        let mut s = Store::open_in_memory().unwrap();
        s.set_setting(PROVIDER, Some("custom-2")).unwrap();
        let customs = json!([
            {"n": 1, "name": "k92cvb", "url": "https://k92cvb.example/v1", "api": "openai"},
            {"n": 2, "name": "b3xv7t", "url": "https://b3xv7t.example/v1", "api": "openai"},
        ]);
        s.set_setting(CUSTOM, Some(&customs.to_string())).unwrap();
        s.set_setting("ai.model.custom-2", Some("q7xk2mvp"))
            .unwrap();
        let keys = MemoryKeys::default();
        keys.write("api-key-claude", "", "r5vbn8qk").unwrap();
        keys.write("api-key-custom-2", "", "h3nd8w").unwrap();
        let logins = gather(&s, &keys).unwrap();
        let named = |id: &str| logins.iter().find(|one| one.service == id).unwrap();
        assert_eq!(logins.len(), 3);
        assert_eq!(named("claude").key, "r5vbn8qk");
        assert_eq!(named("custom-1").url, "https://k92cvb.example/v1");
        let chosen = named("custom-2");
        assert!(chosen.chosen && !named("claude").chosen);
        assert_eq!(
            (&*chosen.name, &*chosen.model, &*chosen.key),
            ("b3xv7t", "q7xk2mvp", "h3nd8w")
        );
    }

    #[test]
    fn the_chosen_server_takes_the_place_a_phone_has_for_its_kind() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_setting(PROVIDER, Some("custom-2")).unwrap();
        let customs = json!([
            {"n": 1, "name": "k92cvb", "url": "https://k92cvb.example/v1", "api": "openai"},
            {"n": 2, "name": "b3xv7t", "url": "https://b3xv7t.example/v1", "api": "openai"},
            {"n": 3, "name": "n4rj9w", "url": "https://n4rj9w.example/v1", "api": "claude"},
            {"n": 4, "name": "z6qp3n", "url": "z6qp3n acp", "api": "acp"},
        ]);
        s.set_setting(CUSTOM, Some(&customs.to_string())).unwrap();
        let seat = json!({"b3xv7t": {"provider": "custom-2", "model": "q7xk2mvp"}});
        s.set_setting(BOTS, Some(&seat.to_string())).unwrap();
        let names = settle_on_phone(&mut s).unwrap();
        let names: Vec<_> = names.iter().map(|(a, b)| (&**a, &**b)).collect();
        assert_eq!(
            names,
            [("custom-2", "custom"), ("custom-3", "custom-claude")]
        );
        let seats = Seats::load(&s).seats;
        assert_eq!(seats.bots["b3xv7t"].provider, "custom");
        let left: Vec<_> = seats.customs.iter().map(|one| one.as_str()).collect();
        assert_eq!(left, ["custom-1", "custom-4"]);
        assert_eq!(s.setting(PROVIDER).unwrap().as_deref(), Some("custom"));
    }
}
