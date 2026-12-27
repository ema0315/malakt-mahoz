use std::collections::{BTreeMap, BTreeSet};

use base64::prelude::{Engine as _, BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    #[serde(default)]
    pub expires: Option<i64>,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub http: bool,
    #[serde(default)]
    pub same: String,
}

impl std::fmt::Debug for Cookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cookie")
            .field("domain", &self.domain)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub domain: String,
    pub path: String,
    pub name: String,
    pub print: String,
    pub session: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Base {
    pub marks: Vec<Mark>,
    pub phone: u64,
    pub pc: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub set: Vec<Cookie>,
    pub delete: Vec<Cookie>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.set.is_empty() && self.delete.is_empty()
    }

    fn toward(&mut self, from: Option<&Cookie>, to: Option<&Cookie>) {
        match (from, to) {
            (from, Some(to)) if from.map(print) != Some(print(to)) => self.set.push(to.clone()),
            (Some(from), None) => self.delete.push(from.clone()),
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub phone: Change,
    pub pc: Change,
    pub base: Base,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Place {
    pub domain: String,
    pub path: String,
}

pub fn places(base: &Base, cookies: &[Cookie]) -> Vec<Place> {
    let marked = base.marks.iter().map(|m| (&m.domain, &m.path));
    let held = cookies.iter().map(|c| (&c.domain, &c.path));
    marked
        .chain(held)
        .map(|(domain, path)| Place {
            domain: domain.clone(),
            path: path.clone(),
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

type Key = (String, String, String);

fn print(cookie: &Cookie) -> String {
    let mut hash = Sha256::new();
    hash.update(cookie.value.as_bytes());
    hash.update([0]);
    hash.update(cookie.expires.unwrap_or(-1).to_le_bytes());
    BASE64_STANDARD.encode(hash.finalize())
}

fn keyed(cookies: &[Cookie], now: i64) -> BTreeMap<Key, &Cookie> {
    cookies
        .iter()
        .filter(|c| c.expires.is_none_or(|at| at > now))
        .map(|c| ((c.domain.clone(), c.path.clone(), c.name.clone()), c))
        .collect()
}

pub fn merge(
    base: &Base,
    (phone, phone_run): (&[Cookie], u64),
    (pc, pc_run): (&[Cookie], u64),
    now: i64,
) -> Plan {
    let marks: BTreeMap<Key, &Mark> = base
        .marks
        .iter()
        .map(|m| ((m.domain.clone(), m.path.clone(), m.name.clone()), m))
        .collect();
    let (here, there) = (keyed(phone, now), keyed(pc, now));
    let keys: BTreeSet<&Key> = here.keys().chain(there.keys()).collect();
    let mut plan = Plan {
        base: Base {
            marks: Vec::new(),
            phone: phone_run,
            pc: pc_run,
        },
        ..Plan::default()
    };
    for key in keys {
        let (p, c) = (here.get(key).copied(), there.get(key).copied());
        let mark = marks.get(key).copied().filter(|m| {
            let restarted =
                p.is_none() && base.phone != phone_run || c.is_none() && base.pc != pc_run;
            !(m.session && restarted)
        });
        let was = mark.map(|m| m.print.clone());
        let keep = if p.map(print) == was {
            c
        } else if c.map(print) == was {
            p
        } else {
            match (p, c) {
                (Some(p), Some(c)) if p.expires > c.expires => Some(p),
                (p, c) => c.or(p),
            }
        };
        plan.phone.toward(p, keep);
        plan.pc.toward(c, keep);
        if let Some(kept) = keep {
            plan.base.marks.push(Mark {
                domain: key.0.clone(),
                path: key.1.clone(),
                name: key.2.clone(),
                print: print(kept),
                session: kept.expires.is_none(),
            });
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1000;

    fn cookie(value: &str, expires: Option<i64>) -> Cookie {
        Cookie {
            name: "q7xk".into(),
            value: value.into(),
            domain: "q7xk2mvp.example".into(),
            path: "/".into(),
            expires,
            ..Cookie::default()
        }
    }

    fn synced(cookie: &Cookie) -> Base {
        let one = std::slice::from_ref(cookie);
        merge(&Base::default(), (one, 1), (one, 1), NOW).base
    }

    #[test]
    fn places_to_read_cover_the_synced_and_the_new_cookies() {
        let old = cookie("k3f9", None);
        let new = Cookie {
            domain: ".z8m2.example".into(),
            ..old.clone()
        };
        let found = places(&synced(&old), &[old.clone(), new]);
        let domains: Vec<&str> = found.iter().map(|p| p.domain.as_str()).collect();
        assert_eq!(domains, [".z8m2.example", "q7xk2mvp.example"]);
    }

    #[test]
    fn a_login_of_one_side_reaches_the_other() {
        let new = [cookie("k3f9", Some(5000))];
        let from_pc = merge(&Base::default(), (&[], 1), (&new, 1), NOW);
        assert_eq!(from_pc.phone.set, new);
        assert!(from_pc.pc.is_empty());
        let from_phone = merge(&Base::default(), (&new, 1), (&[], 1), NOW);
        assert_eq!(from_phone.pc.set, new);
        assert!(from_phone.phone.is_empty());
    }

    #[test]
    fn an_old_value_never_overwrites_a_new_login() {
        let old = cookie("k3f9", Some(9000));
        let new = [cookie("z8m2", Some(5000))];
        let plan = merge(
            &synced(&old),
            (std::slice::from_ref(&old), 1),
            (&new, 1),
            NOW,
        );
        assert_eq!(plan.phone.set, new);
        assert!(plan.pc.is_empty());
    }

    #[test]
    fn a_logout_reaches_the_other() {
        let old = cookie("k3f9", None);
        let plan = merge(
            &synced(&old),
            (&[], 1),
            (std::slice::from_ref(&old), 1),
            NOW,
        );
        assert_eq!(plan.pc.delete, [old]);
        assert!(plan.base.marks.is_empty());
    }

    #[test]
    fn a_session_cookie_lost_by_a_restart_comes_back() {
        let old = cookie("k3f9", None);
        let plan = merge(
            &synced(&old),
            (&[], 2),
            (std::slice::from_ref(&old), 1),
            NOW,
        );
        assert_eq!(plan.phone.set, [old]);
        assert!(plan.pc.is_empty());
    }

    #[test]
    fn a_cookie_expiring_now_is_gone() {
        let at = [cookie("k3f9", Some(NOW))];
        let after = [cookie("k3f9", Some(NOW + 1))];
        assert!(merge(&Base::default(), (&at, 1), (&[], 1), NOW)
            .pc
            .is_empty());
        assert_eq!(
            merge(&Base::default(), (&after, 1), (&[], 1), NOW).pc.set,
            after
        );
    }

    #[test]
    fn when_both_changed_the_later_expiry_wins() {
        let base = synced(&cookie("k3f9", Some(2000)));
        let long = [cookie("z8m2", Some(9000))];
        let short = [cookie("p4w1", Some(8000))];
        let plan = merge(&base, (&long, 1), (&short, 1), NOW);
        assert_eq!(plan.pc.set, long);
        assert!(plan.phone.is_empty());
    }
}
