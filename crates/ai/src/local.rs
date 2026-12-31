use malakt_words::say;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::provider::{CatalogModel, Effort, Endpoint, Wire};
use crate::reply::error_message;

pub type Probe<'a> = &'a (dyn Fn(&str, &[(&str, String)]) -> Result<(u16, String), String> + Sync);
pub type Post<'a> =
    &'a (dyn Fn(&str, &[(&'static str, String)], &Value) -> Result<Value, String> + Sync);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Ollama,
    LmStudio,
    LlamaCpp,
    Vllm,
    LocalAi,
    Jan,
    KoboldCpp,
    TextGen,
    Gpt4All,
    Other,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Ollama => "Ollama",
            Kind::LmStudio => "LM Studio",
            Kind::LlamaCpp => "llama.cpp",
            Kind::Vllm => "vLLM",
            Kind::LocalAi => "LocalAI",
            Kind::Jan => "Jan",
            Kind::KoboldCpp => "KoboldCpp",
            Kind::TextGen => "text-generation-webui",
            Kind::Gpt4All => "GPT4All",
            Kind::Other => say!("OpenAI 互換"),
        }
    }
}

pub const CANDIDATES: [(u16, Kind); 9] = [
    (11434, Kind::Ollama),
    (1234, Kind::LmStudio),
    (8080, Kind::LlamaCpp),
    (9931, Kind::LlamaCpp),
    (8000, Kind::Vllm),
    (1337, Kind::Jan),
    (5001, Kind::KoboldCpp),
    (5000, Kind::TextGen),
    (4891, Kind::Gpt4All),
];

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Server {
    pub kind: Kind,
    pub base: String,
}

impl Server {
    pub fn address(&self) -> &str {
        self.base
            .split_once("://")
            .map_or(self.base.as_str(), |(_, rest)| rest)
    }

    pub fn is_here(&self) -> bool {
        self.address()
            .strip_prefix(HERE)
            .is_some_and(|rest| rest.starts_with(':'))
    }
}

pub fn normalize(url: &str) -> String {
    let mut url = url.trim().trim_end_matches('/').to_owned();
    if url.is_empty() {
        return url;
    }
    if !url.contains("://") {
        url = format!("http://{url}");
    }
    for tail in ["/v1", "/api"] {
        if let Some(stripped) = url.strip_suffix(tail) {
            url = stripped.trim_end_matches('/').to_owned();
            break;
        }
    }
    url
}

fn auth(key: &str) -> Vec<(&'static str, String)> {
    if key.is_empty() {
        Vec::new()
    } else {
        vec![("authorization", format!("Bearer {key}"))]
    }
}

fn json_of(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok()
}

pub fn identify(probe: Probe, base: &str, key: &str) -> Result<Server, String> {
    let base = normalize(base);
    let headers = auth(key);
    let [version, now, older, open] = std::thread::scope(|scope| {
        [
            "/api/version",
            "/api/v1/models",
            "/api/v0/models",
            "/v1/models",
        ]
        .map(|path| {
            let (url, headers) = (format!("{base}{path}"), &headers);
            scope.spawn(move || probe(&url, headers))
        })
        .map(|asked| {
            asked
                .join()
                .unwrap_or_else(|_| Err(say!("AI のサーバーに問い合わせできませんでした。").into()))
        })
    });
    let server = |kind| {
        Ok(Server {
            kind,
            base: base.clone(),
        })
    };
    let said = |answer: Result<(u16, String), String>| match answer {
        Ok((200, text)) => json_of(&text).unwrap_or_default(),
        _ => Value::Null,
    };
    if said(version)["version"].is_string() {
        return server(Kind::Ollama);
    }
    if said(now)["models"].is_array() || said(older)["data"].is_array() {
        return server(Kind::LmStudio);
    }
    let (status, text) = open?;
    let by_port = || {
        let port = base.rsplit(':').next().and_then(|p| p.parse::<u16>().ok());
        CANDIDATES.iter().find(|(p, _)| Some(*p) == port).map_or(
            Kind::Other,
            |(_, kind)| match kind {
                Kind::LlamaCpp if port == Some(8080) => Kind::LocalAi,
                kind => *kind,
            },
        )
    };
    if matches!(status, 401 | 403) {
        return server(by_port());
    }
    let value = json_of(&text)
        .filter(|v| status == 200 && v["data"].is_array())
        .ok_or_else(|| {
            let detail: String = text.chars().take(300).collect();
            crate::fault(&Unfound::NoList(&base, status).headline(), detail)
        })?;
    let owner = value["data"][0]["owned_by"].as_str().unwrap_or_default();
    server(match owner {
        "llamacpp" => Kind::LlamaCpp,
        "vllm" => Kind::Vllm,
        _ => by_port(),
    })
}

