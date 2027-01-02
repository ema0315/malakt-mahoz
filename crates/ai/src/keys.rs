use malakt_words::say;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

use crate::provider::Provider;

const SERVICE: &str = "malakt-mahoz";

static CHOSEN: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn set_service(name: String) {
    let _ = CHOSEN.set(name);
}

pub fn service() -> &'static str {
    CHOSEN.get().map_or(SERVICE, String::as_str)
}

pub trait KeyStore: Send + Sync {
    fn read(&self, name: &str, what: &str) -> Result<Option<String>, String>;
    fn write(&self, name: &str, what: &str, value: &str) -> Result<(), String>;
    fn remove(&self, name: &str, what: &str) -> Result<(), String>;

    fn get(&self, provider: Provider) -> Result<Option<String>, String> {
        self.read(&key_name(provider), &key_what(provider))
    }
    fn set(&self, provider: Provider, key: &str) -> Result<(), String> {
        self.write(&key_name(provider), &key_what(provider), key)
    }
    fn delete(&self, provider: Provider) -> Result<(), String> {
        self.remove(&key_name(provider), &key_what(provider))
    }
}

fn key_name(provider: Provider) -> String {
    format!("api-key-{}", provider.as_str())
}

fn key_what(provider: Provider) -> String {
    say!("{service} の API キー", service = provider.label())
}

pub struct Keychain;

pub struct KeychainOf(pub String);

impl KeychainOf {
    fn entry(&self, name: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.0, name)
            .map_err(|e| crate::fault(say!("OS のキーチェーンを開けませんでした。"), e))
    }
}

impl KeyStore for KeychainOf {
    fn read(&self, name: &str, what: &str) -> Result<Option<String>, String> {
        match self.entry(name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(crate::fault(
                &say!("OS のキーチェーンから {what}を読めませんでした。", what),
                e,
            )),
        }
    }

    fn write(&self, name: &str, what: &str, value: &str) -> Result<(), String> {
        self.entry(name)?.set_password(value).map_err(|e| {
            crate::fault(
                &say!("OS のキーチェーンに {what}を保存できませんでした。", what),
                e,
            )
        })
    }

    fn remove(&self, name: &str, what: &str) -> Result<(), String> {
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(crate::fault(
                &say!("OS のキーチェーンから {what}を削除できませんでした。", what),
                e,
            )),
        }
    }
}

impl KeyStore for Keychain {
    fn read(&self, name: &str, what: &str) -> Result<Option<String>, String> {
        KeychainOf(service().to_owned()).read(name, what)
    }

    fn write(&self, name: &str, what: &str, value: &str) -> Result<(), String> {
        KeychainOf(service().to_owned()).write(name, what, value)
    }

    fn remove(&self, name: &str, what: &str) -> Result<(), String> {
        KeychainOf(service().to_owned()).remove(name, what)
    }
}

#[derive(Default)]
pub struct MemoryKeys(Mutex<HashMap<String, String>>);

impl MemoryKeys {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl KeyStore for MemoryKeys {
    fn read(&self, name: &str, _: &str) -> Result<Option<String>, String> {
        Ok(self.map().get(name).cloned())
    }

    fn write(&self, name: &str, _: &str, value: &str) -> Result<(), String> {
        self.map().insert(name.to_owned(), value.to_owned());
        Ok(())
    }

