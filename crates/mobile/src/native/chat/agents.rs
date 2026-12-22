use super::{option, Store, Values};
use crate::native::{invalid, Form};
use malakt_core::Result;
use serde_json::Value;

const PROFILE: &str = "profile";
const FIELD: &str = "acpAgent";

fn key(scope: &str, id: &str) -> String {
    format!("mobile.acp.{scope}.{id}")
}

fn saved(s: &Store, scope: &str, id: &str) -> Result<String> {
    Ok(s.setting(&key(scope, id))?.unwrap_or_default())
}

fn installed(s: &Store) -> Vec<Value> {
    let Ok(list) = crate::programs::manage(s, "list", "", "") else {
        return vec![];
    };
    list["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let name = row["id"].as_str()?;
            let hash = row["hash"].as_str()?;
            Some(option(&format!("{}{name}/{hash}", super::acp::LOCAL), name))
        })
        .collect()
}

pub(super) fn choices(s: &Store, scope: &str, id: Option<&str>) -> Result<(String, Vec<Value>)> {
    let selected = match id {
        Some(id) => saved(s, scope, id)?,
        None => String::new(),
    };
    let mut programs = installed(s);
    if programs.is_empty() && selected.is_empty() {
        return Ok((selected, vec![]));
    }
    let mut options = if scope == "bot" {
        vec![option("", "プロファイルの設定")]
    } else {
        vec![
            option("", "bot の設定"),
            option(PROFILE, "プロファイルの設定"),
        ]
    };
    options.append(&mut programs);
    if !options.iter().any(|o| o["id"] == selected) {
        options.push(option(&selected, "削除または変更済み・再選択してください"));
    }
    Ok((selected, options))
}

pub(in crate::native) fn field(
    s: &Store,
    f: &mut Form,
    scope: &str,
    id: Option<&str>,
) -> Result<()> {
    let (selected, options) = choices(s, scope, id)?;
    if !options.is_empty() {
        f.choice(FIELD, "端末内 ACP の起動先", selected, options);
    }
    Ok(())
}

pub(in crate::native) fn save(s: &mut Store, scope: &str, id: &str, v: &Values) -> Result<()> {
    let Some(selected) = v.get(FIELD) else {
        return Ok(());
    };
    if *selected == saved(s, scope, id)? {
        return Ok(());
    }
    if !selected.is_empty()
        && selected != PROFILE
        && !installed(s).iter().any(|o| o["id"] == *selected)
    {
        return Err(invalid("端末のエージェントを選び直してください"));
    }
    s.set_setting(
        &key(scope, id),
        (!selected.is_empty()).then_some(selected.as_str()),
    )
}

pub(super) fn route(s: &Store, bot: &str, v: &mut Values) -> Result<bool> {
    let Some(endpoint) = v
        .get("endpoint")
        .filter(|x| x.starts_with(super::acp::LOCAL))
    else {
        return Ok(false);
    };
    let bot_agent = saved(s, "bot", bot)?;
    let selected = v.get(FIELD).filter(|x| !x.is_empty()).unwrap_or(&bot_agent);
    if selected.is_empty() || selected == PROFILE {
        return Ok(!bot_agent.is_empty());
    }
    if !selected.starts_with(super::acp::LOCAL) {
        return Err(invalid("端末のエージェントを選び直してください"));
    }
    let override_bot = *selected != bot_agent;
    if selected != endpoint {
        v.insert("endpoint".into(), selected.clone());
        if v.get("profileModel")
            .is_none_or(|model| Some(model) == v.get("model"))
        {
            v.insert("model".into(), "default".into());
        }
    }
    Ok(override_bot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_agents_cannot_redirect_connections_with_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("cn5dk9")).unwrap();
        let bot = "r8ca4k";
        s.set_setting(&key("bot", bot), Some("acp://local/7tkn5j/ax87hy"))
            .unwrap();
        for scheme in ["https", "wss"] {
            let mut values = Values::from([
                (
                    "endpoint".into(),
                    format!("{scheme}://km8hu5.example/h4x38q"),
                ),
                ("token".into(), "u4rx6z".into()),
                (FIELD.into(), "acp://local/35ynmw/7kr4hu".into()),
            ]);
            let initial = values.clone();
            assert!(!route(&s, bot, &mut values).unwrap());
            assert_eq!(values, initial);
            values.insert(FIELD.into(), initial["endpoint"].clone());
            values.insert("endpoint".into(), initial[FIELD].clone());
            assert!(route(&s, bot, &mut values).is_err());
            assert!(save(&mut s, "bot", bot, &values).is_err());
        }
    }

    #[test]
    fn a_bot_keeps_its_own_agent_until_another_one_is_picked() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("q7xk2mvp")).unwrap();
        let bot = "k3vn8rtc";
        let own = "acp://local/h3nd8wzr/y9fz3wqd";
        let other = "acp://local/p2wd7ksn/z3r8wq";
        s.set_setting(&key("bot", bot), Some(own)).unwrap();
        let routed = |selected: &str, model: &str| {
            let mut v = Values::from([
                ("endpoint".into(), own.to_owned()),
                (FIELD.into(), selected.to_owned()),
                ("model".into(), model.to_owned()),
                ("profileModel".into(), "k4pz".to_owned()),
            ]);
            let pinned = route(&s, bot, &mut v).unwrap();
            (pinned, v["endpoint"].clone(), v["model"].clone())
        };
        assert_eq!(routed(PROFILE, "k4pz"), (true, own.into(), "k4pz".into()));
        assert_eq!(routed(own, "k4pz"), (false, own.into(), "k4pz".into()));
        assert_eq!(
            routed(other, "k4pz"),
            (true, other.into(), "default".into())
        );
        assert_eq!(
            routed(other, "z3r8wq"),
            (true, other.into(), "z3r8wq".into())
        );
    }
}