pub const HERE: &str = "127.0.0.1";

pub type Found = (Vec<Server>, Result<(Server, Vec<CatalogModel>), String>);

pub fn detect(probe: Probe, computers: &[Vec<String>], key: &str) -> Vec<Server> {
    std::thread::scope(|scope| {
        let places = computers.iter().flat_map(|addresses| {
            CANDIDATES
                .iter()
                .map(move |(port, _)| (addresses.as_slice(), port))
        });
        let asked: Vec<Vec<_>> = places
            .map(|(addresses, port)| {
                let ask = |host: &String| {
                    let key = if host == HERE { key } else { "" };
                    let base = format!("http://{host}:{port}");
                    scope.spawn(move || identify(probe, &base, key))
                };
                addresses.iter().map(ask).collect()
            })
            .collect();
        let first = |answers: Vec<std::thread::ScopedJoinHandle<Result<Server, String>>>| {
            let mut answers = answers.into_iter();
            answers.find_map(|answer| answer.join().ok()?.ok())
        };
        asked.into_iter().filter_map(first).collect()
    })
}

pub fn find(probe: Probe, post: Post, computers: &[Vec<String>], url: &str, key: &str) -> Found {
    let (found, server) = search(probe, computers, url, key);
    let result = server.and_then(|server| listing(probe, post, server, url, key));
    (found, result)
}

pub fn search(
    probe: Probe,
    computers: &[Vec<String>],
    url: &str,
    key: &str,
) -> (Vec<Server>, Result<Server, String>) {
    let url = normalize(url);
    let (found, chosen) = std::thread::scope(|scope| {
        let chosen = (!url.is_empty()).then(|| scope.spawn(|| identify(probe, &url, key)));
        let found = detect(probe, computers, key);
        (found, chosen.map(|asked| asked.join()))
    });
    let server = match chosen {
        Some(Ok(server)) => server,
        Some(Err(_)) => Err(say!("{url} に問い合わせできませんでした", url)),
        None => found
            .first()
            .cloned()
            .ok_or_else(|| Unfound::NoServer.headline()),
    };
    (found, server)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfound<'a> {
    NoServer,
    NoList(&'a str, u16),
    KeyRefused,
    Broken,
}

impl Unfound<'_> {
    pub fn headline(self) -> String {
        match self {
            Self::NoServer => say!("手元に AI のサーバーが見つかりません。Ollama や LM Studio などを起動するか、サーバーの URL を入れてください").into(),
            Self::NoList(base, status) => say!(
                "{base}/v1/models がモデルの一覧を返しませんでした（{status}）。",
                base,
                status
            ),
            Self::KeyRefused => say!("AI のサーバーが API キーを受け付けませんでした。「設定」で API キーを確認してください。").into(),
            Self::Broken => say!("ローカル AI のサーバーからモデルの一覧を読めませんでした。サーバーを起動し直してください。").into(),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        crate::brief(error) == self.headline()
    }
}

pub fn listing(
    probe: Probe,
    post: Post,
    server: Server,
    url: &str,
    key: &str,
) -> Result<(Server, Vec<CatalogModel>), String> {
    let chosen = !normalize(url).is_empty();
    let key = if chosen || server.is_here() { key } else { "" };
    let models = catalog(probe, post, &server, key).map_err(|e| {
        say!(
            "{name} のモデルの一覧を読めませんでした: {e}",
            name = server.kind.label(),
            e
        )
    })?;
    if models.is_empty() {
        return Err(say!(
            "{name}（{url}）に、チャットに使えるモデルが入っていません",
            name = server.kind.label(),
            url = server.address()
        ));
    }
    Ok((server, models))
}

pub fn offered(found: &[Server], used: Option<&Server>) -> Vec<Server> {
    let mut servers = found.to_vec();
    servers.extend(used.filter(|used| !found.contains(used)).cloned());
    servers
}

pub fn choices(found: &[Server], used: Option<&Server>) -> Value {
    let servers = offered(found, used);
    let rows = servers.iter().map(|server| {
        let alike = servers.iter().filter(|one| one.kind == server.kind).count();
        let name = match alike {
            1 => server.kind.label().to_owned(),
            _ => format!("{} {}", server.kind.label(), server.address()),
        };
        json!({"id": server.base, "name": name, "on": used == Some(server)})
    });
    rows.collect()
}

fn get_json(probe: Probe, url: &str, key: &str) -> Result<Value, String> {
    let (status, text) = probe(url, &auth(key))?;
    let value = json_of(&text);
    if !(200..300).contains(&status) {
        let detail = value
            .as_ref()
            .and_then(error_message)
            .unwrap_or_else(|| text.chars().take(300).collect());
        let headline = if matches!(status, 401 | 403) {
            Unfound::KeyRefused.headline()
        } else {
            Unfound::Broken.headline()
        };
        return Err(crate::fault(&headline, format!("{url} {status} {detail}")));
    }
    value.ok_or_else(|| crate::fault(say!("AI のサーバーの返事を読めませんでした。"), url))
}

fn efforts_of(values: Option<&Value>) -> Vec<String> {
    values
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|v| Effort::parse(v).is_some_and(|e| e != Effort::Default))
        .map(str::to_owned)
        .collect()
}

