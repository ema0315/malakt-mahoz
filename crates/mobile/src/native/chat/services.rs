use super::{Result, Values};
use anyhow::{bail, ensure, Context};
use malakt_ai::provider::{self, Access, Effort, Endpoint, Provider, Wire};
use malakt_ai::reply;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

pub(super) const CLAUDE: &str = "https://api.anthropic.com/v1/messages";
const API: &str = "https://api.openai.com/v1/chat/completions";

fn endpoint(p: Provider) -> String {
    match p {
        Provider::ChatGpt => crate::account::RESPONSES_URL.to_owned(),
        Provider::OpenAi => API.to_owned(),
        Provider::Claude => CLAUDE.to_owned(),
        Provider::OpenCode | Provider::OpenCodeGo => p.catalog_url().unwrap_or_default().to_owned(),
        p if p.runs_cli() => super::agent::PC.to_owned(),
        Provider::Compat(c) => format!("{}/chat/completions", c.base),
        _ => String::new(),
    }
}

pub(in crate::native) fn listed(s: &malakt_core::Store) -> Result<Value> {
    Ok(catalog(&super::agent::added(s)?))
}

pub(crate) fn catalog(added: &[crate::pc::Agent]) -> Value {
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
            rows.push(json!({"id":p.as_str(),"name":p.label(),"short":p.short_label(),"badge":access.badge(),"group":access.group(),"kind":kind,
                "url":endpoint(p),"model":default,"models":options(Some(p),vec![]),"effort":p.supports_effort() || p.runs_cli()}));
        }
    }
    for agent in added {
        let access = Access::Acp;
        rows.push(json!({"id":agent.id,"name":agent.name,"short":agent.name,"badge":access.badge(),"group":access.group(),"kind":"agent",
            "url":super::agent::PC,"model":"default","models":[],"effort":true}));
    }
    for (id, name) in [
        ("custom", "OpenAI 互換"),
        ("custom-claude", "Claude 互換"),
        ("custom-gemini", "Gemini 互換"),
    ] {
        rows.push(json!({"id":id,"name":name,"short":name,"badge":Access::Api.badge(),"kind":"custom","group":Access::Api.group(),"url":"","model":"","models":[],"effort":id!="custom-gemini"}));
    }
    Value::Array(rows)
}

type List = Vec<(String, Option<String>)>;

fn options(provider: Option<Provider>, list: List) -> Vec<Value> {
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
            "おすすめ".to_string()
        } else {
            let family = id
                .chars()
                .take_while(char::is_ascii_alphabetic)
                .collect::<String>();
            if family.is_empty() {
                "その他".into()
            } else {
                family
            }
        };
        rows.push(json!({"id":id,"name":name,"group":group,"listed":names.contains_key(id)}));
    }
    rows
}

type Refusal = fn(u16, &str) -> String;

fn get(url: &str, headers: &[(&'static str, String)], refusal: Refusal) -> Result<String, String> {
    let mut request = ureq::get(url)
        .config()
        .https_only(true)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(18)))
        .build();
    for (name, value) in headers {
        request = request.header(*name, value.as_str());
    }
    let mut response = request
        .call()
        .map_err(|_| "モデル一覧を取得できません。ネットワークを確かめてください。".to_owned())?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let body = response.body_mut().read_to_string().unwrap_or_default();
        let why = refusal(status, &body);
        return Err(malakt_ai::brief(&why).to_owned());
    }
    response
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_string()
        .map_err(|_| "モデル一覧を読み取れません".to_owned())
}

