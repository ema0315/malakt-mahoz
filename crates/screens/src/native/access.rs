use super::{invalid, optional, Result, Store, Value, Values};
use malakt_core::{
    access::{self, AccessKey, Expiry, HoursMode, IssuedKey, KeyPatch, NEW_KEY_NAME, WEEKDAYS},
    lock, view, Id,
};
use malakt_words::{say, tell};
use serde_json::json;

const MODES: [(&str, HoursMode); 4] = [
    ("always", HoursMode::Always),
    ("everyday", HoursMode::Everyday),
    ("weekdays", HoursMode::Weekdays),
    ("per_day", HoursMode::PerDay),
];

const PRESETS: [(&str, Expiry); 5] = [
    ("hour", Expiry::Hour),
    ("today", Expiry::Today),
    ("week", Expiry::Week),
    ("month", Expiry::Month),
    ("quarter", Expiry::Quarter),
];

pub fn run(s: &mut Store, command: &str, id: &str, v: &Values) -> Result<Value> {
    lock::write_while_unlocked(s, |s| {
        let (made, secret) = change(s, command, id, v)?;
        let mut shown = listed(s)?;
        shown["made"] = json!(made);
        shown["secret"] = json!(secret);
        Ok(shown)
    })
}

pub fn listed(s: &Store) -> Result<Value> {
    let pair = |id: &str, name: &str| json!({"id":id,"name":name});
    let modes: Vec<Value> = MODES.map(|(id, mode)| pair(id, mode.label())).into();
    let mut presets = vec![pair("", say!("期限なし"; "access"))];
    presets.extend(PRESETS.map(|(id, preset)| pair(id, preset.label())));
    let rows = |keys: Vec<AccessKey>, rule: bool| -> Vec<Value> {
        keys.iter().map(|key| row(key, rule)).collect()
    };
    Ok(json!({
        "modes":modes,"presets":presets,"weekdays":WEEKDAYS.map(tell),
        "keys":rows(s.access_keys()?, false),"rules":rows(s.keyless_rules()?, true)
    }))
}

fn change(s: &mut Store, command: &str, id: &str, v: &Values) -> Result<(Id, Option<String>)> {
    let value = v.get("value").map_or("", String::as_str);
    let number = |key: &str| v.get(key).and_then(|text| text.parse::<u32>().ok());
    let day = number("day").and_then(|day| u8::try_from(day).ok());
    let issued = |made: IssuedKey| (made.key.id, Some(made.secret));
    let windows = |s: &Store| s.access_key(id).map(|key| key.windows);
    let mut patch = KeyPatch::default();
    match command {
        "list" => return Ok(Default::default()),
        "issue" => {
            return Ok(issued(s.issue_access_key(
                malakt_words::tell(NEW_KEY_NAME),
                false,
                false,
            )?))
        }
        "rotate" => return Ok(issued(s.rotate_access_key(id)?)),
        "revoke" => {
            s.revoke_access_key(id)?;
            return Ok(Default::default());
        }
        "add_rule" => return Ok((s.add_keyless_rule(false)?.id, None)),
        "remove_rule" => {
            s.remove_keyless_rule(id)?;
            return Ok(Default::default());
        }
        "name" => patch.name = Some(value.to_owned()),
        "read_only" => patch.read_only = Some(value == "true"),
        "while_locked" => patch.while_locked = Some(value == "true"),
        "starts" => patch.starts = Some(optional(value)),
        "expires" => patch.expires = Some(optional(value)),
        "expires_in" => {
            let preset = PRESETS.into_iter().find(|(id, _)| *id == value);
            patch.expires = Some(preset.map(|(_, preset)| preset.until(access::now_local())));
        }
        "hours" => {
            let (_, mode) = MODES
                .into_iter()
                .find(|(id, _)| *id == value)
                .ok_or_else(|| invalid(say!("利用時間を選んでください")))?;
            patch.windows = Some(mode.apply(&windows(s)?));
        }
        "day" => {
            patch.windows = Some(access::day_toggled(&windows(s)?, day.unwrap_or_default()));
        }
        "from" | "to" => {
            let slot = number("slot").unwrap_or_default() as usize;
            let minutes = number("value").ok_or_else(|| invalid(say!("時刻を選んでください")))?;
            let next = access::retimed(&windows(s)?, day, slot, command == "from", minutes);
            patch.windows = Some(next);
        }
        _ => return Err(invalid(say!("操作を選んでください"))),
    }
    s.update_access_key(id, &patch)?;
    Ok(Default::default())
}