    fn remove(&self, name: &str, _: &str) -> Result<(), String> {
        self.map().remove(name);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Keychain,
    Env,
    None,
    ChatGpt,
    GrokBuild,
}

pub fn lookup(
    store: &dyn KeyStore,
    provider: Provider,
    env: impl Fn(&str) -> Option<String>,
) -> Result<Option<(String, Source)>, String> {
    let from_env = || {
        Some(provider.env_var())
            .filter(|name| !name.is_empty())
            .and_then(&env)
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty())
            .map(|key| (key, Source::Env))
    };
    if provider == Provider::ChatGpt {
        return Ok(crate::chatgpt::Account::load(store)?
            .filter(|account| account.signed_in())
            .map(|account| (account.secret(), Source::ChatGpt)));
    }
    if provider == Provider::GrokBuild {
        return Ok(crate::cursor_sdk::Account::load(store)?
            .filter(|account| account.signed_in())
            .map(|account| (account.secret(), Source::GrokBuild)));
    }
    let found = match store.get(provider) {
        Ok(Some(key)) => Ok(Some((key, Source::Keychain))),
        Ok(None) => Ok(from_env()),
        Err(error) => from_env().map(Some).ok_or(error),
    };
    if provider.needs_key() {
        return found;
    }
    match found {
        Ok(Some(found)) => Ok(Some(found)),
        Ok(None) | Err(_) => Ok(Some((String::new(), Source::None))),
    }
}

pub fn has_key(
    store: &dyn KeyStore,
    provider: Provider,
    env: impl Fn(&str) -> Option<String>,
) -> bool {
    !provider.needs_key() || !matches!(lookup(store, provider, env), Ok(None))
}

pub fn shown(key: &str, source: Source) -> String {
    match source {
        Source::ChatGpt => crate::chatgpt::Account::from_secret(key)
            .and_then(|account| account.email)
            .unwrap_or_else(|| "ChatGPT".into()),
        Source::GrokBuild => crate::cursor_sdk::Account::from_secret(key)
            .and_then(|account| account.email)
            .unwrap_or_else(|| "Grok Build".into()),
        _ => masked(key),
    }
}

pub fn masked(key: &str) -> String {
    let count = key.chars().count();
    if count <= 8 {
        return "••••".into();
    }
    let tail: String = key.chars().skip(count - 4).collect();
    format!("••••{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Broken;

    impl KeyStore for Broken {
        fn read(&self, _: &str, _: &str) -> Result<Option<String>, String> {
            Err("いう考もなかったから別段".into())
        }
        fn write(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
            Err("いう考もなかったから別段".into())
        }
        fn remove(&self, _: &str, _: &str) -> Result<(), String> {
            Err("いう考もなかったから別段".into())
        }
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn keys_are_kept_per_service() {
        let keys = MemoryKeys::default();
        assert_eq!(lookup(&keys, Provider::Claude, no_env), Ok(None));
        keys.set(Provider::Claude, "sk-ant-1").unwrap();
        keys.set(Provider::Cursor, "cur-1").unwrap();
        assert_eq!(
            lookup(&keys, Provider::Claude, no_env),
            Ok(Some(("sk-ant-1".into(), Source::Keychain)))
        );
        assert_eq!(lookup(&keys, Provider::OpenAi, no_env), Ok(None));
        keys.delete(Provider::Claude).unwrap();
        assert_eq!(lookup(&keys, Provider::Claude, no_env), Ok(None));
        assert!(lookup(&keys, Provider::Cursor, no_env).unwrap().is_some());
    }

    #[test]
    fn the_environment_is_used_only_when_the_keychain_has_no_key() {
        let env = |name: &str| (name == "OPENAI_API_KEY").then(|| " sk-env \n".to_owned());
        let keys = MemoryKeys::default();
        assert_eq!(
            lookup(&keys, Provider::OpenAi, env),
            Ok(Some(("sk-env".into(), Source::Env)))
        );
        assert_eq!(lookup(&keys, Provider::Claude, env), Ok(None));
        keys.set(Provider::OpenAi, "sk-chain").unwrap();
        assert_eq!(
            lookup(&keys, Provider::OpenAi, env).unwrap().unwrap().1,
            Source::Keychain
        );
        let empty = |_: &str| Some("  ".to_owned());
        assert_eq!(
            lookup(&MemoryKeys::default(), Provider::Claude, empty),
            Ok(None)
        );
    }

    #[test]
    fn local_ai_works_without_a_key() {
        let keys = MemoryKeys::default();
        let none = Ok(Some((String::new(), Source::None)));
        assert_eq!(lookup(&keys, Provider::Local, no_env), none);
        assert_eq!(lookup(&Broken, Provider::Local, no_env), none);
        keys.set(Provider::Local, "jan-key").unwrap();
        assert_eq!(
            lookup(&keys, Provider::Local, no_env),
            Ok(Some(("jan-key".into(), Source::Keychain)))
        );
    }

    #[test]
    fn a_broken_keychain_is_reported_unless_the_environment_has_a_key() {
        assert!(lookup(&Broken, Provider::Claude, no_env)
            .unwrap_err()
            .contains("いう考もな"));
        let env = |_: &str| Some("sk-env".to_owned());
        assert_eq!(
            lookup(&Broken, Provider::Claude, env),
            Ok(Some(("sk-env".into(), Source::Env)))
        );
    }

    #[test]
    fn masked_keys_show_only_the_tail() {
        assert_eq!(masked("sk-ant-api03-abcdWXYZ"), "••••WXYZ");
        assert_eq!(masked("short"), "••••");
        assert_eq!(masked("りと浮いた時ばかりは"), "••••ばかりは");
    }

    #[test]
    fn chatgpt_uses_the_account_and_chatgpt_api_uses_the_api_key() {
        let keys = MemoryKeys::default();
        keys.set(Provider::OpenAi, "r5vbn8qk").unwrap();
        let account = crate::chatgpt::Account {
            host_id: "x3mz7tqa".into(),
            client_id: Some("p0cw4hjd".into()),
            email: Some("t8ks2nwe@q7xk2mvp.example".into()),
            refresh_token: Some("g6yl1rfu".into()),
        };
        account.save(&keys).unwrap();
        let (secret, source) = lookup(&keys, Provider::ChatGpt, no_env).unwrap().unwrap();
        assert_eq!(source, Source::ChatGpt);
        assert_eq!(secret, account.secret());
        assert_eq!(shown(&secret, source), "t8ks2nwe@q7xk2mvp.example");
        assert_eq!(
            lookup(&keys, Provider::OpenAi, no_env),
            Ok(Some(("r5vbn8qk".into(), Source::Keychain)))
        );
        assert_eq!(lookup(&keys, Provider::Claude, no_env).unwrap(), None);
    }

    #[test]
    fn chatgpt_without_a_signed_in_account_has_no_key() {
        let keys = MemoryKeys::default();
        keys.set(Provider::OpenAi, "r5vbn8qk").unwrap();
        let env = |_: &str| Some("sk-env".to_owned());
        assert_eq!(lookup(&keys, Provider::ChatGpt, env), Ok(None));
        crate::chatgpt::Account {
            host_id: "x3mz7tqa".into(),
            client_id: Some("p0cw4hjd".into()),
            email: None,
            refresh_token: None,
        }
        .save(&keys)
        .unwrap();
        assert_eq!(lookup(&keys, Provider::ChatGpt, env), Ok(None));
    }

    #[test]
    fn keys_are_shown_masked_and_chatgpt_by_its_email_or_name() {
        assert_eq!(shown("r5vbn8qkw2ze", Source::Keychain), "••••w2ze");
        assert_eq!(shown("r5vbn8qkw2ze", Source::Env), "••••w2ze");
        let no_email = crate::chatgpt::Account {
            host_id: String::new(),
            client_id: Some("p0cw4hjd".into()),
            email: None,
            refresh_token: None,
        }
        .secret();
        assert_eq!(shown(&no_email, Source::ChatGpt), "ChatGPT");
    }

    #[test]
    fn keys_are_named_per_service_in_the_store() {
        let keys = MemoryKeys::default();
        keys.set(Provider::Claude, "f2hq9xmb").unwrap();
        assert_eq!(
            keys.read("api-key-claude", "").unwrap().as_deref(),
            Some("f2hq9xmb")
        );
        assert_eq!(key_what(Provider::Claude), "Claude の API キー");
        assert_eq!(key_name(Provider::OpenCodeGo), "api-key-opencode-go");
    }

    #[test]
    fn the_keychain_service_is_chosen_once() {
        set_service("j7wd3kpe".into());
        set_service("n1bx5rca".into());
        assert_eq!(service(), "j7wd3kpe");
    }
}