fn fetch(url: &str, headers: &[(&'static str, String)]) -> Result<Value> {
    let data = get(url, headers, reply::describe).map_err(anyhow::Error::msg)?;
    serde_json::from_str(&data).context("モデル一覧を読み取れません")
}

fn opencode(p: Provider) -> Result<Vec<provider::CatalogModel>> {
    let url = p.catalog_url().context("サービスを選んでください")?;
    provider::parse_catalog(&fetch(url, &[])?).map_err(anyhow::Error::msg)
}

fn base(id: &str, raw: &str) -> Result<String> {
    let url = url::Url::parse(raw.trim()).context("サーバーの HTTPS URL を入力してください")?;
    ensure!(
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.query().is_none(),
        "認証情報を含まない HTTPS URL を入力してください"
    );
    let mut base = provider::normalize_base(raw);
    if id == "local" && url.path().trim_matches('/').is_empty() {
        base.push_str("/v1");
    }
    Ok(base)
}

fn list(v: &Values, get_plan: &crate::account::GetFn) -> Result<Value> {
    let id = v
        .get("provider")
        .context("サービスを選んでください")?
        .as_str();
    let p = Provider::parse(id);
    let key = v.get("token").map(|s| s.trim()).unwrap_or_default();
    let url = v.get("endpoint").context("サービスを選んでください")?;
    if let Some(p) = p.filter(|p| *p != Provider::Local) {
        ensure!(url == &endpoint(p), "サービスの接続先を確認してください");
    }
    let rows = match p {
        Some(Provider::ChatGpt) => {
            ensure!(!key.is_empty(), "ChatGPT にサインインしてください");
            crate::account::models(key, get_plan).map_err(anyhow::Error::msg)?
        }
        Some(p @ (Provider::OpenCode | Provider::OpenCodeGo)) => opencode(p)?
            .into_iter()
            .filter(|m| m.api.is_some())
            .map(|m| (m.id, m.name))
            .collect(),
        Some(Provider::Compat(c)) if !c.is_agent() => {
            let (target, headers) = c.models_request(key);
            c.parse_models(&fetch(&target, &headers)?)
                .map_err(anyhow::Error::msg)?
        }
        Some(Provider::Claude | Provider::OpenAi | Provider::Local) | None
            if matches!(
                id,
                "claude" | "openai" | "local" | "custom" | "custom-claude" | "custom-gemini"
            ) =>
        {
            let target = if id == "openai" {
                crate::account::MODELS_URL.to_owned()
            } else {
                format!("{}/models", base(id, url)?)
            };
            let mut headers = vec![];
            if matches!(id, "claude" | "custom-claude") {
                headers.push(("anthropic-version", "2023-06-01".to_string()));
            }
            if !key.is_empty() {
                headers.push(match id {
                    "claude" | "custom-claude" => ("x-api-key", key.to_string()),
                    "custom-gemini" => ("x-goog-api-key", key.to_string()),
                    _ => ("authorization", format!("Bearer {key}")),
                });
            }
            let data = fetch(&target, &headers)?;
            if id == "custom-gemini" {
                provider::parse_gemini_models(&data)
            } else {
                provider::parse_models(&data)
            }
            .map_err(anyhow::Error::msg)?
        }
        _ => bail!("ACP の接続を確認してください"),
    };
    ensure!(!rows.is_empty(), "接続先に表示できるモデルがありません");
    let choices = options(p, rows);
    ensure!(
        choices.iter().any(|v| v["listed"] == true),
        "接続先に表示できるモデルがありません"
    );
    Ok(json!({"models":choices}))
}

pub(in crate::native) fn models(v: &Values) -> Result<Value> {
    #[cfg(feature = "stage")]
    if let Some(models) = crate::stage::models(v) {
        return models;
    }
    list(v, &|url, headers| get(url, headers, reply::describe_plan))
}

pub(super) fn destination(v: &Values, payload: &Value) -> Result<Option<Endpoint>> {
    let id = v.get("provider").map(String::as_str).unwrap_or_default();
    let url = v["endpoint"].trim();
    let key = v["token"].trim();
    let model = payload["model"]
        .as_str()
        .context("モデルを選択してください")?;
    let p = Provider::parse(id);
    if let Some(p) = p.filter(|p| *p != Provider::Local) {
        ensure!(url == endpoint(p), "サービスの接続先を確認してください");
        if matches!(p, Provider::OpenCode | Provider::OpenCodeGo) {
            let level = payload["reasoning_effort"]
                .as_str()
                .and_then(Effort::parse)
                .unwrap_or(Effort::Default);
            let target = provider::opencode_endpoint(
                &opencode(p)?,
                model,
                level,
                key,
                &malakt_core::new_id(),
            )
            .map_err(anyhow::Error::msg)?;
            let address = url::Url::parse(&target.url)?;
            ensure!(
                address.origin() == url::Url::parse(url)?.origin(),
                "サービスのモデルの接続先を確認できません"
            );
            return Ok(Some(target));
        }
        if p != Provider::ChatGpt {
            return provider::endpoint(p, model, key)
                .map(Some)
                .map_err(anyhow::Error::msg);
        }
    }
    if !matches!(id, "custom" | "custom-claude" | "custom-gemini" | "local") {
        return Ok(None);
    }
    let base = base(id, url)?;
    let (wire, url, headers) = match id {
        "custom-claude" => (
            Wire::Messages,
            format!("{base}/messages"),
            vec![
                ("anthropic-version", "2023-06-01".to_owned()),
                ("x-api-key", key.to_owned()),
            ],
        ),
        "custom-gemini" => {
            let model = model.strip_prefix("models/").unwrap_or(model);
            ensure!(
                model
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c)),
                "モデル名を確認してください"
            );
            (
                Wire::Gemini,
                format!("{base}/models/{model}:generateContent"),
                vec![("x-goog-api-key", key.to_owned())],
            )
        }
        _ => (
            Wire::Chat,
            format!("{base}/chat/completions"),
            if key.is_empty() {
                vec![]
            } else {
                vec![("authorization", format!("Bearer {key}"))]
            },
        ),
    };
    Ok(Some(Endpoint {
        wire,
        url,
        headers,
        fallbacks: false,
        prefix_ttl: None,
        plan: false,
    }))
}