fn row(key: &AccessKey, rule: bool) -> Value {
    let (when, used) = (key.when_label(), key.used_label());
    let ability = [key.ability_label(), key.lock_label()].join(say!("・"));
    let (title, facts) = if rule {
        (when, vec![ability])
    } else {
        let kept = [key.masked(), used.clone()].join(say!("・"));
        (
            key.name.clone(),
            vec![[ability, when].join(say!("・")), kept],
        )
    };
    let denied = key.usable_at(access::now_local()).err();
    let moment = |text: &Option<String>| text.as_deref().map(access::moment_label);
    let mode = HoursMode::of(&key.windows);
    let days = access::day_hours(&key.windows).map(|hours| {
        let range = |(from, to): (u32, u32)| {
            json!({"from":from,"to":to,"froms":access::time_choices(from, true),"tos":access::time_choices(to, false)})
        };
        hours.into_iter().map(range).collect::<Vec<_>>()
    });
    json!({
        "id":key.id,"name":key.name,"title":title,"facts":facts,"masked":key.masked(),
        "issued":say!("発行 {date}・{used}", date = view::format_datetime(key.created_at), used),
        "read_only":key.read_only,"while_locked":key.while_locked,
        "usable":denied.is_none(),"state":denied.map_or(say!("有効"; "key"), |d| d.short()),
        "starts":key.starts,"startsText":moment(&key.starts),
        "expires":key.expires,"expiresText":moment(&key.expires),
        "hours":MODES.iter().find(|(_, m)| *m == mode).map(|(id, _)| id),"days":days
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&str, &str)]) -> Values {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn ask(s: &mut Store, command: &str, id: &str, pairs: &[(&str, &str)]) -> Value {
        let done = run(s, command, id, &values(pairs)).unwrap();
        let find = |list: &str| {
            done[list]
                .as_array()
                .unwrap()
                .iter()
                .find(|k| k["id"] == id)
                .cloned()
        };
        find("keys").or_else(|| find("rules")).unwrap_or(done)
    }

    #[test]
    fn a_key_is_issued_named_limited_rotated_and_revoked() {
        let mut s = Store::open_in_memory().unwrap();
        let made = run(&mut s, "issue", "", &Values::new()).unwrap();
        let id = made["made"].as_str().unwrap().to_owned();
        assert!(made["secret"]
            .as_str()
            .unwrap()
            .starts_with(access::SECRET_PREFIX));
        assert_eq!(made["keys"][0]["title"], NEW_KEY_NAME);
        let id = id.as_str();
        assert_eq!(
            ask(&mut s, "name", id, &[("value", "w4kz8n")])["title"],
            "w4kz8n"
        );
        let key = ask(&mut s, "read_only", id, &[("value", "true")]);
        assert_eq!(key["facts"][0], "読み取りのみ・ロック中アクセス不可・常時");
        let key = ask(&mut s, "while_locked", id, &[("value", "true")]);
        assert_eq!(key["facts"][0], "読み取りのみ・ロック中アクセス許可・常時");
        assert_eq!(
            (&key["usable"], &key["state"]),
            (&json!(true), &json!("有効"))
        );
        let key = ask(&mut s, "starts", id, &[("value", "2099-04-02 09:30")]);
        assert_eq!(key["startsText"], "2099/04/02 09:30");
        assert_eq!(
            (&key["usable"], &key["state"]),
            (&json!(false), &json!("開始前"))
        );
        assert_eq!(ask(&mut s, "starts", id, &[])["starts"], Value::Null);
        let key = ask(&mut s, "expires", id, &[("value", "2001-04-02")]);
        assert_eq!(
            (&key["expiresText"], &key["state"]),
            (&json!("2001/04/02"), &json!("期限切れ"))
        );
        let key = ask(&mut s, "expires_in", id, &[("value", "week")]);
        assert_eq!(
            (key["expires"].is_string(), &key["state"]),
            (true, &json!("有効"))
        );
        assert_eq!(ask(&mut s, "expires_in", id, &[])["expires"], Value::Null);
        let masked = key["masked"].clone();
        let turned = run(&mut s, "rotate", id, &Values::new()).unwrap();
        assert_ne!(turned["keys"][0]["masked"], masked);
        assert!(turned["secret"].is_string());
        let left = run(&mut s, "revoke", id, &Values::new()).unwrap();
        assert_eq!(left["keys"], json!([]));
    }

    #[test]
    fn the_hours_of_a_rule_follow_the_chosen_days_and_times() {
        let mut s = Store::open_in_memory().unwrap();
        let before = run(&mut s, "list", "", &Values::new()).unwrap();
        let made = run(&mut s, "add_rule", "", &Values::new()).unwrap();
        let id = made["made"].as_str().unwrap().to_owned();
        let id = id.as_str();
        assert_eq!(made["rules"][0]["title"], "常時");
        assert_eq!(
            made["rules"][0]["facts"],
            json!(["読み書き・ロック中アクセス不可"])
        );
        let rule = ask(&mut s, "hours", id, &[("value", "weekdays")]);
        assert_eq!(
            (&rule["hours"], &rule["title"]),
            (&json!("weekdays"), &json!("平日 9:00〜18:00"))
        );
        let rule = ask(&mut s, "from", id, &[("value", "480")]);
        assert_eq!(rule["title"], "平日 8:00〜18:00");
        let rule = ask(&mut s, "day", id, &[("day", "5")]);
        assert_eq!(
            (&rule["hours"], &rule["days"][5][0]["to"]),
            (&json!("per_day"), &json!(1080))
        );
        let rule = ask(
            &mut s,
            "to",
            id,
            &[("day", "5"), ("slot", "0"), ("value", "720")],
        );
        assert_eq!(rule["title"], "平日 8:00〜18:00・土 8:00〜12:00");
        assert_eq!(rule["days"][6], json!([]));
        let rule = ask(&mut s, "hours", id, &[("value", "always")]);
        assert_eq!(
            (&rule["hours"], &rule["title"]),
            (&json!("always"), &json!("常時"))
        );
        let left = run(&mut s, "remove_rule", id, &Values::new()).unwrap();
        assert_eq!(left["rules"], before["rules"]);
    }
}
