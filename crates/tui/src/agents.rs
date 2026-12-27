use std::collections::HashMap;

use malakt_ai::agents_here;
use malakt_ai::shell::Shell;
use malakt_core::Store;
use malakt_term::Profile;

use crate::model::Known;
use crate::seat::Seat;

const AI_SHELL: &str = "ai.shell";
const ACP_SHELL: &str = "ai.acp_shell";

pub type Found = HashMap<Option<String>, Vec<String>>;

fn of_profile_id(id: &str, profiles: &[Profile]) -> Shell {
    match profiles.iter().find(|profile| profile.id == id) {
        Some(profile) => Shell::of_profile(profile),
        None => Shell::of_id(id),
    }
}

fn pick(id: Option<&str>, ai: Option<&str>, acp: Option<&str>, profiles: &[Profile]) -> Shell {
    let of = |id: &str| of_profile_id(id, profiles);
    match id.or(acp) {
        Some(id) => of(id),
        None => ai
            .map(of)
            .filter(|shell| !shell.is_wsl())
            .unwrap_or_else(Shell::standard),
    }
}

pub struct Shells {
    ai: Option<String>,
    acp: Option<String>,
    chosen: Vec<Option<String>>,
}

impl Shells {
    pub fn read(store: &Store) -> Self {
        let saved = |key| store.setting(key).ok().flatten();
        Self {
            ai: saved(AI_SHELL),
            acp: saved(ACP_SHELL),
            chosen: vec![None],
        }
    }

    pub fn of_services(store: &Store, known: &Known, now: &Seat) -> Self {
        let mut shells = Self::read(store);
        for provider in known.services() {
            let shell = now.shell_for(known.seats(), provider);
            if !shells.chosen.contains(&shell) {
                shells.chosen.push(shell);
            }
        }
        shells
    }

    pub fn shell(&self, id: Option<&str>) -> Shell {
        let profiles = malakt_term::profile::detect();
        pick(id, self.ai.as_deref(), self.acp.as_deref(), &profiles)
    }
}

pub fn find(shells: Shells) -> Found {
    let found = shells.chosen.iter().filter_map(|id| {
        let shell = shells.shell(id.as_deref());
        Some((id.clone(), agents_here::find(&shell)?))
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_starts_in_its_own_shell_then_the_setting_then_the_shell_of_the_bot_tab() {
        let wsl = |distro: &str| Shell::Wsl {
            distro: distro.into(),
        };
        let at = |id, ai, acp| pick(id, ai, acp, &[]);
        assert_eq!(at(Some("wsl:k3"), Some("cmd"), Some("cmd")), wsl("k3"));
        assert_eq!(at(None, Some("cmd"), Some("wsl:w5")), wsl("w5"));
        assert_eq!(at(None, Some("cmd"), None), Shell::Cmd);
        assert_eq!(at(None, Some("wsl:m8"), None), Shell::standard());
        assert_eq!(at(None, None, None), Shell::standard());
    }
}