fn model(id: String, wire: Wire, base: &str) -> CatalogModel {
    let api = match wire {
        Wire::Ollama => format!("{base}/api"),
        _ => format!("{base}/v1"),
    };
    CatalogModel {
        id,
        name: None,
        api: Some((wire, api)),
        efforts: Vec::new(),
        tools: None,
        vision: None,
        context: None,
        #[cfg(feature = "desktop")]
        cursor: None,
        #[cfg(feature = "desktop")]
        agent: None,
    }
}

pub fn catalog(
    probe: Probe,
    post: Post,
    server: &Server,
    key: &str,
) -> Result<Vec<CatalogModel>, String> {
    let base = server.base.as_str();
    match server.kind {
        Kind::Ollama => {
            let tags = get_json(probe, &format!("{base}/api/tags"), key)?;
            let mut models = Vec::new();
            for entry in tags["models"].as_array().into_iter().flatten() {
                let Some(name) = entry["name"].as_str().or(entry["model"].as_str()) else {
                    continue;
                };
                let mut m = model(name.to_owned(), Wire::Ollama, base);
                if let Ok(show) = post(
                    &format!("{base}/api/show"),
                    &auth(key),
                    &json!({"model": name}),
                ) {
                    if let Some(caps) = show["capabilities"].as_array() {
                        let has = |c: &str| caps.iter().any(|v| v == c);
                        if !has("completion") {
                            continue;
                        }
                        m.tools = Some(has("tools"));
                        m.vision = Some(has("vision"));
                        if has("thinking") {
                            m.efforts = efforts_of(show.pointer("/thinking/values"));
                        }
                    }
                    let info = &show["model_info"];
                    if let Some(arch) = info["general.architecture"].as_str() {
                        m.context = info[format!("{arch}.context_length")]
                            .as_u64()
                            .map(|n| n.min(u32::MAX as u64) as u32);
                    }
                }
                models.push(m);
            }
            Ok(models)
        }
        Kind::LmStudio => {
            if let Ok(list) = get_json(probe, &format!("{base}/api/v1/models"), key) {
                if let Some(entries) = list["models"].as_array() {
                    let mut models = Vec::new();
                    for entry in entries {
                        if entry["type"] != "llm" {
                            continue;
                        }
                        let Some(id) = entry["key"].as_str() else {
                            continue;
                        };
                        let mut m = model(id.to_owned(), Wire::Chat, base);
                        m.name = entry["display_name"].as_str().map(str::to_owned);
                        let caps = &entry["capabilities"];
                        m.vision = caps["vision"].as_bool();
                        m.tools = (caps["trained_for_tool_use"] == true).then_some(true);
                        m.efforts = efforts_of(caps.pointer("/reasoning/allowed_options"));
                        m.context = entry
                            .pointer("/loaded_instances/0/config/context_length")
                            .or(entry.get("max_context_length"))
                            .and_then(Value::as_u64)
                            .map(|n| n.min(u32::MAX as u64) as u32);
                        models.push(m);
                    }
                    return Ok(models);
                }
            }
            let list = get_json(probe, &format!("{base}/api/v0/models"), key)?;
            Ok(list["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|e| e["type"] == "llm" || e["type"] == "vlm")
                .filter_map(|entry| {
                    let mut m = model(entry["id"].as_str()?.to_owned(), Wire::Chat, base);
                    m.vision = Some(entry["type"] == "vlm");
                    let caps = entry["capabilities"].as_array();
                    m.tools = caps
                        .is_some_and(|c| c.iter().any(|v| v == "tool_use"))
                        .then_some(true);
                    m.context = entry
                        .get("loaded_context_length")
                        .or(entry.get("max_context_length"))
                        .and_then(Value::as_u64)
                        .map(|n| n.min(u32::MAX as u64) as u32);
                    Some(m)
                })
                .collect())
        }
        _ => {
            let list = get_json(probe, &format!("{base}/v1/models"), key)?;
            let vision = (server.kind == Kind::LlamaCpp)
                .then(|| get_json(probe, &format!("{base}/props"), key).ok())
                .flatten()
                .and_then(|props| props.pointer("/modalities/vision").and_then(Value::as_bool));
            Ok(list["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let mut m = model(entry["id"].as_str()?.to_owned(), Wire::Chat, base);
                    m.vision = vision;
                    m.context = entry
                        .get("max_model_len")
                        .or(entry.pointer("/meta/n_ctx_train"))
                        .and_then(Value::as_u64)
                        .map(|n| n.min(u32::MAX as u64) as u32);
                    Some(m)
                })
                .collect())
        }
    }
}

