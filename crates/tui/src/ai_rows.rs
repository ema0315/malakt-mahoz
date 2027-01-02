use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use malakt_ai::chatgpt;
use malakt_ai::gauge::CLAUDE_AGENT;
use malakt_ai::keys::{self, KeyStore, Source};
use malakt_ai::provider::{Compat, Shape};
use malakt_ai::seat::{offered, Seats};
use malakt_ai::shell::Shell;
use malakt_ai::{Effort, Provider};
use malakt_core::{Error, Store};
use malakt_term::Profile;
use malakt_words::say;

use crate::model::Known;
use crate::seat::{self, Seat};
use crate::shared::{Setting, COORDINATOR, EFFORT, KEY};

pub fn coordinator_setting(provider: Provider) -> String {
    format!("ai.coordinator.{}", provider.as_str())
}

pub const ADD: &str = "ai.custom.add";
pub const NAME: &str = "ai.custom.name";
pub const URL: &str = "ai.custom.url";
pub const SHAPE: &str = "ai.custom.shape";
pub const REMOVE: &str = "ai.custom.remove";
pub const SHELL: &str = "ai.shell";
pub const ACP_SHELL: &str = "ai.acp_shell";

pub const ACCOUNT: &str = "ai.github";
pub const CHATGPT: &str = "ai.chatgpt";

pub enum SigningIn {
    Waiting(Arc<AtomicBool>),
    Out,
}

fn chatgpt_text(account: Result<Option<chatgpt::Account>, String>) -> String {
    match account {
        Err(error) => error,
        Ok(account) => match account.filter(chatgpt::Account::signed_in) {
            None => say!("ChatGPT で続ける").into(),
            Some(account) => {
                let who = account
                    .email
                    .unwrap_or_else(|| say!("ChatGPT のプランを使用中").into());
                format!("{who}  {}", say!("Enter でサインアウト"))
            }
        },
    }
}

pub fn fill_chatgpt(rows: &mut Vec<Setting>, keychain: &dyn KeyStore, signing: Option<&SigningIn>) {
    let value = match signing {
        Some(SigningIn::Waiting(_)) => say!("Enter でキャンセル").into(),
        Some(SigningIn::Out) => say!("サインアウト中").into(),
        None => chatgpt_text(chatgpt::Account::load(keychain)),
    };
    if let Some(at) = rows.iter().position(|row| row.key == "ai.model") {
        let row = Setting {
            key: CHATGPT.into(),
            name: say!("ChatGPT アカウント").into(),
            value,
            ..Setting::default()
        };
        rows.insert(at + 1, row);
    }
}

pub fn account_text(read: Option<&Option<String>>) -> String {
    match read {
        None => say!("Enter で確認").into(),
        Some(Some(login)) => format!("@{login}"),
        Some(None) => say!("gh にログインしていません").into(),
    }
}

pub fn owns(key: &str) -> bool {
    [
        ACCOUNT,
        CHATGPT,
        KEY,
        EFFORT,
        COORDINATOR,
        NAME,
        URL,
        SHAPE,
        REMOVE,
        SHELL,
        ACP_SHELL,
    ]
    .contains(&key)
}

fn seats(store: &Store) -> malakt_core::Result<Seats> {
    let loaded = Seats::load(store);
    match loaded.error {
        Some(error) => Err(Error::Invalid(error)),
        None => Ok(loaded.seats),
    }
}

pub fn add_service(store: &mut Store, bot: &str) -> malakt_core::Result<()> {
    let added = seats(store)?.add_custom(store).map_err(Error::Invalid)?;
    seat::choose_provider(store, bot, added)
}

pub fn edit_service(
    store: &mut Store,
    provider: Provider,
    name: &str,
    url: &str,
    shape: Shape,
) -> malakt_core::Result<()> {
    let mut seats = seats(store)?;
    let at = seats.customs.iter().position(|p| *p == provider);
    let Some((at, old)) = at.and_then(|at| Some((at, seats.customs[at].compat()?))) else {
        return Ok(());
    };
    let Some(number) = old.number() else {
        return Ok(());
    };
    let name = Some(name.trim()).filter(|n| !n.is_empty());
    let edited = Compat::custom(number, name.unwrap_or(old.name), url, shape);
    let mut customs = seats.customs.clone();
    customs[at] = Provider::Compat(edited);
    seats.save_customs(store, customs).map_err(Error::Invalid)
}

