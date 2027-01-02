use super::pcs::{self, Agent};
use super::seat::usual_depths;
use anyhow::Result;
use malakt_ai::provider::{self, Access, Provider, RESPONSES_URL};
use malakt_words::say;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub type List = Vec<(String, Option<String>)>;

pub const PC: &str = "acp://pc";
// https://platform.claude.com/docs/en/api/messages/create
pub const CLAUDE: &str = "https://api.anthropic.com/v1/messages";

// https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create
pub const API: &str = "https://api.openai.com/v1/chat/completions";

pub fn endpoint(p: Provider) -> String {
    match p {
        Provider::ChatGpt => RESPONSES_URL.to_owned(),
        Provider::OpenAi => API.to_owned(),
        Provider::Claude => CLAUDE.to_owned(),
        Provider::OpenCode | Provider::OpenCodeGo => p.catalog_url().unwrap_or_default().to_owned(),
        p if p.runs_cli() => PC.to_owned(),
        Provider::Compat(c) => format!("{}/chat/completions", c.base),
        _ => String::new(),
    }
}

pub fn listed(s: &malakt_core::Store) -> Result<Value> {
    Ok(catalog(&pcs::added(s)?))
}

pub fn catalog(added: &[Agent]) -> Value {
    let mut rows = Vec::new();
    for access in Access::ALL {
        for p in Provider::ALL.into_iter().filter(|p| p.access() == access) {
            let kind = match p {
                Provider::ChatGpt => "plan",
                Provider::Local => "local",
                p if p.runs_cli() => "agent",
                _ => "api",
            };
            let default = if p.runs_cli() {
                "default"
            } else {
                p.default_model()
            };
            let offers = p.supports_effort() || p.runs_cli();
            rows.push(json!({"id":p.as_str(),"name":p.label(),"badge":access.badge(),"mark":access.icon(),"tint":access.tint(),"group":access.group(),"kind":kind,
                "url":endpoint(p),"model":default,"models":options(Some(p),vec![]),"effort":offers,"free":p.runs_cli(),"depths":usual_depths(offers && p != Provider::Local)}));
        }
    }
    for agent in added {
        let access = Access::Acp;
        rows.push(json!({"id":agent.id,"name":agent.name,"badge":access.badge(),"mark":access.icon(),"tint":access.tint(),"group":access.group(),"kind":"agent",
            "url":PC,"model":"default","models":[],"effort":true,"free":true,"depths":usual_depths(true)}));
    }
    for (id, name) in [
        ("custom", say!("OpenAI 互換")),
        ("custom-claude", say!("Claude 互換")),
        ("custom-gemini", say!("Gemini 互換")),
    ] {
        rows.push(json!({"id":id,"name":name,"badge":Access::Api.badge(),"mark":Access::Api.icon(),"tint":Access::Api.tint(),"kind":"custom","group":Access::Api.group(),"url":"","model":"","models":[],"effort":id!="custom-gemini","free":false,"depths":usual_depths(id!="custom-gemini")}));
    }
    let place = |row: &Value| {
        Access::ALL
            .iter()
            .position(|access| row["mark"] == access.icon())
    };
    rows.sort_by_key(place);
    Value::Array(rows)
}

pub fn options(provider: Option<Provider>, list: List) -> Vec<Value> {
    let names = list
        .into_iter()
        .filter(|(id, _)| {
            !id.trim().is_empty() && id.len() <= 256 && !id.contains(char::is_control)
        })
        .take(4096)
        .collect::<BTreeMap<_, _>>();
    let recommended = provider
        .map(|p| p.recommended(&names.keys().collect::<Vec<_>>()))
        .unwrap_or_default();
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    for id in recommended.iter().chain(names.keys()) {
        if !seen.insert(id) {
            continue;
        }
        let name = names
            .get(id)
            .and_then(|n| n.clone())
            .filter(|v| !v.is_empty() && v.len() <= 256 && !v.contains(char::is_control))
            .unwrap_or_else(|| provider::display_name(id));
        let group = if recommended.contains(id) {
            say!("おすすめ").to_string()
        } else {
            let family = id
                .chars()
                .take_while(char::is_ascii_alphabetic)
                .collect::<String>();
            if family.is_empty() {
                say!("その他").into()
            } else {
                family
            }
        };
        let mut row = json!({"id":id,"name":name,"group":group,"listed":names.contains_key(id)});
        if recommended.contains(id) {
            row["pick"] = json!(true);
        }
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_listed_up_to_the_longest_name() {
        let longest = "q7xk2mvp".repeat(32);
        let longer = format!("{longest}t");
        let list = vec![(longest.clone(), None), (longer, None)];
        let ids: Vec<Value> = options(None, list)
            .iter()
            .map(|row| row["id"].clone())
            .collect();
        assert_eq!(ids, [json!(longest)]);
    }
}
