use malakt_words::{mark, tell};

use crate::provider::{Access, Compat, Provider};

pub const UNSET: &str = mark!("未設定");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    Key,
    Agent,
    Address,
}

impl Needs {
    pub fn of(provider: Provider) -> Self {
        match provider {
            p if p.needs_key() => Self::Key,
            p if p.is_agent() && !p.is_custom() => Self::Agent,
            _ => Self::Address,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Signs<'a> {
    pub keyed: bool,
    pub addressed: bool,
    pub linked: bool,
    pub agents: Option<&'a [String]>,
}

pub fn is_set(id: &str, needs: Needs, signs: Signs) -> bool {
    match needs {
        Needs::Key => signs.keyed,
        Needs::Address => signs.addressed,
        Needs::Agent if signs.linked || id.starts_with(Compat::CUSTOM) => true,
        Needs::Agent => {
            let id = match id == Provider::Cursor.as_str() {
                true => "acp-cursor",
                false => id,
            };
            let here = |agents: &[String]| agents.iter().any(|agent| agent == id);
            signs.agents.is_none_or(here)
        }
    }
}

pub fn asks_setup(needs: Needs, set: bool) -> bool {
    !set && needs != Needs::Agent
}

pub fn by_access(services: &mut [Provider], found: &[String]) {
    services.sort_by_key(|service| {
        let access = Access::ALL.iter().position(|a| *a == service.access());
        let place = found.iter().position(|id| id == service.as_str());
        (access, place.unwrap_or(found.len()))
    });
}

pub fn shelve<T, G: PartialEq + From<&'static str>>(
    rows: impl IntoIterator<Item = T>,
    group: impl Fn(&T) -> G,
    set: impl Fn(&T) -> bool,
) -> Vec<(G, Vec<T>)> {
    let mut groups: Vec<(G, Vec<T>)> = Vec::new();
    let mut unset = Vec::new();
    for row in rows {
        if !set(&row) {
            unset.push(row);
            continue;
        }
        let name = group(&row);
        match groups.iter_mut().find(|(known, _)| *known == name) {
            Some((_, rows)) => rows.push(row),
            None => groups.push((name, vec![row])),
        }
    }
    if !unset.is_empty() {
        groups.push((tell(UNSET).into(), unset));
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: &str) -> Provider {
        let named = |p: &Provider| p.as_str() == id;
        Provider::ALL.into_iter().find(named).unwrap()
    }

    #[test]
    fn services_that_are_not_set_up_come_last_in_one_group() {
        let rows = [("a", 1), ("b", 2), ("a", 3), ("b", 4), ("c", 5)];
        let shelved = |set: fn(&(&str, i32)) -> bool| -> Vec<(&str, Vec<i32>)> {
            shelve(rows, |row| row.0, set)
                .into_iter()
                .map(|(name, rows)| (name, rows.into_iter().map(|row| row.1).collect()))
                .collect()
        };
        assert_eq!(
            shelved(|row| row.1 > 2),
            [
                ("a", vec![3]),
                ("b", vec![4]),
                ("c", vec![5]),
                (UNSET, vec![1, 2])
            ]
        );
        assert_eq!(shelved(|_| false), [(UNSET, vec![1, 2, 3, 4, 5])]);
        assert_eq!(
            shelved(|_| true),
            [("a", vec![1, 3]), ("b", vec![2, 4]), ("c", vec![5])]
        );
    }

    #[test]
    fn services_are_listed_by_plan_agent_api_and_local_with_the_found_ones_first() {
        let ids = ["claude", "acp-claude", "local", "acp-codex", "chatgpt"];
        let mut services = ids.map(provider);
        by_access(&mut services, &["acp-codex".to_owned()]);
        assert_eq!(
            services.map(|service| service.as_str().to_owned()),
            ["chatgpt", "acp-codex", "acp-claude", "claude", "local"]
        );
    }

    #[test]
    fn each_kind_of_service_is_set_up_by_what_it_needs() {
        let needs = |id: &str| Needs::of(provider(id));
        assert_eq!(needs("claude"), Needs::Key);
        assert_eq!(needs("chatgpt"), Needs::Key);
        assert_eq!(needs("cursor"), Needs::Key);
        assert_eq!(needs("acp-codex"), Needs::Agent);
        assert_eq!(needs("local"), Needs::Address);

        let keyed = |keyed| Signs {
            keyed,
            ..Signs::default()
        };
        assert!(is_set("claude", Needs::Key, keyed(true)));
        assert!(!is_set("claude", Needs::Key, keyed(false)));
        let addressed = |addressed| Signs {
            addressed,
            ..Signs::default()
        };
        assert!(is_set("local", Needs::Address, addressed(true)));
        assert!(!is_set("local", Needs::Address, addressed(false)));
    }

    #[test]
    fn only_a_missing_key_or_address_is_asked_for_before_a_service_is_chosen() {
        assert!(asks_setup(Needs::Key, false));
        assert!(asks_setup(Needs::Address, false));
        assert!(!asks_setup(Needs::Agent, false));
        assert!(!asks_setup(Needs::Key, true));
    }

    #[test]
    fn an_agent_is_set_up_while_it_is_found_or_nobody_has_looked() {
        let found = ["acp-codex".to_owned(), "acp-cursor".to_owned()];
        let set = |id: &str, agents: Option<&[String]>| {
            let signs = Signs {
                agents,
                ..Signs::default()
            };
            is_set(id, Needs::Agent, signs)
        };
        assert!(set("acp-codex", Some(&found)));
        assert!(set("cursor", Some(&found)));
        assert!(!set("acp-claude", Some(&found)));
        assert!(set("acp-claude", None));
        assert!(set("custom-3", Some(&[])));
        let linked = Signs {
            linked: true,
            agents: Some(&[]),
            ..Signs::default()
        };
        assert!(is_set("acp-claude", Needs::Agent, linked));
    }
}