pub fn remove_service(
    store: &mut Store,
    keychain: &dyn KeyStore,
    bot: &str,
    provider: Provider,
) -> malakt_core::Result<()> {
    keychain.delete(provider).map_err(Error::Invalid)?;
    seat::choose_provider(store, bot, Provider::Claude)?;
    let mut seats = seats(store)?;
    seats
        .remove_custom(store, provider)
        .and_then(|()| seats.forget_service(store, provider))
        .map_err(Error::Invalid)?;
    store.set_setting(&coordinator_setting(provider), None)
}

fn service_rows(provider: Provider, removing: bool) -> Vec<Setting> {
    let row = |key: &str, name: &str, value: &str| Setting {
        key: key.into(),
        name: name.into(),
        value: value.into(),
        ..Setting::default()
    };
    let mut rows = vec![row(ADD, say!("サービスを追加"), "")];
    let Some(custom) = provider.compat().filter(|c| c.is_custom()) else {
        return rows;
    };
    let mut shape = row(SHAPE, say!("形式"), custom.shape.as_str());
    shape.choices = Shape::ALL
        .into_iter()
        .map(|s| (s.as_str().into(), s.label().into()))
        .collect();
    let asked = match removing {
        true => say!("もう一度押すと削除"),
        false => "",
    };
    rows.extend([
        row(NAME, say!("名前"), custom.name),
        row(URL, "URL", custom.base),
        shape,
        row(REMOVE, say!("サービスを削除"), asked),
    ]);
    rows
}

fn shell_row(row: &mut Setting, store: &Store, profiles: &[Profile]) -> malakt_core::Result<()> {
    let kept = store.setting(SHELL)?;
    let ai = kept.as_deref().map_or_else(Shell::standard, Shell::of_id);
    let standard = match row.key.as_str() {
        ACP_SHELL if !ai.is_wsl() => ai,
        _ => Shell::standard(),
    };
    let standard = say!("標準（{shell}）", shell = standard.name());
    row.value = store.setting(&row.key)?.unwrap_or_default();
    row.choices = std::iter::once((String::new(), standard))
        .chain(profiles.iter().map(|p| (p.id.clone(), p.name.clone())))
        .collect();
    Ok(())
}

pub struct Kept {
    pub shown: String,
    pub removable: bool,
}

pub fn key_state(keychain: &dyn KeyStore, provider: Provider) -> Result<Kept, String> {
    let env = |name: &str| std::env::var(name).ok();
    let found = keys::lookup(keychain, provider, env)?;
    let found = found.filter(|(_, source)| *source != Source::None);
    Ok(match found {
        Some((key, Source::Env)) => {
            let name = provider.env_var();
            let env = say!("環境変数 {name}", name);
            Kept {
                shown: format!("{}  {env}", keys::masked(&key)),
                removable: false,
            }
        }
        Some((key, _)) => Kept {
            shown: keys::masked(&key),
            removable: true,
        },
        None => Kept {
            shown: say!("未登録").into(),
            removable: false,
        },
    })
}

fn takes_a_key(provider: Provider) -> bool {
    !matches!(provider, Provider::ChatGpt | Provider::GrokBuild) && !provider.is_agent()
}