pub(super) fn gemini(payload: &Value) -> Value {
    let mut contents = vec![];
    let mut instructions = vec![];
    for row in payload["messages"].as_array().into_iter().flatten() {
        let part = json!({"text":row["content"]});
        if row["role"] == "system" {
            instructions.push(part);
        } else {
            let role = if row["role"] == "assistant" {
                "model"
            } else {
                "user"
            };
            contents.push(json!({"role":role,"parts":[part]}));
        }
    }
    let mut body = json!({"contents":contents});
    if !instructions.is_empty() {
        body["systemInstruction"] = json!({"parts":instructions});
    }
    body
}

pub(super) fn gemini_answer(reply: &Value) -> Result<String> {
    let text = reply["candidates"][0]["content"]["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| part["thought"] != true)
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    ensure!(!text.trim().is_empty(), "テキストの応答がありません");
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_uses_the_session_and_only_shows_visible_models_from_the_account() {
        let mut v = Values::from([
            ("provider".into(), Provider::ChatGpt.as_str().to_owned()),
            ("endpoint".into(), endpoint(Provider::ChatGpt)),
        ]);
        assert!(list(&v, &|_, _| unreachable!()).is_err());
        v.insert("token".into(), "cw6k38".into());
        let result = list(&v, &|url, headers| {
            assert_eq!(url, crate::account::MODELS_URL);
            assert_eq!(headers, &[("authorization", "Bearer cw6k38".to_owned())]);
            Ok(json!({"models":[
                {"slug":"zq7e2t","display_name":"g3pt2h","visibility":"list"},
                {"slug":"n8sk2x","visibility":"hidden"},
                {"slug":"zq7e2t","display_name":"g3pt2h","visibility":"list"}
            ]})
            .to_string())
        })
        .unwrap();
        assert_eq!(result["models"].as_array().unwrap().len(), 1);
        assert_eq!(result["models"][0]["id"], "zq7e2t");
        assert_eq!(result["models"][0]["name"], "g3pt2h");
        let input = json!({"model":"zq7e2t"});
        assert!(destination(&v, &input).unwrap().is_none());
        v.insert("endpoint".into(), endpoint(Provider::OpenAi));
        assert!(list(&v, &|_, _| unreachable!()).is_err());
        assert!(destination(&v, &input).is_err());
        v.insert("provider".into(), Provider::OpenAi.as_str().into());
        let api = destination(&v, &input).unwrap().unwrap();
        assert!(!api.plan);
        assert_eq!(api.wire, Wire::Responses);
        assert_eq!(api.headers, [("authorization", "Bearer cw6k38".to_owned())]);
    }

    #[test]
    fn custom_model_path_and_gemini_parts_are_kept_separate() {
        let v = Values::from([
            ("provider".into(), "custom-gemini".into()),
            ("endpoint".into(), "https://t5ck83.example/v1".into()),
            ("token".into(), "c5zd2v".into()),
        ]);
        assert!(destination(&v, &json!({"model":"../c7hx36"})).is_err());
        let payload = json!({"model":"j5br3x","messages":[
            {"role":"system","content":"kd87rm"},{"role":"assistant","content":"xw97q2"},{"role":"user","content":"w3z7g6"}]});
        let target = destination(&v, &payload).unwrap().unwrap();
        assert_eq!(
            target.url,
            "https://t5ck83.example/v1/models/j5br3x:generateContent"
        );
        assert_eq!(target.headers, [("x-goog-api-key", "c5zd2v".to_owned())]);
        let body = gemini(&payload);
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "kd87rm");
        assert_eq!(body["contents"][0]["role"], "model");
        assert_eq!(body["contents"][1]["parts"][0]["text"], "w3z7g6");
        let reply = json!({"candidates":[{"content":{"parts":[{"text":"q6mn8c","thought":true},{"text":"p9r7fs"}]}}]});
        assert_eq!(gemini_answer(&reply).unwrap(), "p9r7fs");
    }

    #[test]
    fn each_service_is_listed_with_its_address_and_kind_and_a_local_server_gets_its_api_path() {
        let rows = catalog(&[]);
        let row = |id: &str| {
            rows.as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == id)
                .unwrap()
                .clone()
        };
        assert_eq!(row(Provider::Claude.as_str())["url"], CLAUDE);
        assert_eq!(row(Provider::Local.as_str())["kind"], "local");
        let agent = Provider::ALL.into_iter().find(|p| p.runs_cli()).unwrap();
        assert_eq!(row(agent.as_str())["url"], super::super::agent::PC);
        let host = "https://q7xk2mvp.example";
        assert_eq!(base("local", host).unwrap(), format!("{host}/v1"));
        assert_eq!(base("custom", host).unwrap(), host);
        assert_eq!(
            base("local", &format!("{host}/k3vn8rtc")).unwrap(),
            format!("{host}/k3vn8rtc")
        );
    }
}
