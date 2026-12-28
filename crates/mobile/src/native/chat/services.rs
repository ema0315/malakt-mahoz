use super::{Result, Values};
use anyhow::{bail, ensure, Context};
use malakt_ai::provider::{self, Effort, Endpoint, Provider, Wire};
use malakt_ai::{local, reach, reply, speed};
use malakt_screens::native::{
    pcs::{self, Pc},
    services::{endpoint, options, CLAUDE, PC},
};
use malakt_words::{mark, say, tell};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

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
        say!(
            "スマホからサーバーに接続できませんでした。{why}。",
            why = reach::why(&e)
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
        .map_err(|_| say!("モデルの一覧を読めませんでした。もう一度開いてください").to_owned())
}

fn fetch(url: &str, headers: &[(&'static str, String)], open: bool) -> Result<Value> {
    let data = get(url, headers, open, reply::describe).map_err(anyhow::Error::msg)?;
    serde_json::from_str(&data).context(say!(
        "モデルの一覧を読めませんでした。もう一度開いてください"
    ))
}

fn opencode(p: Provider) -> Result<Vec<provider::CatalogModel>> {
    let url = p.catalog_url().context(say!("サービスを選んでください"))?;
    provider::parse_catalog(&fetch(url, &[], false)?).map_err(anyhow::Error::msg)
}

pub(super) fn plain(id: &str) -> bool {
    id == "local"
}

pub(in crate::native) const AGENT: &str = PC;
pub(in crate::native) const UNKNOWN_ADDRESS: &str = mark!("サーバーの URL を確認してください");

pub(in crate::native) fn address(id: &str, raw: &str) -> Option<url::Url> {
    let url = url::Url::parse(raw.trim()).ok()?;
    let safe = (url.scheme() == "https" || plain(id) && url.scheme() == "http")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && url.query().is_none();
    safe.then_some(url)
}

fn base(id: &str, raw: &str) -> Result<String> {
    let url = address(id, raw).context(tell(UNKNOWN_ADDRESS))?;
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

type Session<'a> = &'a dyn Fn(&mut dyn FnMut(local::Probe, local::Post));

fn local<T>(within: Duration, run: impl FnOnce(local::Probe, local::Post) -> T) -> T {
    let agent = crate::web();
    let end = Instant::now() + within;
    let left = || {
        let left = end.saturating_duration_since(Instant::now());
        (!left.is_zero())
            .then_some(left)
            .ok_or(say!("モデルの設定を時間内に読めませんでした。"))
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

pub(crate) fn local_models(url: &str, key: &str, within: Duration) -> Vec<provider::CatalogModel> {
    let models = local(within, |probe, post| {
        local::identify(probe, url, key)
            .and_then(|server| local::catalog(probe, post, &server, key))
    });
    models.unwrap_or_default()
}

fn computers(pcs: &[Pc]) -> Vec<Vec<String>> {
    let near = pcs.iter().map(|pc| {
        let all = pc.addresses.iter().filter(|ip| ip.is_ipv4());
        let (far, near): (Vec<_>, Vec<_>) = all.partition(|ip| malakt_link::tailnet(**ip));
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
    Ok(look(&computers(&pcs::saved(s)?), v, &|run| {
        local(DETAILS, run)
    }))
}

fn look(computers: &[Vec<String>], v: &Values, session: Session) -> Value {
    let url = v.get("endpoint").map(String::as_str).unwrap_or_default();
    let key = v.get("token").map(|s| s.trim()).unwrap_or_default();
    let (mut found, mut result) = (Vec::new(), Err(String::new()));
    let mut server = Err(String::new());
    session(&mut |probe, _| (found, server) = local::search(probe, computers, url, key));
    match server {
        Ok(server) => session(&mut |probe, post| {
            result = local::listing(probe, post, server.clone(), url, key);
        }),
        Err(why) => result = Err(why),
    }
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
        .context(say!("サービスを選んでください"))?
        .as_str();
    let p = Provider::parse(id);
    let key = v.get("token").map(|s| s.trim()).unwrap_or_default();
    let url = v
        .get("endpoint")
        .context(say!("サービスを選んでください"))?;
    if let Some(p) = p.filter(|p| *p != Provider::Local) {
        ensure!(
            url == &endpoint(p),
            say!("サービスの接続先が変わりました。サービスを選び直してください")
        );
    }
    let mut depths = BTreeMap::new();
    let rows = match p {
        Some(Provider::ChatGpt) => {
            ensure!(!key.is_empty(), say!("ChatGPT にサインインしてください"));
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
        _ => bail!(say!(
            "このサービスは PC で動きます。設定の「シェル」で PC を選んでください"
        )),
    };
    ensure!(
        !rows.is_empty(),
        say!("接続先に表示できるモデルがありません")
    );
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
    if p == Some(Provider::ChatGpt) {
        for choice in &mut choices {
            let knobs = choice["id"].as_str().map(speed::knobs);
            choice["controls"] = json!(knobs.unwrap_or_default());
        }
    }
    ensure!(
        choices.iter().any(|v| v["listed"] == true),
        say!("接続先に表示できるモデルがありません")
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

pub(super) fn destination(v: &Values, model: &str, effort: Effort) -> Result<Endpoint> {
    let id = v.get("provider").map(String::as_str).unwrap_or_default();
    let url = v["endpoint"].trim();
    let key = v["token"].trim();
    if url == PC {
        return Ok(Endpoint {
            wire: Wire::Cursor,
            url: url.to_owned(),
            headers: Vec::new(),
            fallbacks: false,
            prefix_ttl: None,
            plan: false,
            speed: Default::default(),
        });
    }
    let p = Provider::parse(id);
    if let Some(p) = p.filter(|p| *p != Provider::Local) {
        ensure!(
            url == endpoint(p),
            say!("サービスの接続先が変わりました。サービスを選び直してください")
        );
        if matches!(p, Provider::OpenCode | Provider::OpenCodeGo) {
            let target = provider::opencode_endpoint(
                &opencode(p)?,
                model,
                effort,
                key,
                &malakt_core::new_id(),
            )
            .map_err(anyhow::Error::msg)?;
            let address = url::Url::parse(&target.url)?;
            ensure!(
                address.origin() == url::Url::parse(url)?.origin(),
                say!("サービスのモデルの接続先を確認できません")
            );
            return Ok(target);
        }
        if p != Provider::ChatGpt {
            return provider::endpoint(p, model, key).map_err(anyhow::Error::msg);
        }
    }
    if !matches!(id, "custom" | "custom-claude" | "custom-gemini" | "local") {
        return given(url, key);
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
                say!("モデル名を確認してください")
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
    Ok(Endpoint {
        wire,
        url,
        headers,
        fallbacks: false,
        prefix_ttl: None,
        plan: false,
        speed: Default::default(),
    })
}

fn given(url: &str, key: &str) -> Result<Endpoint> {
    let plan = url == crate::account::RESPONSES_URL;
    ensure!(
        !plan || !key.is_empty(),
        say!("ChatGPT アカウントでサインインしてください")
    );
    let bearer = || vec![("authorization", format!("Bearer {key}"))];
    let (wire, headers) = match url {
        CLAUDE => (
            Wire::Messages,
            vec![
                ("anthropic-version", "2023-06-01".to_owned()),
                ("x-api-key", key.to_owned()),
            ],
        ),
        _ if plan => (Wire::Responses, bearer()),
        _ if key.is_empty() => (Wire::Chat, vec![]),
        _ => (Wire::Chat, bearer()),
    };
    Ok(Endpoint {
        wire,
        url: url.to_owned(),
        headers,
        fallbacks: false,
        prefix_ttl: None,
        plan,
        speed: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_screens::native::services::catalog;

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
        let to = |v: &Values| destination(v, "zq7e2t", Effort::Default);
        let plan = to(&v).unwrap();
        assert!(plan.plan);
        assert_eq!(plan.wire, Wire::Responses);
        v.insert("endpoint".into(), endpoint(Provider::OpenAi));
        assert!(list(&v, &|_, _| unreachable!()).is_err());
        assert!(to(&v).is_err());
        v.insert("provider".into(), Provider::OpenAi.as_str().into());
        let api = to(&v).unwrap();
        assert!(!api.plan);
        assert_eq!(api.wire, Wire::Responses);
        assert_eq!(api.headers, [("authorization", "Bearer cw6k38".to_owned())]);
    }

    #[test]
    fn a_model_name_that_leaves_its_path_is_refused() {
        let v = Values::from([
            ("provider".into(), "custom-gemini".into()),
            ("endpoint".into(), "https://t5ck83.example/v1".into()),
            ("token".into(), "c5zd2v".into()),
        ]);
        assert!(destination(&v, "../c7hx36", Effort::Default).is_err());
        let target = destination(&v, "j5br3x", Effort::Default).unwrap();
        assert_eq!(
            target.url,
            "https://t5ck83.example/v1/models/j5br3x:generateContent"
        );
        assert_eq!(target.headers, [("x-goog-api-key", "c5zd2v".to_owned())]);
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
        assert_eq!(row(agent.as_str())["url"], super::PC);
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

    #[test]
    fn the_search_asks_the_phone_and_every_address_of_each_registered_pc() {
        let pc = |addresses: &[&str]| Pc {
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
        let place = "http://127.0.0.1:9".to_owned();
        let session = |run: &mut dyn FnMut(local::Probe, local::Post)| {
            let time_left = std::sync::atomic::AtomicBool::new(true);
            let probe = |url: &str, _: &[(&str, String)]| {
                let answers = url.ends_with("/v1/models") && !url.contains("/api/");
                if answers && time_left.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    return Ok((200, json!({"data": [{"id": "q7xk2mvp"}]}).to_string()));
                }
                Err("w8dk3r".to_owned())
            };
            run(&probe, &|_, _, _| Err("w8dk3r".to_owned()));
        };
        let v = Values::from([("endpoint".into(), place.clone())]);
        let said = look(&[], &v, &session);
        assert_eq!(
            (&said["url"], &said["fault"]),
            (&json!(place), &Value::Null)
        );
        assert_eq!(said["away"], false);
    }

    #[test]
    fn a_service_that_does_not_tell_the_size_of_its_window_has_none() {
        let v = Values::from([("provider".into(), "claude".to_owned())]);
        assert_eq!(window(&v, "q7xk2mvp"), None);
    }
}
