use crate::own;
use anyhow::{Context, Result};
use malakt_core::Store;
use malakt_words::say;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::IpAddr;

pub const SAVED: &str = "mobile.pcs";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pc {
    pub id: String,
    pub name: String,
    pub port: u16,
    pub addresses: Vec<IpAddr>,
    pub added: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<Agent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    pub id: String,
    pub name: String,
}

pub fn saved(s: &Store) -> Result<Vec<Pc>> {
    Ok(match s.setting(SAVED)? {
        Some(text) => serde_json::from_str(&text).context(say!("登録した PC を読めません"))?,
        None => Vec::new(),
    })
}

pub fn registered(s: &Store, id: &str) -> bool {
    saved(s).map_or(true, |pcs| pcs.iter().any(|pc| pc.id == id))
}

pub const SHELL: &str = "mobile.pc.shell";

pub const OFF: &str = "off";

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Shell {
    pub pc: String,
    pub shell: String,
    pub name: String,
}

pub fn picked(s: &Store, pcs: &[Pc]) -> Result<Option<Shell>> {
    let kept = s.setting(SHELL)?.unwrap_or_default();
    if kept == OFF {
        return Ok(Some(Shell::default()));
    }
    let kept: Option<Shell> = serde_json::from_str(&kept).ok();
    Ok(kept.filter(|kept| pcs.iter().any(|pc| pc.id == kept.pc)))
}

pub fn choice(s: &Store) -> Result<Shell> {
    let pcs = saved(s)?;
    if let Some(picked) = picked(s, &pcs)? {
        return Ok(picked);
    }
    let usual = pcs.iter().max_by_key(|pc| (own::reached(&pc.id), pc.added));
    Ok(Shell {
        pc: usual.map(|pc| pc.id.clone()).unwrap_or_default(),
        ..Shell::default()
    })
}

pub fn chosen(s: &Store) -> Result<Option<Value>> {
    let pcs = saved(s)?;
    if pcs.is_empty() {
        return Ok(None);
    }
    let picked = picked(s, &pcs)?;
    let text = match &picked {
        None => say!("自動").to_owned(),
        Some(shell) => match pcs.iter().find(|pc| pc.id == shell.pc) {
            None => say!("使わない").to_owned(),
            Some(pc) if shell.name.is_empty() => pc.name.clone(),
            Some(pc) => format!("{}　{}", pc.name, shell.name),
        },
    };
    let (pc, shell) = picked.map_or((Value::Null, Value::Null), |on| {
        (json!(on.pc), json!(on.shell))
    });
    Ok(Some(json!({"text": text, "pc": pc, "shell": shell})))
}

pub const GH: &str = "mobile.gh";

pub const PHONE: &str = "phone";

pub fn usual(pcs: &[Pc]) -> Option<&Pc> {
    pcs.iter().max_by_key(|pc| (own::reached(&pc.id), pc.added))
}

pub fn on(s: &Store) -> Result<Option<(Pc, String)>> {
    let on = choice(s)?;
    let found = saved(s)?.into_iter().find(|pc| pc.id == on.pc);
    Ok(found.map(|pc| (pc, on.shell)))
}

pub fn at(s: &Store) -> Result<String> {
    let on = choice(s)?;
    Ok(format!("{}/{}", on.pc, on.shell))
}

pub fn added(s: &Store) -> Result<Vec<Agent>> {
    Ok(on(s)?.map(|(pc, _)| pc.agents).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shell_turned_off_stays_off_with_a_pc_registered() {
        let mut s = Store::open_in_memory().unwrap();
        let pc = serde_json::json!([{"id":"k3vn8rtc","name":"p7a2b4","port":1,"addresses":[],"added":1}]);
        s.set_setting(SAVED, Some(&pc.to_string())).unwrap();
        assert_eq!(choice(&s).unwrap().pc, "k3vn8rtc");
        s.set_setting(SHELL, Some(OFF)).unwrap();
        assert_eq!(choice(&s).unwrap(), Shell::default());
    }
}
