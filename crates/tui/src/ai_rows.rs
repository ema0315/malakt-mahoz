use malakt_ai::keys::{self, KeyStore, Source};
use malakt_ai::seat::offered;
use malakt_ai::{Effort, Provider};
use malakt_core::Store;
use malakt_words::say;

use crate::model::Known;
use crate::seat::Seat;
use crate::shared::{Setting, COORDINATOR, EFFORT, KEY};

pub fn coordinator_setting(provider: Provider) -> String {
    format!("ai.coordinator.{}", provider.as_str())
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
    provider != Provider::ChatGpt && !provider.is_agent()
}

pub fn fill(
    rows: &mut Vec<Setting>,
    store: &Store,
    seat: &Seat,
    keychain: Option<&dyn KeyStore>,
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
            _ => {}
        }
        kept.push(row);
    }
    *rows = kept;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_ai::keys::MemoryKeys;

    #[test]
    fn a_saved_key_is_shown_only_by_its_tail() {
        let keys = MemoryKeys::default();
        keys.set(Provider::Claude, "r5vbn8qkw2ze").unwrap();
        let state = key_state(&keys, Provider::Claude).unwrap();
        assert_eq!((state.shown.as_str(), state.removable), ("••••w2ze", true));
    }

    #[test]
    fn a_service_signed_in_or_run_as_an_agent_takes_no_key() {
        assert!(takes_a_key(Provider::Claude));
        assert!(takes_a_key(Provider::Local));
        assert!(!takes_a_key(Provider::ChatGpt));
    }
}
