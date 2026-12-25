use super::{Result, Values};
use anyhow::{bail, ensure, Context};
use malakt_ai::provider::{self, Access, Effort, Endpoint, Provider, Wire};
use malakt_ai::{local, reach, reply};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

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

const DETAILS: Duration = Duration::from_secs(5);

type Refusal = fn(u16, &str) -> String;

pub(super) fn get(
    url: &str,
    headers: &[(&'static str, String)],
    open: bool,
    refusal: Refusal,
) -> Result<String, String> {
    let mut request = crate::web()
        .get(url)
        .config()
        .https_only(!open)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(18)))
        .build();
    for (name, value) in headers {
        request = request.header(*name, value.as_str());
    }
    let mut response = request.call().map_err(|e| {
        format!(
            "スマホからサーバーに接続できませんでした。{}。",
            reach::why(&e)
        )
    })?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let body = response.body_mut().read_to_string().unwrap_or_default();
        let why = refusal(status, &body);
        return Err(malakt_ai::brief(&why).to_owned());
    }
    response
        .body_mut()
        .with_config()
        .limit(super::LIMIT)
        .read_to_string()
        .map_err(|_| "モデルの一覧を読めませんでした。もう一度開いてください".to_owned())
}

fn fetch(url: &str, headers: &[(&'static str, String)], open: bool) -> Result<Value> {
    let data = get(url, headers, open, reply::describe).map_err(anyhow::Error::msg)?;
    serde_json::from_str(&data).context("モデルの一覧を読めませんでした。もう一度開いてください")
}

fn opencode(p: Provider) -> Result<Vec<provider::CatalogModel>> {
    let url = p.catalog_url().context("サービスを選んでください")?;
    provider::parse_catalog(&fetch(url, &[], false)?).map_err(anyhow::Error::msg)
}

pub(super) fn plain(id: &str) -> bool {
    id == "local"
}

fn base(id: &str, raw: &str) -> Result<String> {
    let url = url::Url::parse(raw.trim()).context("サーバーの URL を確かめてください")?;
    ensure!(
        (url.scheme() == "https" || plain(id) && url.scheme() == "http")
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.query().is_none(),
        "サーバーの URL を確かめてください"
    );
    let mut base = provider::normalize_base(raw);
    if id == "local" && url.path().trim_matches('/').is_empty() {
        base.push_str("/v1");
    }
    Ok(base)
}

pub(super) fn window(v: &Values, model: &str) -> Option<u64> {
    let provider = v.get("provider").and_then(|id| Provider::parse(id))?;
    let models = match provider {
        Provider::OpenCode | Provider::OpenCodeGo => opencode(provider).ok()?,
        Provider::Local => local_models(v.get("endpoint")?, v.get("token")?.trim(), DETAILS),
        _ => return None,
    };
    let found = models.into_iter().find(|one| one.id == model);
    found.and_then(|one| one.context).map(u64::from)
}

fn local<T>(within: Duration, run: impl FnOnce(local::Probe, local::Post) -> T) -> T {
    let agent = crate::web();
    let end = Instant::now() + within;
    let left = || {
        let left = end.saturating_duration_since(Instant::now());
        (!left.is_zero())
            .then_some(left)
            .ok_or("モデルの設定を時間内に読めませんでした。")
    };
    let probe = |url: &str, headers: &[(&str, String)]| {
        let mut request = agent
            .get(url)
            .config()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(left()?))
            .build();
        for (name, value) in headers {
            request = request.header(*name, value.as_str());
        }
        let mut answer = request.call().map_err(|e| reach::unreached(url, &e))?;
        let text = answer
            .body_mut()
            .read_to_string()
            .map_err(reply::unreadable)?;
        Ok((answer.status().as_u16(), text))
    };
    let post = |url: &str, headers: &[(&'static str, String)], body: &Value| {
        let mut request = agent
            .post(url)
            .config()
            .max_redirects(0)
            .timeout_global(Some(left()?))
            .build();
        for (name, value) in headers {
            request = request.header(*name, value.as_str());
        }
        let mut answer = request
            .send_json(body)
            .map_err(|e| reach::unreached(url, &e))?;
        answer.body_mut().read_json().map_err(reply::unreadable)
    };
    run(&probe, &post)
}

fn local_models(url: &str, key: &str, within: Duration) -> Vec<provider::CatalogModel> {
    let models = local(within, |probe, post| {
        local::identify(probe, url, key)
            .and_then(|server| local::catalog(probe, post, &server, key))
    });
    models.unwrap_or_default()
}

fn computers(pcs: &[crate::pc::Pc]) -> Vec<Vec<String>> {
    let near = pcs.iter().map(|pc| {
        let all = pc.addresses.iter().filter(|ip| ip.is_ipv4());
        let (far, near): (Vec<_>, Vec<_>) = all.partition(|ip| crate::link::tailnet(**ip));
        far.into_iter()
            .chain(near)
            .map(ToString::to_string)
            .collect()
    });
    std::iter::once(vec![local::HERE.to_owned()])
        .chain(near)
        .collect()
}

pub(in crate::native) fn servers(s: &malakt_core::Store, v: &Values) -> Result<Value> {
    #[cfg(feature = "stage")]
    if let Some(found) = crate::stage::servers(v) {
        return Ok(found);
    }
    Ok(look(&computers(&crate::pc::saved(s)?), v, DETAILS))
}

fn look(computers: &[Vec<String>], v: &Values, within: Duration) -> Value {
    let url = v.get("endpoint").map(String::as_str).unwrap_or_default();
    let key = v.get("token").map(|s| s.trim()).unwrap_or_default();
    let (found, server) = local(within, |probe, _| local::search(probe, computers, url, key));
    let result = server.and_then(|server| {
        local(within, |probe, post| {
            local::listing(probe, post, server, url, key)
        })
    });
    let used = result.as_ref().ok().map(|(server, _)| server);
    json!({
        "servers": local::choices(&found, used), "url": used.map(|server| &server.base),
        "away": used.is_some_and(|server| !server.is_here()),
        "fault": result.as_ref().err().map(|why| malakt_ai::brief(why)),
    })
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
        ensure!(
            url == &endpoint(p),
            "サービスの接続先が変わりました。サービスを選び直してください"
        );
    }
    let mut depths = BTreeMap::new();
    let rows = match p {
        Some(Provider::ChatGpt) => {
            ensure!(!key.is_empty(), "ChatGPT にサインインしてください");
            crate::account::models(key, get_plan).map_err(anyhow::Error::msg)?
        }
        Some(p @ (Provider::OpenCode | Provider::OpenCodeGo)) => opencode(p)?
            .into_iter()
            .filter(|m| m.api.is_some())
            .map(|m| {
                depths.insert(m.id.clone(), m.efforts);
                (m.id, m.name)
            })
            .collect(),
        Some(Provider::Compat(c)) if !c.is_agent() => {
            let (target, headers) = c.models_request(key);
            c.parse_models(&fetch(&target, &headers, false)?)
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
            let data = fetch(&target, &headers, plain(id))?;
            if id == "custom-gemini" {
                provider::parse_gemini_models(&data)
            } else {
                provider::parse_models(&data)
            }
            .map_err(anyhow::Error::msg)?
        }
        _ => bail!("このサービスは PC で動きます。設定の「シェル」で PC を選んでください"),
    };
    ensure!(!rows.is_empty(), "接続先に表示できるモデルがありません");
    let mut choices = options(p, rows);
    if p == Some(Provider::Local) {
        let models = local_models(url, key, DETAILS).into_iter();
        let efforts: BTreeMap<_, _> = models.map(|one| (one.id, one.efforts)).collect();
        for row in &mut choices {
            let known = row["id"].as_str().and_then(|id| efforts.get(id));
            row["efforts"] = json!(known.cloned().unwrap_or_default());
        }
    } else {
        for choice in &mut choices {
            let depths = choice["id"].as_str().and_then(|id| depths.get(id));
            if let Some(depths) = depths {
                choice["efforts"] = json!(depths);
            }
        }
    }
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
    list(v, &|url, headers| {
        get(url, headers, false, reply::describe_plan)
    })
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
        ensure!(
            url == endpoint(p),
            "サービスの接続先が変わりました。サービスを選び直してください"
        );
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
            let parts = match row["content"].is_array() {
                true => row["content"].clone(),
                false => json!([part]),
            };
            contents.push(json!({"role":role,"parts":parts}));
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
    ensure!(!text.trim().is_empty(), super::NO_TEXT);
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
        let near = "http://127.0.0.1:18443";
        assert_eq!(base("local", near).unwrap(), format!("{near}/v1"));
        assert!(base("custom", near).is_err());
    }

    fn local_server(pause: Duration) -> String {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let place = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let mut lines = BufReader::new(&stream);
                let (mut first, mut line, mut size) = (String::new(), String::new(), 0);
                lines.read_line(&mut first).unwrap();
                while lines.read_line(&mut line).unwrap() > 2 {
                    let head = line.to_ascii_lowercase();
                    if let Some(length) = head.strip_prefix("content-length:") {
                        size = length.trim().parse().unwrap();
                    }
                    line.clear();
                }
                let mut asked = vec![0; size];
                lines.read_exact(&mut asked).unwrap();
                if first.contains("/api/show") {
                    std::thread::sleep(pause);
                }
                let thinks = String::from_utf8(asked).unwrap().contains("q7xk2mvp");
                let body = match first.split(' ').nth(1).unwrap() {
                    "/v1/models" => json!({"data": [{"id": "q7xk2mvp"}, {"id": "y9fz3wqd"}]}),
                    "/api/version" => json!({"version": "0.13.0"}),
                    "/api/tags" => json!({"models": [{"name": "q7xk2mvp"}, {"name": "y9fz3wqd"}]}),
                    "/api/show" if thinks => json!({"capabilities": ["completion", "thinking"],
                        "thinking": {"values": ["low", "high"]}}),
                    "/api/show" => json!({"capabilities": ["completion"]}),
                    _ => json!({}),
                };
                let body = body.to_string();
                let size = body.len();
                write!(
                    &stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{body}"
                )
                .unwrap();
            }
        });
        place
    }

    #[test]
    fn the_search_asks_the_phone_and_every_address_of_each_registered_pc() {
        let pc = |addresses: &[&str]| crate::pc::Pc {
            id: "q7xk2mvp".into(),
            name: "w8dk3r".into(),
            port: 9,
            addresses: addresses.iter().map(|ip| ip.parse().unwrap()).collect(),
            added: 0,
            agents: Vec::new(),
        };
        let pcs = [
            pc(&["192.0.2.7", "fd7a:115c:a1e0::7", "100.101.7.9"]),
            pc(&["fe80::1", "192.0.2.8"]),
            pc(&[]),
        ];
        let asked: [&[&str]; 4] = [
            &["127.0.0.1"],
            &["100.101.7.9", "192.0.2.7"],
            &["192.0.2.8"],
            &[],
        ];
        assert_eq!(computers(&pcs), asked);
    }

    #[test]
    fn a_search_that_took_all_its_time_still_lists_the_models_of_the_server() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let place = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut silent = Vec::new();
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let first = lines.next().unwrap_or_default();
                lines.find(String::is_empty);
                if first.contains(" /v1/models ") {
                    let body = json!({"data": [{"id": "q7xk2mvp"}]}).to_string();
                    let size = body.len();
                    write!(
                        &stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{body}"
                    )
                    .unwrap();
                } else {
                    silent.push(stream);
                }
            }
        });
        let v = Values::from([("endpoint".into(), place.clone())]);
        let said = look(&[], &v, Duration::from_millis(500));
        assert_eq!(
            (&said["url"], &said["fault"]),
            (&json!(place), &Value::Null)
        );
        assert_eq!(said["away"], false);
    }

    #[test]
    fn the_search_shows_the_server_of_the_address_that_was_typed() {
        let place = local_server(Duration::ZERO);
        let s = malakt_core::Store::open_in_memory().unwrap();
        let v = Values::from([("endpoint".into(), format!("{place}/v1"))]);
        let said = servers(&s, &v).unwrap();
        assert_eq!(said["url"], place);
        assert_eq!(said["fault"], Value::Null);
        let rows = said["servers"].as_array().unwrap();
        let used = rows.iter().find(|row| row["on"] == true).unwrap();
        assert_eq!(
            (&used["id"], &used["name"]),
            (&json!(place), &json!("Ollama"))
        );
    }

    #[test]
    fn slow_model_details_do_not_hold_back_the_list() {
        let place = local_server(Duration::from_secs(3));
        let start = Instant::now();
        local_models(&place, "", Duration::from_secs(2));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_local_server_lists_its_models_and_depths_over_http_and_a_closed_one_says_why() {
        let place = local_server(Duration::ZERO);
        let ask = |place: &str| {
            let v = Values::from([
                ("provider".into(), "local".into()),
                ("endpoint".into(), place.into()),
            ]);
            list(&v, &|_, _| unreachable!())
        };
        for place in [place.clone(), format!("{place}/v1")] {
            let said = ask(&place).unwrap();
            let row = |id: &str| {
                let rows = said["models"].as_array().unwrap();
                rows.iter().find(|row| row["id"] == id).unwrap().clone()
            };
            assert_eq!(row("q7xk2mvp")["efforts"], json!(["low", "high"]));
            assert_eq!(row("y9fz3wqd")["efforts"], json!([]));
        }
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let place = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        assert_eq!(
            ask(&place).unwrap_err().to_string(),
            "スマホからサーバーに接続できませんでした。送り先が接続を受け付けませんでした。"
        );
    }
}