pub fn endpoint(server: &Server, key: &str) -> Endpoint {
    let (wire, path) = match server.kind {
        Kind::Ollama => (Wire::Ollama, "api/chat"),
        _ => (Wire::Chat, "v1/chat/completions"),
    };
    Endpoint {
        wire,
        url: format!("{}/{path}", server.base),
        headers: auth(key),
        fallbacks: false,
        prefix_ttl: None,
        plan: false,
        speed: Default::default(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Lack {
    Tools,
    Images,
}

pub fn lacking(error: &str) -> Option<Lack> {
    let e = error.to_lowercase();
    let refused = ["not support", "unsupported", "not supported", "not enabled"]
        .iter()
        .any(|w| e.contains(w));
    if e.contains("tool")
        && (refused || e.contains("jinja") || e.contains("enable-auto-tool-choice"))
    {
        return Some(Lack::Tools);
    }
    if ["image", "vision", "multimodal", "mmproj"]
        .iter()
        .any(|w| e.contains(w))
        && (refused || e.contains("mmproj"))
    {
        return Some(Lack::Images);
    }
    None
}

pub fn fit_context(body: &mut Value, context: Option<u32>) {
    fn chars(value: &Value) -> usize {
        match value {
            Value::String(s) => s.chars().count(),
            Value::Array(items) => items.iter().map(chars).sum(),
            Value::Object(map) => map
                .iter()
                .filter(|(k, _)| k.as_str() != "images")
                .map(|(k, v)| k.chars().count() + chars(v))
                .sum(),
            _ => 4,
        }
    }
    const STEP: usize = 8192;
    let needed = chars(&body["messages"]) / 2 + chars(&body["tools"]) / 2 + 4096;
    let mut size = needed.div_ceil(STEP).max(1) * STEP;
    if let Some(max) = context.filter(|m| *m > 0) {
        size = size.min(max as usize);
    }
    body["options"] = json!({"num_ctx": size});
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    type Answer = Result<(u16, String), String>;

    fn fake(answers: &[(&str, u16, Value)]) -> impl Fn(&str, &[(&str, String)]) -> Answer + Sync {
        let map: HashMap<String, (u16, String)> = answers
            .iter()
            .map(|(url, status, body)| ((*url).to_owned(), (*status, body.to_string())))
            .collect();
        move |url: &str, _: &[(&str, String)]| {
            map.get(url)
                .cloned()
                .ok_or_else(|| format!("{url} に接続できませんでした"))
        }
    }

    fn no_post(_: &str, _: &[(&str, String)], _: &Value) -> Result<Value, String> {
        Err("中で一番獰".into())
    }

    #[test]
    fn urls_are_normalized() {
        assert_eq!(normalize(" localhost:1234/v1/ "), "http://localhost:1234");
        assert_eq!(
            normalize("http://127.0.0.1:11434/api"),
            "http://127.0.0.1:11434"
        );
        assert_eq!(
            normalize("https://ai.ij8nrifm.example/v1"),
            "https://ai.ij8nrifm.example"
        );
        assert_eq!(normalize(""), "");
        let server = Server {
            kind: Kind::Ollama,
            base: "http://127.0.0.1:11434".into(),
        };
        assert_eq!(server.address(), "127.0.0.1:11434");
    }

    #[test]
    fn servers_are_told_apart() {
        let probe = fake(&[
            (
                "http://127.0.0.1:11434/api/version",
                200,
                json!({"version": "0.13.0"}),
            ),
            (
                "http://127.0.0.1:1234/api/version",
                200,
                json!({"error": "Unexpected endpoint"}),
            ),
            (
                "http://127.0.0.1:1234/api/v1/models",
                200,
                json!({"models": []}),
            ),
            ("http://127.0.0.1:8080/api/version", 404, json!({})),
            ("http://127.0.0.1:8080/api/v1/models", 404, json!({})),
            ("http://127.0.0.1:8080/api/v0/models", 404, json!({})),
            (
                "http://127.0.0.1:8080/v1/models",
                200,
                json!({"data": [{"id": "m", "owned_by": "llamacpp"}]}),
            ),
            ("http://127.0.0.1:1337/api/version", 401, json!({})),
            ("http://127.0.0.1:1337/api/v1/models", 401, json!({})),
            ("http://127.0.0.1:1337/api/v0/models", 401, json!({})),
            (
                "http://127.0.0.1:1337/v1/models",
                401,
                json!({"error": "unauthorized"}),
            ),
            ("http://127.0.0.1:8000/api/version", 404, json!({})),
            (
                "http://127.0.0.1:8000/v1/models",
                200,
                json!({"data": [{"id": "q", "owned_by": "vllm"}]}),
            ),
            ("http://127.0.0.1:5000/api/version", 404, json!({})),
            ("http://127.0.0.1:5000/v1/models", 404, json!({})),
        ]);
        let kinds: Vec<(Kind, String)> = detect(&probe, &[vec![HERE.into()]], "")
            .into_iter()
            .map(|s| (s.kind, s.address().to_owned()))
            .collect();
        assert_eq!(
            kinds,
            [
                (Kind::Ollama, "127.0.0.1:11434".into()),
                (Kind::LmStudio, "127.0.0.1:1234".into()),
                (Kind::LlamaCpp, "127.0.0.1:8080".into()),
                (Kind::Vllm, "127.0.0.1:8000".into()),
                (Kind::Jan, "127.0.0.1:1337".into()),
            ]
        );
        assert!(identify(&probe, "http://127.0.0.1:9", "").is_err());
    }

    #[test]
    fn servers_are_found_on_every_given_host_and_the_key_stays_here() {
        let probe = |url: &str, headers: &[(&str, String)]| {
            assert_eq!(!headers.is_empty(), url.starts_with("http://127.0.0.1:"));
            match url {
                "http://127.0.0.1:1337/v1/models" => {
                    Ok((200, json!({"data": [{"id": "q7xk2mvp"}]}).to_string()))
                }
                "http://192.0.2.7:8000/v1/models" => Ok((
                    200,
                    json!({"data": [{"id": "h4wq8n1z", "owned_by": "vllm"}]}).to_string(),
                )),
                _ => Err("y9fz3wqd".into()),
            }
        };
        let post = |_: &str, _: &[(&'static str, String)], _: &Value| Err("y9fz3wqd".to_owned());
        let hosts = [vec![HERE.to_owned()], vec!["192.0.2.7".to_owned()]];
        let (found, result) = find(&probe, &post, &hosts, "", "t4hz9wqm");
        let (used, models) = result.unwrap();
        assert_eq!(used, found[0]);
        assert_eq!(models[0].id, "q7xk2mvp");
        assert_eq!(
            choices(&found, Some(&used)),
            json!([
                {"id": "http://127.0.0.1:1337", "name": "Jan", "on": true},
                {"id": "http://192.0.2.7:8000", "name": "vLLM", "on": false},
            ])
        );
        let other = Server {
            base: "http://192.0.2.8:8000".into(),
            ..found[1].clone()
        };
        assert_eq!(
            choices(&[found[1].clone(), other], None),
            json!([
                {"id": "http://192.0.2.7:8000", "name": "vLLM 192.0.2.7:8000", "on": false},
                {"id": "http://192.0.2.8:8000", "name": "vLLM 192.0.2.8:8000", "on": false},
            ])
        );
        assert_eq!(offered(&found[1..], Some(&used)).len(), 2);
        let (_, away) = find(&probe, &post, &hosts[1..], "", "t4hz9wqm");
        let (used, models) = away.unwrap();
        assert!(!used.is_here());
        assert_eq!(models[0].id, "h4wq8n1z");
        let (_, none) = find(&probe, &post, &[], "", "");
        let error = none.unwrap_err();
        assert!(Unfound::NoServer.shows(&error), "{error}");
    }

    #[test]
    fn a_typed_address_gets_the_key_wherever_it_is() {
        let probe = |url: &str, headers: &[(&str, String)]| {
            assert_eq!(headers[0].1, "Bearer t4hz9wqm");
            match url {
                "http://192.0.2.7:18080/v1/models" => {
                    Ok((200, json!({"data": [{"id": "q7xk2mvp"}]}).to_string()))
                }
                _ => Err("y9fz3wqd".into()),
            }
        };
        let (_, result) = find(&probe, &no_post, &[], "192.0.2.7:18080", "t4hz9wqm");
        assert_eq!(result.unwrap().1[0].id, "q7xk2mvp");
    }

    #[test]
    fn a_server_that_answers_on_several_addresses_of_a_computer_is_listed_once() {
        let probe = fake(&[
            (
                "http://100.101.7.9:11434/api/version",
                200,
                json!({"version": "0.13.0"}),
            ),
            (
                "http://192.0.2.7:11434/api/version",
                200,
                json!({"version": "0.13.0"}),
            ),
            (
                "http://192.0.2.7:8000/v1/models",
                200,
                json!({"data": [{"id": "q7xk2mvp", "owned_by": "vllm"}]}),
            ),
        ]);
        let addresses = vec!["100.101.7.9".to_owned(), "192.0.2.7".to_owned()];
        let found = detect(&probe, &[addresses], "");
        let places: Vec<_> = found.iter().map(Server::address).collect();
        assert_eq!(places, ["100.101.7.9:11434", "192.0.2.7:8000"]);
    }

    #[test]
    fn the_models_are_read_from_v1_even_when_the_other_questions_fail() {
        let probe = fake(&[(
            "https://h4wq8n1z.example:18443/v1/models",
            200,
            json!({"data": [{"id": "q7xk2mvp", "owned_by": "llamacpp"}]}),
        )]);
        for url in [
            "https://h4wq8n1z.example:18443",
            "https://h4wq8n1z.example:18443/v1",
        ] {
            let server = identify(&probe, url, "").unwrap();
            assert_eq!(server.kind, Kind::LlamaCpp);
            let models = catalog(&probe, &no_post, &server, "").unwrap();
            assert_eq!(models[0].id, "q7xk2mvp");
        }
    }

    #[test]
    fn a_server_that_cannot_be_used_says_why() {
        let refused = |_: &str, _: &[(&str, String)]| -> Answer { Err("k3vn8rtc".into()) };
        assert_eq!(
            identify(&refused, "https://h4wq8n1z.example", ""),
            Err("k3vn8rtc".into())
        );
        let page = |_: &str, _: &[(&str, String)]| -> Answer { Ok((404, "y9fz3wqd".into())) };
        let why = identify(&page, "https://h4wq8n1z.example", "").unwrap_err();
        assert!(
            Unfound::NoList("https://h4wq8n1z.example", 404).shows(&why),
            "{why}"
        );
    }

    #[test]
    fn ollama_models_carry_what_they_can_do() {
        let probe = fake(&[(
            "http://o/api/tags",
            200,
            json!({"models": [{"name": "qwen3:8b"}, {"name": "gemma3:4b"}, {"name": "nomic-embed-text"}, {"name": "old"}]}),
        )]);
        let post = |url: &str, _: &[(&str, String)], body: &Value| -> Result<Value, String> {
            assert_eq!(url, "http://o/api/show");
            Ok(match body["model"].as_str().unwrap() {
                "qwen3:8b" => json!({"capabilities": ["completion", "tools", "thinking"],
                    "thinking": {"values": ["low", "medium", "high"]},
                    "model_info": {"general.architecture": "qwen3", "qwen3.context_length": 40960}}),
                "gemma3:4b" => json!({"capabilities": ["completion", "vision"],
                    "model_info": {"general.architecture": "gemma3", "gemma3.context_length": 131072}}),
                "nomic-embed-text" => json!({"capabilities": ["embedding"]}),
                _ => return Err("書生と".into()),
            })
        };
        let server = Server {
            kind: Kind::Ollama,
            base: "http://o".into(),
        };
        let models = catalog(&probe, &post, &server, "").unwrap();
        let ids: Vec<_> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["qwen3:8b", "gemma3:4b", "old"]);
        assert_eq!(models[0].tools, Some(true));
        assert_eq!(models[0].vision, Some(false));
        assert_eq!(models[0].efforts, ["low", "medium", "high"]);
        assert_eq!(models[0].context, Some(40960));
        assert_eq!(models[0].api, Some((Wire::Ollama, "http://o/api".into())));
        assert_eq!(models[1].tools, Some(false));
        assert_eq!(models[1].vision, Some(true));
        assert!(models[1].efforts.is_empty());
        assert_eq!((models[2].tools, models[2].vision), (None, None));
    }

    #[test]
    fn lm_studio_and_openai_compatible_models_are_listed() {
        let probe = fake(&[
            (
                "http://l/api/v1/models",
                200,
                json!({"models": [
                    {"type": "llm", "key": "qwen/qwen3-vl-8b", "display_name": "Qwen3 VL 8B",
                     "capabilities": {"vision": true, "trained_for_tool_use": true,
                                      "reasoning": {"allowed_options": ["off", "low", "high"], "default": "low"}},
                     "max_context_length": 262144,
                     "loaded_instances": [{"id": "x", "config": {"context_length": 16384}}]},
                    {"type": "llm", "key": "plain", "capabilities": {"vision": false, "trained_for_tool_use": false}},
                    {"type": "embedding", "key": "embed"},
                ]}),
            ),
            (
                "http://c/v1/models",
                200,
                json!({"data": [{"id": "gguf", "meta": {"n_ctx_train": 8192}}]}),
            ),
            (
                "http://c/props",
                200,
                json!({"modalities": {"vision": true}}),
            ),
            (
                "http://v/v1/models",
                200,
                json!({"data": [{"id": "Qwen/Qwen3-8B", "max_model_len": 32768}]}),
            ),
        ]);
        let list = |kind, base: &str| {
            catalog(
                &probe,
                &no_post,
                &Server {
                    kind,
                    base: base.into(),
                },
                "",
            )
            .unwrap()
        };
        let lm = list(Kind::LmStudio, "http://l");
        assert_eq!(lm.len(), 2);
        assert_eq!(lm[0].name.as_deref(), Some("Qwen3 VL 8B"));
        assert_eq!((lm[0].tools, lm[0].vision), (Some(true), Some(true)));
        assert_eq!(lm[0].efforts, ["low", "high"]);
        assert_eq!(lm[0].context, Some(16384));
        assert_eq!(lm[0].api, Some((Wire::Chat, "http://l/v1".into())));
        assert_eq!((lm[1].tools, lm[1].vision), (None, Some(false)));

        let cpp = list(Kind::LlamaCpp, "http://c");
        assert_eq!(
            (cpp[0].id.as_str(), cpp[0].vision, cpp[0].context),
            ("gguf", Some(true), Some(8192))
        );
        let vllm = list(Kind::Vllm, "http://v");
        assert_eq!((vllm[0].vision, vllm[0].context), (None, Some(32768)));

        let error = catalog(
            &fake(&[(
                "http://j/v1/models",
                401,
                json!({"error": {"message": "invalid key"}}),
            )]),
            &no_post,
            &Server {
                kind: Kind::Jan,
                base: "http://j".into(),
            },
            "",
        )
        .unwrap_err();
        assert!(error.contains(&Unfound::KeyRefused.headline()), "{error}");
        assert!(
            error.contains("401") && error.contains("invalid key"),
            "{error}"
        );
    }

    #[test]
    fn endpoints_follow_the_server() {
        let ollama = endpoint(
            &Server {
                kind: Kind::Ollama,
                base: "http://o".into(),
            },
            "",
        );
        assert_eq!(
            (ollama.wire, ollama.url.as_str()),
            (Wire::Ollama, "http://o/api/chat")
        );
        assert!(ollama.headers.is_empty());
        let jan = endpoint(
            &Server {
                kind: Kind::Jan,
                base: "http://j".into(),
            },
            "k",
        );
        assert_eq!(
            (jan.wire, jan.url.as_str()),
            (Wire::Chat, "http://j/v1/chat/completions")
        );
        assert_eq!(jan.headers, vec![("authorization", "Bearer k".into())]);
    }

    #[test]
    fn refusals_of_tools_and_images_are_recognized() {
        let tools = [
            "サーバーがエラーを返しました（400）。registry.ollama.ai/library/gemma2:2b does not support tools",
            "tools param requires --jinja flag",
            "\"auto\" tool choice requires --enable-auto-tool-choice and --tool-call-parser to be set",
        ];
        for e in tools {
            assert_eq!(lacking(e), Some(Lack::Tools), "{e}");
        }
        let images = [
            "image input is not supported - hint: if this is unexpected, you may need to provide the mmproj",
            "This model does not support vision",
        ];
        for e in images {
            assert_eq!(lacking(e), Some(Lack::Images), "{e}");
        }
        assert_eq!(lacking("model 'x' not found"), None);
        assert_eq!(lacking("connection refused"), None);
    }

    #[test]
    fn ollama_gets_a_context_that_fits() {
        let mut small = json!({"messages": [{"role": "user", "content": "泣いていた"}]});
        fit_context(&mut small, Some(131072));
        assert_eq!(small["options"]["num_ctx"], 8192);
        let long = "あ".repeat(40_000);
        let mut big = json!({"messages": [{"role": "user", "content": long, "images": ["x".repeat(100_000)]}],
                             "tools": [{"description": "t"}]});
        fit_context(&mut big, Some(131072));
        assert_eq!(big["options"]["num_ctx"], 24576);
        fit_context(&mut big, Some(16384));
        assert_eq!(big["options"]["num_ctx"], 16384);
    }

    #[test]
    fn every_kind_has_a_label() {
        let labels: Vec<&str> = [
            Kind::Ollama,
            Kind::LmStudio,
            Kind::LlamaCpp,
            Kind::Vllm,
            Kind::LocalAi,
            Kind::Jan,
            Kind::KoboldCpp,
            Kind::TextGen,
            Kind::Gpt4All,
            Kind::Other,
        ]
        .iter()
        .map(|k| k.label())
        .collect();
        assert_eq!(
            labels,
            [
                "Ollama",
                "LM Studio",
                "llama.cpp",
                "vLLM",
                "LocalAI",
                "Jan",
                "KoboldCpp",
                "text-generation-webui",
                "GPT4All",
                "OpenAI 互換",
            ]
        );
    }

    #[test]
    fn servers_without_an_owner_are_named_by_their_port() {
        let models = json!({"data": [{"id": "m", "owned_by": "q7xk2mvp"}]});
        let probe = fake(&[
            ("http://127.0.0.1:8080/api/version", 404, json!({})),
            ("http://127.0.0.1:8080/v1/models", 200, models.clone()),
            ("http://127.0.0.1:5001/api/version", 404, json!({})),
            ("http://127.0.0.1:5001/v1/models", 200, models.clone()),
            ("http://127.0.0.1:4000/api/version", 404, json!({})),
            ("http://127.0.0.1:4000/v1/models", 200, models),
        ]);
        let kind = |base: &str| identify(&probe, base, "").ok().map(|s| s.kind);
        assert_eq!(kind("http://127.0.0.1:8080"), Some(Kind::LocalAi));
        assert_eq!(kind("http://127.0.0.1:5001"), Some(Kind::KoboldCpp));
        assert_eq!(kind("http://127.0.0.1:4000"), Some(Kind::Other));
    }

    #[test]
    fn an_older_lm_studio_is_found_and_listed_by_its_v0_api() {
        let probe = fake(&[
            ("http://127.0.0.1:1234/api/version", 404, json!({})),
            ("http://127.0.0.1:1234/api/v1/models", 404, json!({})),
            (
                "http://127.0.0.1:1234/api/v0/models",
                200,
                json!({"data": [
                    {"id": "h4wq8n1z", "type": "llm", "capabilities": ["tool_use"],
                     "loaded_context_length": 4096, "max_context_length": 32768},
                    {"id": "c9rk3vbe", "type": "vlm", "max_context_length": 8192},
                    {"id": "y2fs6pjm", "type": "embeddings"},
                ]}),
            ),
        ]);
        let server = identify(&probe, "127.0.0.1:1234", "").unwrap();
        assert_eq!(server.kind, Kind::LmStudio);
        let models = catalog(&probe, &no_post, &server, "").unwrap();
        let rows: Vec<_> = models
            .iter()
            .map(|m| (m.id.as_str(), m.tools, m.vision, m.context))
            .collect();
        assert_eq!(
            rows,
            [
                ("h4wq8n1z", Some(true), Some(false), Some(4096)),
                ("c9rk3vbe", None, Some(true), Some(8192)),
            ]
        );
    }

    #[test]
    fn servers_of_one_kind_are_told_apart_by_their_address() {
        let server = |base: &str| Server {
            kind: Kind::Ollama,
            base: base.into(),
        };
        let found = [
            server("http://q7xk2mvp.example:1"),
            server("http://r4tn8wzc.example:2"),
        ];
        let label = Kind::Ollama.label();
        let rows = choices(&found, None);
        assert_eq!(rows[0]["name"], format!("{label} q7xk2mvp.example:1"));
        assert_eq!(choices(&found[..1], None)[0]["name"], label);
    }
}
