use serde_json::Value;

fn label(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(40)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn amount(value: &Value) -> Option<f64> {
    value.as_f64().filter(|v| (0.0..=1e15).contains(v))
}

fn meter(value: &Value) -> Option<String> {
    let unit = label(&value["unit"]);
    let text = if let Some(left) = amount(&value["remaining"]) {
        format!("残り {left} {unit}")
    } else if let Some(used) = amount(&value["usedPercent"]) {
        let left = (100.0 - used).max(0.0);
        if left > 0.0 && left < 0.1 {
            "残り 0.1% 未満".to_owned()
        } else {
            format!("残り {left:.1}%")
        }
    } else if let Some(used) = amount(&value["used"]) {
        if let Some(limit) = amount(&value["limit"]) {
            format!("使用 {used} / {limit} {unit}")
        } else {
            format!("使用 {used} {unit}")
        }
    } else if value["status"] == "exceeded" {
        "上限に到達".into()
    } else {
        return None;
    };
    let name = label(&value["label"]);
    let reset = label(&value["resetsAt"]);
    let mut line = format!("{name} {text}").trim().to_string();
    if !reset.is_empty() {
        line.push_str(&format!("（更新 {reset}）"));
    }
    Some(line)
}

pub(super) fn quota(snapshot: &Value) -> String {
    let mut rows = Vec::new();
    for pool in snapshot["pools"].as_array().into_iter().flatten().take(8) {
        let name = label(&pool["label"]);
        let state = match pool["state"].as_str() {
            Some("exhausted") => "上限に到達",
            Some("unavailable") => "利用できません",
            _ => "",
        };
        let mut meters = pool["meters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(meter)
            .take(8)
            .collect::<Vec<_>>();
        if !state.is_empty() {
            meters.insert(0, state.to_owned());
        }
        if !meters.is_empty() {
            rows.push(format!("{name} {}", meters.join("　")).trim().to_owned());
        }
    }
    rows.join("\n")
}

pub(super) fn context(update: &Value) -> Option<String> {
    let used = update["used"].as_u64()?;
    let size = update["size"].as_u64().filter(|n| *n != 0)?;
    let mut text = format!("コンテキスト {used} / {size} トークン");
    let cost = &update["cost"];
    let unit = label(&cost["currency"]);
    if let Some(price) = amount(&cost["amount"]).filter(|_| !unit.is_empty()) {
        text.push_str(&format!("　費用 {price} {unit}"));
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_or_exceeded_limits_never_show_invented_capacity() {
        assert_eq!(
            quota(
                &json!({"pools":[{"label":"ks6dv2","meters":[{"limit":90},{"usedPercent":-2}]}]})
            ),
            ""
        );
        assert_eq!(
            quota(&json!({"pools":[{"label":"ks6dv2","meters":[{"usedPercent":114}]}]})),
            "ks6dv2 残り 0.0%"
        );
        assert_eq!(
            quota(&json!({"pools":[{"state":"unavailable","meters":[]}]})),
            "利用できません"
        );
        assert_eq!(context(&json!({"used":7,"size":0})), None);
    }

    #[test]
    fn the_share_that_is_left_is_shown_as_a_percentage() {
        assert_eq!(
            quota(&json!({"pools":[{"label":"q7xk2mvp","meters":[{"usedPercent":25}]}]})),
            "q7xk2mvp 残り 75.0%"
        );
    }
}