pub fn fill(
    rows: &mut Vec<Setting>,
    store: &Store,
    seat: &Seat,
    keychain: Option<&dyn KeyStore>,
    profiles: &[Profile],
    removing: bool,
) -> malakt_core::Result<()> {
    let provider = seat.provider;
    let service = provider.label();
    let shell = seat.shell.as_deref();
    let offered: Vec<Effort> = match provider.is_agent() {
        true => Known::read(store).efforts(provider, shell, &seat.model),
        false => {
            let known = Known::read(store);
            let told = known.told(provider, &seat.model);
            offered(provider, told.as_deref())
        }
    };
    let coordinator = store.setting(&coordinator_setting(provider))?;
    let mut kept = Vec::new();
    for mut row in std::mem::take(rows) {
        match row.key.as_str() {
            KEY if !takes_a_key(provider) => continue,
            "AiClaudeQuota" if provider.as_str() != CLAUDE_AGENT => continue,
            KEY => {
                row.name = format!("{}  {service}", row.name);
                if let Some(keychain) = keychain {
                    row.value =
                        key_state(keychain, provider).map_or_else(|e| e, |state| state.shown);
                }
                row.choices = Vec::new();
            }
            EFFORT if offered.is_empty() => continue,
            EFFORT => {
                row.value = seat.effort.as_str().into();
                row.choices = offered
                    .iter()
                    .map(|e| (e.as_str().into(), e.label().into()))
                    .collect();
            }
            COORDINATOR => {
                row.value = coordinator.clone().unwrap_or_default();
                row.choices = vec![(String::new(), say!("今のモデル").into())];
            }
            SHELL | ACP_SHELL => shell_row(&mut row, store, profiles)?,
            _ => {}
        }
        let after = row.key == "ai.model";
        kept.push(row);
        if after {
            kept.extend(service_rows(provider, removing));
        }
    }
    *rows = kept;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_ai::keys::MemoryKeys;

    #[test]
    fn the_chatgpt_account_row_follows_the_sign_in() {
        let keys = MemoryKeys::default();
        let shown = |signing: Option<&SigningIn>| {
            let mut rows = vec![Setting {
                key: "ai.model".into(),
                ..Setting::default()
            }];
            fill_chatgpt(&mut rows, &keys, signing);
            rows.pop().unwrap().value
        };
        assert_eq!(shown(None), "ChatGPT で続ける");
        let waiting = SigningIn::Waiting(Arc::default());
        assert_eq!(shown(Some(&waiting)), "Enter でキャンセル");
        chatgpt::Account {
            host_id: "n4rj9w".into(),
            client_id: Some("w5hk8d".into()),
            email: Some("q7xk2mvp@t8mz4q.example".into()),
            refresh_token: Some("k92cvb".into()),
        }
        .save(&keys)
        .unwrap();
        assert_eq!(shown(None), "q7xk2mvp@t8mz4q.example  Enter でサインアウト");
        assert_eq!(shown(Some(&SigningIn::Out)), "サインアウト中");
    }

    #[test]
    fn a_saved_key_is_shown_only_by_its_tail() {
        let keys = MemoryKeys::default();
        keys.set(Provider::Claude, "r5vbn8qkw2ze").unwrap();
        let state = key_state(&keys, Provider::Claude).unwrap();
        assert_eq!((state.shown.as_str(), state.removable), ("••••w2ze", true));
    }

    #[test]
    fn a_service_is_added_edited_and_removed_with_its_key() {
        let mut store = Store::open_in_memory().unwrap();
        let keys = MemoryKeys::default();
        let bot = store.ai_bots().unwrap().remove(0).id;
        add_service(&mut store, &bot).unwrap();
        let added = Seat::of_bot(&store, &bot).provider;
        keys.set(added, "r5vbn8qk").unwrap();
        let url = "https://q7xk2mvp.example/v1/messages/";
        edit_service(&mut store, added, "w5t2", url, Shape::Claude).unwrap();
        let edited = Seat::of_bot(&store, &bot).provider;
        let custom = edited.compat().unwrap();
        assert_eq!(
            (custom.name, custom.base, custom.shape),
            ("w5t2", "https://q7xk2mvp.example/v1", Shape::Claude)
        );
        remove_service(&mut store, &keys, &bot, edited).unwrap();
        assert_eq!(Seat::of_bot(&store, &bot).provider, Provider::Claude);
        assert!(seats(&store).unwrap().customs.is_empty());
        assert_eq!(keys.get(added).unwrap(), None);
    }

    #[test]
    fn the_github_account_is_shown_after_it_is_read() {
        assert_eq!(account_text(None), "Enter で確認");
        assert_eq!(account_text(Some(&Some("q7xk2mvp".into()))), "@q7xk2mvp");
        assert_eq!(account_text(Some(&None)), "gh にログインしていません");
    }

    #[test]
    fn a_service_signed_in_or_run_as_an_agent_takes_no_key() {
        assert!(takes_a_key(Provider::Claude));
        assert!(takes_a_key(Provider::Local));
        assert!(!takes_a_key(Provider::ChatGpt));
    }

    #[test]
    fn the_chatgpt_account_row_is_put_after_the_model() {
        let mut rows = vec![Setting {
            key: "ai.model".into(),
            ..Setting::default()
        }];
        fill_chatgpt(&mut rows, &MemoryKeys::default(), None);
        let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(keys, ["ai.model", CHATGPT]);
    }
}
