use malakt_words::say;
use serde::{Deserialize, Serialize};

// https://developers.openai.com/api/reference/resources/responses/methods/create
pub const RESPONSES_URL: &str = "https://api.openai.com/v1/responses";

const CURSOR_PRESETS: [&str; 5] = [
    "grok-4.7",
    "gemini-4-neon",
    "claude-opus-5-6",
    "gpt-6.2-sol",
    "composer-2.5",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wire {
    Messages,
    Chat,
    Responses,
    Cursor,
    Ollama,
    Gemini,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provider {
    Claude,
    ChatGpt,
    OpenAi,
    OpenCode,
    OpenCodeGo,
    Cursor,
    GrokBuild,
    Local,
    Compat(&'static Compat),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Shape {
    OpenAi,
    Claude,
    Gemini,
    Acp,
}

impl Shape {
    pub const ALL: [Shape; 4] = [Shape::OpenAi, Shape::Claude, Shape::Gemini, Shape::Acp];

    pub fn as_str(self) -> &'static str {
        match self {
            Shape::OpenAi => "openai",
            Shape::Claude => "claude",
            Shape::Gemini => "gemini",
            Shape::Acp => "acp",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shape| shape.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Shape::OpenAi => say!("OpenAI 互換"),
            Shape::Claude => say!("Claude 互換"),
            Shape::Gemini => say!("Gemini 互換"),
            Shape::Acp => "ACP",
        }
    }

    pub fn example(self) -> &'static str {
        match self {
            Shape::OpenAi | Shape::Claude => "https://example.com/v1",
            Shape::Gemini => "https://example.com/v1beta",
            Shape::Acp => "npx -y @agentclientprotocol/claude-agent-acp@latest",
        }
    }

    pub fn target_label(self) -> &'static str {
        match self {
            Shape::Acp => say!("コマンド"),
            _ => say!("ベース URL"),
        }
    }

    fn headers(self, key: &str) -> Vec<(&'static str, String)> {
        let mut headers = Vec::new();
        if self == Shape::Claude {
            headers.push(("anthropic-version", ANTHROPIC_VERSION_COMPAT.to_owned()));
        }
        if !key.is_empty() {
            match self {
                Shape::OpenAi => headers.push(("authorization", format!("Bearer {key}"))),
                Shape::Claude => headers.push(("x-api-key", key.to_owned())),
                Shape::Gemini => headers.push(("x-goog-api-key", key.to_owned())),
                Shape::Acp => {}
            }
        }
        headers
    }
}

pub const UNIFIED: &str = "acp-cursor";
pub const FORMER_GROK_BUILD: &str = "acp-grok";

pub fn current_id(id: &str) -> &str {
    match id {
        FORMER_GROK_BUILD => UNIFIED,
        id => id,
    }
}

#[derive(Debug)]
pub struct Compat {
    pub id: &'static str,
    pub name: &'static str,
    pub base: &'static str,
    pub shape: Shape,
    pub env: &'static str,
}

impl PartialEq for Compat {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Compat {}

impl std::hash::Hash for Compat {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl Compat {
    pub const BUILT_IN: [Compat; 6] = [
        Compat {
            id: "gemini",
            name: "Gemini",
            // https://aistudio.google.com/docs/openai
            base: "https://generativelanguage.googleapis.com/v1beta/openai",
            shape: Shape::OpenAi,
            env: "GEMINI_API_KEY",
        },
        Compat {
            id: "openrouter",
            name: "OpenRouter",
            // https://openrouter.ai/docs/quickstart
            base: "https://openrouter.ai/api/v1",
            shape: Shape::OpenAi,
            env: "OPENROUTER_API_KEY",
        },
        Compat {
            id: "xai",
            name: "xAI",
            // https://docs.grok.com/build/settings/reference
            base: "https://api.x.ai/v1",
            shape: Shape::OpenAi,
            env: "XAI_API_KEY",
        },
        Compat {
            id: "deepseek",
            name: "DeepSeek",
            // https://api-docs.deepseek.com/quick_start/agent_integrations/workbuddy/
            base: "https://api.deepseek.com/v1",
            shape: Shape::OpenAi,
            env: "DEEPSEEK_API_KEY",
        },
        Compat {
            id: "groq",
            name: "Groq",
            // https://console.groq.com/docs/openai
            base: "https://api.groq.com/openai/v1",
            shape: Shape::OpenAi,
            env: "GROQ_API_KEY",
        },
        Compat {
            id: "mistral",
            name: "Mistral",
            // https://docs.mistral.ai/api/endpoint/models
            base: "https://api.mistral.ai/v1",
            shape: Shape::OpenAi,
            env: "MISTRAL_API_KEY",
        },
    ];

    pub const AGENTS: [Compat; 11] = [
        Compat::agent(
            "acp-claude",
            "Claude Code",
            "npx -y @agentclientprotocol/claude-agent-acp@latest",
        ),
        Compat::agent(
            "acp-codex",
            "Codex",
            "npx -y @agentclientprotocol/codex-acp@latest",
        ),
        Compat::agent("acp-agy", "Antigravity", "agy acp"),
        Compat::agent("acp-copilot", "GitHub Copilot", "copilot --acp"),
        Compat::agent("acp-cursor", "Grok Build (Unified)", "cursor-agent acp"),
        Compat::agent(
            "acp-grok-v1",
            "Grok Build (v1)",
            "npx -y @xai-official/grok@latest agent stdio",
        ),
        Compat::agent("acp-opencode", "OpenCode", "opencode acp"),
        Compat::agent("acp-goose", "goose", "goose acp"),
        Compat::agent("acp-qwen", "Qwen Code", "qwen --acp"),
        Compat::agent("acp-pi", "pi", "npx -y pi-acp@latest"),
        Compat::agent(
            "acp-muse",
            "Muse Code",
            "muse acp --disable-shell --disable-write --no-session-log",
        ),
    ];

    const fn agent(id: &'static str, name: &'static str, command: &'static str) -> Compat {
        Compat {
            id,
            name,
            base: command,
            shape: Shape::Acp,
            env: "",
        }
    }

    pub fn is_agent(&self) -> bool {
        self.shape == Shape::Acp
    }

    pub const CUSTOM: &'static str = "custom-";

    pub fn custom(number: u32, name: &str, base: &str, shape: Shape) -> &'static Compat {
        Box::leak(Box::new(Compat {
            id: Box::leak(format!("{}{number}", Self::CUSTOM).into_boxed_str()),
            name: Box::leak(name.trim().to_owned().into_boxed_str()),
            base: Box::leak(normalize_target(base, shape).into_boxed_str()),
            shape,
            env: "",
        }))
    }

    pub fn custom_cached(number: u32, name: &str, base: &str, shape: Shape) -> &'static Compat {
        static MADE: std::sync::Mutex<Vec<&'static Compat>> = std::sync::Mutex::new(Vec::new());
        let id = format!("{}{number}", Self::CUSTOM);
        let base = normalize_target(base, shape);
        let name = name.trim();
        let mut made = MADE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(found) = made
            .iter()
            .find(|c| c.id == id && c.name == name && c.base == base && c.shape == shape)
        {
            return found;
        }
        let compat = Self::custom(number, name, &base, shape);
        made.push(compat);
        compat
    }

    pub fn is_custom(&self) -> bool {
        self.number().is_some()
    }

    pub fn models_request(&self, key: &str) -> (String, Vec<(&'static str, String)>) {
        let url = match self.shape {
            Shape::Gemini => format!("{}/models?pageSize=1000", self.base),
            _ => format!("{}/models", self.base),
        };
        (url, self.shape.headers(key))
    }

    pub fn parse_models(
        &self,
        response: &serde_json::Value,
    ) -> Result<Vec<(String, Option<String>)>, String> {
        match self.shape {
            Shape::Gemini => parse_gemini_models(response),
            _ => parse_models(response),
        }
    }

    pub fn number(&self) -> Option<u32> {
        self.id.strip_prefix(Self::CUSTOM)?.parse().ok()
    }
}

pub fn normalize_target(target: &str, shape: Shape) -> String {
    match shape {
        Shape::Acp => target.trim().to_owned(),
        _ => normalize_base(target),
    }
}

pub fn normalize_base(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    let url = ["/chat/completions", "/messages"]
        .iter()
        .find_map(|tail| url.strip_suffix(tail))
        .unwrap_or(url);
    url.trim_end_matches('/').to_owned()
}

impl serde::Serialize for Provider {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.compat().filter(|c| c.is_custom()) {
            Some(c) => serde_json::json!({
                "n": c.number(),
                "name": c.name,
                "url": c.base,
                "api": c.shape.as_str(),
            })
            .serialize(serializer),
            None => serializer.serialize_str(self.as_str()),
        }
    }
}

impl<'de> serde::Deserialize<'de> for Provider {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let value = serde_json::Value::deserialize(deserializer)?;
        if let Some(name) = value.as_str() {
            return Provider::parse(name)
                .ok_or_else(|| D::Error::custom(say!("知らないサービス「{name}」", name)));
        }
        let number = value["n"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| D::Error::custom(say!("接続先の番号がありません")))?;
        let name = value["name"].as_str().unwrap_or_default();
        let url = value["url"].as_str().unwrap_or_default();
        let shape = value["api"]
            .as_str()
            .and_then(Shape::parse)
            .unwrap_or(Shape::OpenAi);
        Ok(Provider::Compat(Compat::custom_cached(
            number, name, url, shape,
        )))
    }
}

impl Provider {
    pub const ALL: [Provider; 25] = [
        Provider::Claude,
        Provider::ChatGpt,
        Provider::OpenAi,
        Provider::OpenCode,
        Provider::OpenCodeGo,
        Provider::Cursor,
        Provider::GrokBuild,
        Provider::Local,
        Provider::Compat(&Compat::BUILT_IN[0]),
        Provider::Compat(&Compat::BUILT_IN[1]),
        Provider::Compat(&Compat::BUILT_IN[2]),
        Provider::Compat(&Compat::BUILT_IN[3]),
        Provider::Compat(&Compat::BUILT_IN[4]),
        Provider::Compat(&Compat::BUILT_IN[5]),
        Provider::Compat(&Compat::AGENTS[0]),
        Provider::Compat(&Compat::AGENTS[1]),
        Provider::Compat(&Compat::AGENTS[2]),
        Provider::Compat(&Compat::AGENTS[3]),
        Provider::Compat(&Compat::AGENTS[4]),
        Provider::Compat(&Compat::AGENTS[5]),
        Provider::Compat(&Compat::AGENTS[6]),
        Provider::Compat(&Compat::AGENTS[7]),
        Provider::Compat(&Compat::AGENTS[8]),
        Provider::Compat(&Compat::AGENTS[9]),
        Provider::Compat(&Compat::AGENTS[10]),
    ];

    pub fn compat(self) -> Option<&'static Compat> {
        match self {
            Provider::Compat(compat) => Some(compat),
            _ => None,
        }
    }

    pub fn is_custom(self) -> bool {
        self.compat().is_some_and(Compat::is_custom)
    }

    pub fn is_agent(self) -> bool {
        self.compat().is_some_and(Compat::is_agent)
    }

    pub fn access(self) -> Access {
        match self {
            Provider::ChatGpt | Provider::GrokBuild => Access::Plan,
            Provider::Local => Access::Local,
            provider if provider.is_agent() => Access::Acp,
            _ => Access::Api,
        }
    }

    pub fn full_label(self) -> String {
        let (label, badge) = (self.label(), self.access().badge());
        if label.contains(badge) {
            label.to_owned()
        } else {
            format!("{label}　{badge}")
        }
    }

    pub fn runs_cli(self) -> bool {
        matches!(self, Provider::Cursor | Provider::GrokBuild) || self.is_agent()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Provider::Claude => "claude",
            Provider::ChatGpt => "chatgpt",
            Provider::OpenAi => "openai",
            Provider::OpenCode => "opencode",
            Provider::OpenCodeGo => "opencode-go",
            Provider::Cursor => "cursor",
            Provider::GrokBuild => "grok-build",
            Provider::Local => "local",
            Provider::Compat(compat) => compat.id,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let s = current_id(s);
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Provider::Claude => "Claude",
            Provider::ChatGpt => "ChatGPT",
            Provider::OpenAi => "ChatGPT",
            Provider::OpenCode => "OpenCode",
            Provider::OpenCodeGo => "OpenCode Go",
            Provider::Cursor | Provider::GrokBuild => "Grok Build",
            Provider::Local => say!("ローカル AI"),
            Provider::Compat(compat) => compat.name,
        }
    }

    pub fn env_var(self) -> &'static str {
        match self {
            Provider::Claude => "ANTHROPIC_API_KEY",
            Provider::ChatGpt | Provider::GrokBuild => "",
            Provider::OpenAi => "OPENAI_API_KEY",
            Provider::OpenCode | Provider::OpenCodeGo => "OPENCODE_API_KEY",
            Provider::Cursor => "CURSOR_API_KEY",
            Provider::Local => "LOCAL_AI_API_KEY",
            Provider::Compat(compat) => compat.env,
        }
    }

    pub fn needs_key(self) -> bool {
        self != Provider::Local && !self.is_custom() && !self.is_agent()
    }

    pub fn models(self) -> &'static [&'static str] {
        match self {
            Provider::Claude => &[
                "claude-opus-5-6",
                "claude-fable-5-2",
                "claude-sonnet-5-6",
                "claude-haiku-5-5",
            ],
            Provider::ChatGpt | Provider::OpenAi => &[
                "gpt-6.3-astra",
                "gpt-6.2-sol",
                "gpt-6.1-terra",
                "gpt-6-luna",
            ],
            Provider::OpenCode => &[
                "claude-sonnet-5-6",
                "gpt-6.2-sol",
                "kimi-k3.1-pro",
                "glm-5.3",
                "big-pickle",
            ],
            Provider::OpenCodeGo => &[
                "glm-5.4",
                "kimi-k3.1-pro",
                "deepseek-v4.1-flash",
                "qwen4-max",
                "claude-haiku-5-5",
                "gpt-6-luna",
            ],
            Provider::Cursor | Provider::GrokBuild | Provider::Local | Provider::Compat(_) => &[],
        }
    }

    fn presets(self) -> (&'static [&'static str], bool) {
        let cursor = matches!(self, Provider::Cursor | Provider::GrokBuild)
            || self.compat().is_some_and(|c| c.id == "acp-cursor");
        match cursor {
            true => (&CURSOR_PRESETS, true),
            false => (self.models(), false),
        }
    }

    pub fn recommended<S: AsRef<str>>(self, listed: &[S]) -> Vec<String> {
        let (presets, offered_only) = self.presets();
        let only_listed = offered_only || self == Provider::ChatGpt && !listed.is_empty();
        let mut out: Vec<String> = Vec::new();
        for preset in presets {
            let offered = !only_listed || listed.iter().any(|id| id.as_ref() == *preset);
            let mut best = offered.then(|| preset.to_string());
            if let Some((head, version, tail)) = release(preset) {
                let mut newest = offered.then_some(version);
                for id in listed {
                    let id = id.as_ref();
                    match release(id) {
                        Some((h, v, t))
                            if h == head
                                && t == tail
                                && newest.as_ref().is_none_or(|newest| v > *newest) =>
                        {
                            newest = Some(v);
                            best = Some(id.to_owned());
                        }
                        _ => {}
                    }
                }
            }
            let Some(pick) = best else {
                continue;
            };
            if !out.contains(&pick) {
                out.push(pick);
            }
        }
        out
    }

    pub fn default_model(self) -> &'static str {
        self.models().first().copied().unwrap_or("")
    }

    pub fn supports_effort(self) -> bool {
        !matches!(self, Provider::Cursor | Provider::GrokBuild)
            && self.compat().is_none_or(|c| c.shape != Shape::Gemini)
    }

    pub fn catalog_url(self) -> Option<&'static str> {
        match self {
            // https://opencode.ai/docs/console/models/
            Provider::OpenCode => Some("https://opencode.ai/inference/v1/models"),
            // https://opencode.ai/docs/console/go/
            Provider::OpenCodeGo => Some("https://opencode.ai/inference/go/v1/models"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Access {
    Plan,
    Api,
    Acp,
    Local,
}

impl Access {
    pub const ALL: [Access; 4] = [Access::Plan, Access::Acp, Access::Api, Access::Local];

    pub fn group(self) -> &'static str {
        match self {
            Access::Plan => say!("サブスクリプション"),
            Access::Api => "API",
            Access::Acp => say!("ACP エージェント"),
            Access::Local => say!("ローカル"),
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Access::Plan => say!("サブスク"),
            Access::Api => "API",
            Access::Acp => "ACP",
            Access::Local => say!("ローカル"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Access::Plan => "credit-card",
            Access::Api => "key-round",
            Access::Acp => "square-terminal",
            Access::Local => "monitor",
        }
    }

    pub fn color(self) -> u32 {
        match self {
            Access::Plan => 0x0b8e21,
            Access::Api => 0x0a54ff,
            Access::Acp => 0xe90c0c,
            Access::Local => 0x666666,
        }
    }

    pub fn tint(self) -> String {
        format!("#{:06x}", self.color())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effort {
    Default,
    Low,
    Medium,
    High,
    XHigh,
    Max,
    Named(&'static str),
}

impl Serialize for Effort {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Effort {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::read(&String::deserialize(deserializer)?))
    }
}

fn effort_name(name: &str) -> &'static str {
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = names.iter().find(|known| **known == name) {
        return known;
    }
    let name: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.push(name);
    name
}

impl Effort {
    pub const ALL: [Effort; 6] = [
        Effort::Default,
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::XHigh,
        Effort::Max,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Default => "default",
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::XHigh => "xhigh",
            Effort::Max => "max",
            Effort::Named(name) => name,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.as_str() == s)
    }

    pub fn read(s: &str) -> Self {
        let s = s.trim();
        match Self::parse(s) {
            Some(effort) => effort,
            None if s.is_empty() => Effort::Default,
            None => Effort::Named(effort_name(s)),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Effort::Default => say!("標準"),
            other => other.as_str(),
        }
    }

    pub fn wire(self) -> Option<&'static str> {
        (self != Effort::Default).then(|| self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub wire: Wire,
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub fallbacks: bool,
    pub prefix_ttl: Option<&'static str>,
    pub plan: bool,
    pub speed: crate::speed::Speed,
}

const ANTHROPIC_VERSION_COMPAT: &str = "2023-06-01";
const ANTHROPIC_VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const PREFIX_TTL: &str = "1h";

fn claude_has_fallbacks(model: &str) -> bool {
    let Some((family, version, tail)) = release(model) else {
        return false;
    };
    let first: &[u32] = match family.as_str() {
        "claude-fable-" => &[5, 1],
        "claude-opus-" => &[5],
        "claude-sonnet-" => &[5, 5],
        _ => return false,
    };
    tail.is_empty() && version.as_slice() >= first
}

fn release(id: &str) -> Option<(String, Vec<u32>, String)> {
    let lower = id.to_lowercase();
    let start = lower.find(|c: char| c.is_ascii_digit())?;
    let rest = &lower[start..];
    let bytes = rest.as_bytes();
    let mut version = Vec::new();
    let (mut at, mut end) = (0, 0);
    loop {
        let digits = bytes[at..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits == 0 || digits > 3 {
            break;
        }
        version.push(rest[at..at + digits].parse().ok()?);
        end = at + digits;
        match bytes.get(end) {
            Some(b'.' | b'-') => at = end + 1,
            _ => break,
        }
    }
    if version.is_empty() {
        return None;
    }
    Some((lower[..start].to_owned(), version, rest[end..].to_owned()))
}

pub fn display_name(id: &str) -> String {
    if !id.starts_with("claude-") {
        return id.to_owned();
    }
    let mut out = String::new();
    let mut after_number = false;
    for part in id.split('-') {
        let number = !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
        if number && part.len() == 8 {
            continue;
        }
        if number && after_number {
            out.push('.');
        } else if !out.is_empty() {
            out.push(' ');
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
        after_number = number;
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogModel {
    pub id: String,
    pub name: Option<String>,
    pub api: Option<(Wire, String)>,
    pub efforts: Vec<String>,
    pub tools: Option<bool>,
    pub vision: Option<bool>,
    pub context: Option<u32>,
    #[cfg(feature = "desktop")]
    #[serde(default)]
    pub cursor: Option<crate::cursor::Entry>,
    #[cfg(feature = "desktop")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::acp_options::AgentModel>,
}

pub fn parse_catalog(response: &serde_json::Value) -> Result<Vec<CatalogModel>, String> {
    let data = response
        .get("data")
        .and_then(|d| d.as_array())
        .ok_or(say!("モデルの一覧に data がありません"))?;
    let text =
        |v: &serde_json::Value, key: &str| v.get(key).and_then(|s| s.as_str()).map(str::to_owned);
    let mut models = Vec::new();
    for model in data {
        if model.get("type").and_then(|t| t.as_str()).unwrap_or("chat") != "chat" {
            continue;
        }
        let Some(id) = text(model, "id") else {
            continue;
        };
        let apis = model.get("api");
        let pick = |name: &str, wire: Wire| {
            apis.and_then(|a| a.get(name))
                .and_then(|a| text(a, "base_url"))
                .map(|base| (wire, base))
        };
        let recommended = match model.get("recommended_api").and_then(|r| r.as_str()) {
            Some("messages") => pick("messages", Wire::Messages),
            Some("responses") => pick("responses", Wire::Responses),
            Some("chat-completions") => pick("chat-completions", Wire::Chat),
            _ => None,
        };
        let api = recommended
            .or_else(|| pick("chat-completions", Wire::Chat))
            .or_else(|| pick("messages", Wire::Messages))
            .or_else(|| pick("responses", Wire::Responses));
        let efforts = model
            .pointer("/capabilities/reasoning/effort")
            .and_then(|e| e.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|e| e.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let name = text(model, "display_name").or_else(|| text(model, "name"));
        models.push(CatalogModel {
            id,
            name,
            api,
            efforts,
            tools: None,
            vision: None,
            context: None,
            #[cfg(feature = "desktop")]
            cursor: None,
            #[cfg(feature = "desktop")]
            agent: None,
        });
    }
    Ok(models)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsent<'a> {
    NoEffort(&'a str),
    CommandOnly(&'a str),
    NoModel(&'a str),
}

impl Unsent<'_> {
    pub fn headline(self) -> String {
        match self {
            Self::NoEffort(model) => say!(
                "{model} は effort を指定できません。effort を「標準」にしてください",
                model
            ),
            Self::CommandOnly(name) => say!("{name} は ACP のコマンドで呼び出します", name),
            Self::NoModel(name) => say!("{name} のモデルを選んでください", name),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        crate::brief(error) == self.headline()
    }
}

pub fn opencode_endpoint(
    catalog: &[CatalogModel],
    model: &str,
    effort: Effort,
    key: &str,
    session: &str,
) -> Result<Endpoint, String> {
    let entry = catalog.iter().find(|m| m.id == model).ok_or_else(|| {
        say!("{model} というモデルは、OpenCode のモデルの一覧にありません。モデルの名前を確認してください", model)
    })?;
    let (wire, base) = entry.api.clone().ok_or_else(|| {
        say!("{model} は、このアプリから呼び出せる形式の API がありません。ほかのモデルを選んでください", model)
    })?;
    if let Some(effort) = effort.wire() {
        if !entry.efforts.iter().any(|e| e == effort) {
            return Err(if entry.efforts.is_empty() {
                Unsent::NoEffort(model).headline()
            } else {
                say!(
                    "{model} で選べる effort は {efforts} です。effort を選び直してください",
                    efforts = entry.efforts.join(" / "),
                    model
                )
            });
        }
    }
    let mut headers = vec![
        ("authorization", format!("Bearer {key}")),
        ("x-opencode-session", session.to_owned()),
    ];
    let path = match wire {
        Wire::Messages => {
            headers.push(("anthropic-version", ANTHROPIC_VERSION_COMPAT.into()));
            "messages"
        }
        Wire::Responses => "responses",
        _ => "chat/completions",
    };
    Ok(Endpoint {
        wire,
        url: format!("{}/{path}", base.trim_end_matches('/')),
        headers,
        fallbacks: false,
        prefix_ttl: None,
        plan: false,
        speed: Default::default(),
    })
}

pub fn endpoint(provider: Provider, model: &str, key: &str) -> Result<Endpoint, String> {
    match provider {
        Provider::Claude => {
            let fallbacks = claude_has_fallbacks(model);
            let mut headers = vec![
                ("x-api-key", key.to_owned()),
                ("anthropic-version", ANTHROPIC_VERSION.into()),
            ];
            if fallbacks {
                headers.push(("anthropic-beta", FALLBACK_BETA.into()));
            }
            Ok(Endpoint {
                wire: Wire::Messages,
                // https://platform.claude.com/docs/en/api/messages/create
                url: "https://api.anthropic.com/v1/messages".into(),
                headers,
                fallbacks,
                prefix_ttl: Some(PREFIX_TTL),
                plan: false,
                speed: Default::default(),
            })
        }
        Provider::OpenAi => Ok(Endpoint {
            wire: Wire::Responses,
            // https://developers.openai.com/api/reference/resources/responses/methods/create
            url: "https://api.openai.com/v1/responses".into(),
            headers: vec![("authorization", format!("Bearer {key}"))],
            fallbacks: false,
            prefix_ttl: None,
            plan: false,
            speed: Default::default(),
        }),
        Provider::ChatGpt => Err(say!("ChatGPT にサインインしてください").into()),
        Provider::OpenCode | Provider::OpenCodeGo => {
            Err(say!("OpenCode の送り先は、モデルの一覧から決めます").into())
        }
        Provider::Cursor => Err(say!("Grok Build は CLI（agent コマンド）で呼び出します").into()),
        Provider::GrokBuild => Err(say!("Grok Build にサインインしてください").into()),
        Provider::Local => Err(say!("ローカル AI の送り先は、サーバーから決めます").into()),
        Provider::Compat(compat) => {
            if compat.base.is_empty() {
                return Err(say!(
                    "{name} の URL が入っていません。「設定」の「名前と接続先」に入れてください",
                    name = compat.name
                ));
            }
            let (wire, url) = match compat.shape {
                Shape::OpenAi => (Wire::Chat, format!("{}/chat/completions", compat.base)),
                Shape::Claude => (Wire::Messages, format!("{}/messages", compat.base)),
                Shape::Gemini => {
                    let model = model.strip_prefix("models/").unwrap_or(model);
                    (
                        Wire::Gemini,
                        format!("{}/models/{model}:generateContent", compat.base),
                    )
                }
                Shape::Acp => return Err(Unsent::CommandOnly(compat.name).headline()),
            };
            if model.is_empty() {
                return Err(Unsent::NoModel(compat.name).headline());
            }
            Ok(Endpoint {
                wire,
                url,
                headers: compat.shape.headers(key),
                fallbacks: false,
                prefix_ttl: None,
                plan: false,
                speed: Default::default(),
            })
        }
    }
}

pub fn parse_models(response: &serde_json::Value) -> Result<Vec<(String, Option<String>)>, String> {
    let data = response
        .get("data")
        .and_then(|d| d.as_array())
        .ok_or(say!("モデルの一覧に data がありません"))?;
    let text =
        |v: &serde_json::Value, key: &str| v.get(key).and_then(|s| s.as_str()).map(str::to_owned);
    Ok(data
        .iter()
        .filter_map(|m| {
            let id = text(m, "id")?;
            let name = text(m, "display_name")
                .or_else(|| text(m, "name"))
                .or_else(|| id.strip_prefix("models/").map(str::to_owned));
            Some((id, name))
        })
        .collect())
}

pub fn parse_gemini_models(
    response: &serde_json::Value,
) -> Result<Vec<(String, Option<String>)>, String> {
    let models = response
        .get("models")
        .and_then(|m| m.as_array())
        .ok_or(say!("モデルの一覧に models がありません"))?;
    Ok(models
        .iter()
        .filter(|m| {
            m.get("supportedGenerationMethods")
                .and_then(|l| l.as_array())
                .is_none_or(|l| l.iter().any(|x| x == "generateContent"))
        })
        .filter_map(|m| {
            let name = m.get("name")?.as_str()?;
            Some((
                name.strip_prefix("models/").unwrap_or(name).to_owned(),
                m.get("displayName")
                    .and_then(|n| n.as_str())
                    .map(str::to_owned),
            ))
        })
        .collect())
}

pub(crate) fn signed_out_text(name: &str) -> String {
    say!(
        "{name} にサインインしていません。ターミナルで {app} を開いてサインインしてください",
        name = name,
        app = name
    )
}

pub fn signed_out_agent(error: &str) -> Option<&'static Compat> {
    let shown: Vec<_> = malakt_words::languages()
        .iter()
        .map(|language| malakt_words::asked(Some(&language.code)))
        .collect();
    Compat::AGENTS.iter().find(|agent| {
        shown
            .iter()
            .any(|&shown| malakt_words::showing(shown, || signed_out_text(agent.name)) == error)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_sign_in_is_known_by_its_message_until_the_agent_answers() {
        let agent = &Compat::AGENTS[0];
        assert_eq!(signed_out_agent(&signed_out_text(agent.name)), Some(agent));
        assert_eq!(signed_out_agent("q7xk2mvp"), None);
    }

    #[test]
    fn a_refused_sign_in_is_known_after_the_display_language_changes() {
        let agent = &Compat::AGENTS[0];
        let english = malakt_words::within(malakt_words::Lang::En, || signed_out_text(agent.name));
        assert_ne!(english, signed_out_text(agent.name));
        assert_eq!(signed_out_agent(&english), Some(agent));
    }

    #[test]
    fn a_custom_service_can_follow_claude_or_gemini() {
        let claude = Compat::custom(1, "c", "https://c.example/v1/messages", Shape::Claude);
        let sent = endpoint(Provider::Compat(claude), "claude-x", "k").unwrap();
        assert_eq!(sent.wire, Wire::Messages);
        assert_eq!(sent.url, "https://c.example/v1/messages");
        assert_eq!(
            sent.headers,
            vec![
                ("anthropic-version", "2023-06-01".to_owned()),
                ("x-api-key", "k".to_owned())
            ]
        );
        assert!(!sent.fallbacks && sent.prefix_ttl.is_none());
        assert_eq!(claude.models_request("").0, "https://c.example/v1/models");
        assert!(Provider::Compat(claude).supports_effort());

        let gemini = Compat::custom(2, "g", "https://g.example/v1beta/", Shape::Gemini);
        let sent = endpoint(Provider::Compat(gemini), "models/gemini-x", "k").unwrap();
        assert_eq!(sent.wire, Wire::Gemini);
        assert_eq!(
            sent.url,
            "https://g.example/v1beta/models/gemini-x:generateContent"
        );
        assert_eq!(sent.headers, vec![("x-goog-api-key", "k".to_owned())]);
        assert!(!Provider::Compat(gemini).supports_effort());
        let (url, headers) = gemini.models_request("");
        assert_eq!(url, "https://g.example/v1beta/models?pageSize=1000");
        assert!(headers.is_empty());
        let models = gemini
            .parse_models(&serde_json::json!({"models": [
                {"name": "models/gemini-x", "displayName": "Gemini X",
                 "supportedGenerationMethods": ["generateContent", "countTokens"]},
                {"name": "models/embed-1", "supportedGenerationMethods": ["embedContent"]},
                {"name": "models/plain"},
            ]}))
            .unwrap();
        assert_eq!(
            models,
            [
                ("gemini-x".to_owned(), Some("Gemini X".to_owned())),
                ("plain".to_owned(), None)
            ]
        );
        assert!(gemini
            .parse_models(&serde_json::json!({"data": []}))
            .is_err());
        for shape in Shape::ALL {
            assert_eq!(Shape::parse(shape.as_str()), Some(shape));
        }
    }

    #[test]
    fn compatible_services_share_one_shape() {
        let gemini = Provider::parse("gemini").unwrap();
        let sent = endpoint(gemini, "gemini-4-neon", "k").unwrap();
        assert_eq!(sent.wire, Wire::Chat);
        assert_eq!(
            sent.url,
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );
        assert_eq!(sent.headers, vec![("authorization", "Bearer k".into())]);
        assert!(gemini.needs_key() && !gemini.is_custom());
        let error = endpoint(gemini, "", "k").unwrap_err();
        let name = gemini.compat().unwrap().name;
        assert!(Unsent::NoModel(name).shows(&error), "{error}");

        let custom = Provider::Compat(Compat::custom(
            3,
            " で聞くとそ ",
            " http://localhost:4000/v1/chat/completions/ ",
            Shape::OpenAi,
        ));
        assert_eq!(custom.as_str(), "custom-3");
        assert_eq!(custom.label(), "で聞くとそ");
        assert!(custom.is_custom() && !custom.needs_key());
        let sent = endpoint(custom, "m", "").unwrap();
        assert_eq!(sent.url, "http://localhost:4000/v1/chat/completions");
        assert!(sent.headers.is_empty());
        assert_eq!(Provider::parse("custom-3"), None);
        let empty = Provider::Compat(Compat::custom(4, "x", "", Shape::OpenAi));
        assert!(endpoint(empty, "m", "").unwrap_err().contains("URL"));
    }

    #[test]
    fn openai_shaped_model_lists_are_read() {
        let models = parse_models(&serde_json::json!({"data": [
            {"id": "models/gemini-4-neon", "display_name": "Gemini 4 Neon"},
            {"id": "models/bare"},
            {"id": "grok-4.7", "name": "Grok 4.7"},
            {"id": "plain"},
            {"object": "model"},
        ]}))
        .unwrap();
        assert_eq!(
            models,
            [
                (
                    "models/gemini-4-neon".to_owned(),
                    Some("Gemini 4 Neon".to_owned())
                ),
                ("models/bare".to_owned(), Some("bare".to_owned())),
                ("grok-4.7".to_owned(), Some("Grok 4.7".to_owned())),
                ("plain".to_owned(), None),
            ]
        );
        assert!(parse_models(&serde_json::json!({"error": "x"})).is_err());
    }

    #[test]
    fn model_ids_become_readable_names() {
        assert_eq!(display_name("claude-opus-5-5"), "Claude Opus 5.5");
        assert_eq!(display_name("claude-fable-5-2"), "Claude Fable 5.2");
        assert_eq!(display_name("claude-opus-5"), "Claude Opus 5");
        assert_eq!(
            display_name("claude-haiku-4-5-20251001"),
            "Claude Haiku 4.5"
        );
        assert_eq!(display_name("glm-5.3"), "glm-5.3");
        assert_eq!(display_name(""), "");
    }

    #[test]
    fn the_catalog_name_is_read() {
        let models = parse_catalog(&serde_json::json!({"data": [
            {"id": "glm-5.3", "name": "GLM 5.3"},
            {"id": "kimi-k3"},
        ]}))
        .unwrap();
        assert_eq!(models[0].name.as_deref(), Some("GLM 5.3"));
        assert_eq!(models[1].name, None);
    }

    #[test]
    fn names_round_trip() {
        for p in Provider::ALL {
            assert_eq!(Provider::parse(p.as_str()), Some(p));
        }
        assert_eq!(Provider::parse("bard"), None);
        for e in Effort::ALL {
            assert_eq!(Effort::parse(e.as_str()), Some(e));
            assert_eq!(Effort::read(e.as_str()), e);
        }
        assert_eq!(Effort::read(""), Effort::Default);
        assert_eq!(Effort::Default.wire(), None);
        assert_eq!(Effort::XHigh.wire(), Some("xhigh"));
    }

    #[test]
    fn each_service_gets_its_own_endpoint_and_auth() {
        let claude = endpoint(Provider::Claude, "claude-opus-5-6", "k").unwrap();
        assert_eq!(claude.wire, Wire::Messages);
        assert_eq!(claude.url, "https://api.anthropic.com/v1/messages");
        assert!(claude.headers.contains(&("x-api-key", "k".into())));
        assert!(claude
            .headers
            .contains(&("anthropic-version", "2026-10-21".into())));
        assert!(claude.fallbacks);
        assert!(claude
            .headers
            .contains(&("anthropic-beta", "server-side-fallback-2026-07-01".into())));
        let haiku = endpoint(Provider::Claude, "claude-haiku-5-5", "k").unwrap();
        assert!(!haiku.fallbacks);
        assert_eq!(claude.prefix_ttl, Some("1h"));
        assert_eq!(haiku.prefix_ttl, Some("1h"));
        assert!(!haiku
            .headers
            .iter()
            .any(|(name, _)| *name == "anthropic-beta"));

        let openai = endpoint(Provider::OpenAi, "gpt-6.2-sol", "k").unwrap();
        assert_eq!(openai.wire, Wire::Responses);
        assert_eq!(openai.url, "https://api.openai.com/v1/responses");
        assert!(!openai.plan);
        assert_eq!(openai.headers, vec![("authorization", "Bearer k".into())]);

        assert!(endpoint(Provider::Cursor, "", "k").is_err());
        assert!(endpoint(Provider::OpenCodeGo, "glm-5.3", "k").is_err());
        assert!(endpoint(Provider::ChatGpt, "gpt-6.2-sol", "k").is_err());
    }

    fn catalog() -> Vec<CatalogModel> {
        parse_catalog(&serde_json::json!({"object": "list", "data": [
            {"id": "glm-5.3", "type": "chat", "recommended_api": "chat-completions",
             "capabilities": {"reasoning": {"supported": true, "effort": ["low", "high", "max"]}},
             "api": {"chat-completions": {"base_url": "https://opencode.ai/inference/go/openai/v1"}}},
            {"id": "claude-haiku-5-5", "type": "chat", "recommended_api": "messages",
             "capabilities": {"reasoning": {"effort": ["low", "medium"]}},
             "api": {"messages": {"base_url": "https://opencode.ai/inference/go/anthropic/v1"}}},
            {"id": "gpt-6-luna", "type": "chat", "recommended_api": "responses",
             "api": {"responses": {"base_url": "https://opencode.ai/inference/go/openai/v1/"}}},
            {"id": "gemini-4-argon", "type": "chat", "recommended_api": "interactions",
             "api": {"interactions": {"base_url": "https://opencode.ai/inference/go/google/v1beta"}}},
            {"id": "both", "recommended_api": "interactions",
             "api": {"interactions": {"base_url": "x"}, "messages": {"base_url": "https://m"}}},
            {"id": "text-embedding-3-small", "type": "embedding"},
        ]}))
        .unwrap()
    }

    #[test]
    fn the_catalog_keeps_chat_models_with_their_api_and_efforts() {
        let catalog = catalog();
        let ids: Vec<_> = catalog.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "glm-5.3",
                "claude-haiku-5-5",
                "gpt-6-luna",
                "gemini-4-argon",
                "both"
            ]
        );
        assert_eq!(catalog[0].efforts, ["low", "high", "max"]);
        assert!(catalog[2].efforts.is_empty());
        assert_eq!(catalog[3].api, None);
        assert_eq!(catalog[4].api, Some((Wire::Messages, "https://m".into())));
        assert!(parse_catalog(&serde_json::json!({"error": "x"})).is_err());
    }

    #[test]
    fn opencode_routes_by_the_catalog() {
        let catalog = catalog();
        let route = |model, effort| opencode_endpoint(&catalog, model, effort, "k", "s1");
        let chat = route("glm-5.3", Effort::High).unwrap();
        assert_eq!(chat.wire, Wire::Chat);
        assert_eq!(
            chat.url,
            "https://opencode.ai/inference/go/openai/v1/chat/completions"
        );
        assert!(chat.headers.contains(&("authorization", "Bearer k".into())));
        assert!(chat.headers.contains(&("x-opencode-session", "s1".into())));
        assert!(!chat.fallbacks);

        let messages = route("claude-haiku-5-5", Effort::Default).unwrap();
        assert_eq!(messages.wire, Wire::Messages);
        assert_eq!(messages.prefix_ttl, None);
        assert_eq!(
            messages.url,
            "https://opencode.ai/inference/go/anthropic/v1/messages"
        );
        assert!(messages
            .headers
            .iter()
            .any(|(name, _)| *name == "anthropic-version"));

        let responses = route("gpt-6-luna", Effort::Default).unwrap();
        assert_eq!(responses.wire, Wire::Responses);
        assert_eq!(
            responses.url,
            "https://opencode.ai/inference/go/openai/v1/responses"
        );
    }

    #[test]
    fn opencode_refuses_what_the_model_cannot_do() {
        let catalog = catalog();
        let fail =
            |model, effort| opencode_endpoint(&catalog, model, effort, "k", "s").unwrap_err();
        assert!(fail("kimi-k9", Effort::Default).contains("kimi-k9"));
        assert!(fail("gemini-4-argon", Effort::Default).contains("gemini-4-argon"));
        assert!(fail("glm-5.3", Effort::Medium).contains("low / high / max"));
        let error = fail("gpt-6-luna", Effort::Low);
        assert!(Unsent::NoEffort("gpt-6-luna").shows(&error), "{error}");
    }

    #[test]
    fn every_service_has_a_label_a_key_variable_and_its_models() {
        let rows: Vec<(&str, &str, &str, &str)> = Provider::ALL
            .iter()
            .map(|p| (p.as_str(), p.label(), p.env_var(), p.default_model()))
            .collect();
        assert_eq!(
            rows,
            [
                ("claude", "Claude", "ANTHROPIC_API_KEY", "claude-opus-5-6"),
                ("chatgpt", "ChatGPT", "", "gpt-6.3-astra"),
                ("openai", "ChatGPT", "OPENAI_API_KEY", "gpt-6.3-astra"),
                (
                    "opencode",
                    "OpenCode",
                    "OPENCODE_API_KEY",
                    "claude-sonnet-5-6"
                ),
                ("opencode-go", "OpenCode Go", "OPENCODE_API_KEY", "glm-5.4"),
                ("cursor", "Grok Build", "CURSOR_API_KEY", ""),
                ("grok-build", "Grok Build", "", ""),
                ("local", "ローカル AI", "LOCAL_AI_API_KEY", ""),
                ("gemini", "Gemini", "GEMINI_API_KEY", ""),
                ("openrouter", "OpenRouter", "OPENROUTER_API_KEY", ""),
                ("xai", "xAI", "XAI_API_KEY", ""),
                ("deepseek", "DeepSeek", "DEEPSEEK_API_KEY", ""),
                ("groq", "Groq", "GROQ_API_KEY", ""),
                ("mistral", "Mistral", "MISTRAL_API_KEY", ""),
                ("acp-claude", "Claude Code", "", ""),
                ("acp-codex", "Codex", "", ""),
                ("acp-agy", "Antigravity", "", ""),
                ("acp-copilot", "GitHub Copilot", "", ""),
                ("acp-cursor", "Grok Build (Unified)", "", ""),
                ("acp-grok-v1", "Grok Build (v1)", "", ""),
                ("acp-opencode", "OpenCode", "", ""),
                ("acp-goose", "goose", "", ""),
                ("acp-qwen", "Qwen Code", "", ""),
                ("acp-pi", "pi", "", ""),
                ("acp-muse", "Muse Code", "", ""),
            ]
        );
        assert_eq!(Provider::Claude.models().len(), 4);
        assert_eq!(Provider::OpenAi.models().len(), 4);
        assert_eq!(Provider::OpenCode.models().len(), 5);
        assert_eq!(Provider::OpenCodeGo.models().len(), 6);
        assert!(Provider::Cursor.models().is_empty());
    }

    #[test]
    fn recommended_models_take_the_newest_listed_release_of_each_preset() {
        let none: [&str; 0] = [];
        assert_eq!(
            Provider::OpenAi.recommended(&none),
            Provider::OpenAi.models()
        );
        assert_eq!(
            Provider::OpenAi.recommended(&[
                "gpt-5.6-luna",
                "gpt-6-astra",
                "gpt-6.4-astra",
                "gpt-6.4-astra-mini",
                "gpt-6.4-astra-2027-01-20",
                "gpt-6.1-sol",
                "gpt-7-terra",
            ]),
            ["gpt-6.4-astra", "gpt-6.2-sol", "gpt-7-terra", "gpt-6-luna"]
        );
        assert_eq!(
            Provider::Claude.recommended(&[
                "claude-opus-5-5",
                "claude-opus-5-7",
                "claude-opus-5-7-20270301",
                "claude-sonnet-5-5",
            ]),
            [
                "claude-opus-5-7",
                "claude-fable-5-2",
                "claude-sonnet-5-6",
                "claude-haiku-5-5"
            ]
        );
        assert_eq!(
            Provider::OpenCode.recommended(&["big-pickle-2", "kimi-k3.2-pro"]),
            [
                "claude-sonnet-5-6",
                "gpt-6.2-sol",
                "kimi-k3.2-pro",
                "glm-5.3",
                "big-pickle"
            ]
        );
    }

    #[test]
    fn cursor_recommends_the_newest_listed_release_of_its_presets_in_order() {
        let acp = Provider::parse("acp-cursor").unwrap();
        let listed = [
            "composer-2.5",
            "composer-2.5-fast",
            "claude-fable-5-2",
            "claude-opus-5-5",
            "claude-opus-5-6",
            "gemini-4-neon",
            "gpt-6.2-sol",
            "gpt-6.3-sol",
            "grok-4.6",
            "grok-4.7",
        ];
        for cursor in [Provider::Cursor, acp] {
            assert_eq!(
                cursor.recommended(&listed),
                [
                    "grok-4.7",
                    "gemini-4-neon",
                    "claude-opus-5-6",
                    "gpt-6.3-sol",
                    "composer-2.5"
                ]
            );
            assert_eq!(
                cursor.recommended(&["grok-4.6", "composer-3"]),
                ["grok-4.6", "composer-3"]
            );
            assert!(cursor.recommended::<&str>(&[]).is_empty());
        }
    }

    #[test]
    fn a_chatgpt_plan_recommends_the_newest_of_what_it_offers() {
        assert_eq!(
            Provider::ChatGpt.recommended::<&str>(&[]),
            Provider::ChatGpt.models()
        );
        assert_eq!(
            Provider::ChatGpt.recommended(&[
                "gpt-6.1-astra",
                "gpt-6.2-astra",
                "gpt-6.3-sol",
                "gpt-6-luna"
            ]),
            ["gpt-6.2-astra", "gpt-6.3-sol", "gpt-6-luna"]
        );
    }

    #[test]
    fn newer_claude_releases_keep_the_server_side_fallback() {
        for model in [
            "claude-opus-5",
            "claude-opus-5-5",
            "claude-opus-5-6",
            "claude-opus-6",
            "claude-sonnet-5-5",
            "claude-sonnet-5-6",
            "claude-sonnet-5-7",
            "claude-fable-5-1",
            "claude-fable-5-2",
        ] {
            assert!(claude_has_fallbacks(model), "{model}");
        }
        for model in [
            "claude-opus-4-8",
            "claude-sonnet-5",
            "claude-fable-5",
            "claude-haiku-5-5",
        ] {
            assert!(!claude_has_fallbacks(model), "{model}");
        }
    }

    #[test]
    fn only_opencode_reads_its_models_from_a_catalog() {
        assert_eq!(
            Provider::OpenCode.catalog_url(),
            Some("https://opencode.ai/inference/v1/models")
        );
        assert_eq!(
            Provider::OpenCodeGo.catalog_url(),
            Some("https://opencode.ai/inference/go/v1/models")
        );
        for p in [
            Provider::Claude,
            Provider::OpenAi,
            Provider::Cursor,
            Provider::Local,
        ] {
            assert_eq!(p.catalog_url(), None, "{}", p.as_str());
        }
    }

    #[test]
    fn services_are_grouped_by_how_they_are_paid_for() {
        let of = |id: &str| Provider::parse(id).unwrap();
        let rows: Vec<(&str, Access, String)> = [
            "claude",
            "chatgpt",
            "openai",
            "opencode-go",
            "cursor",
            "grok-build",
            "local",
            "gemini",
            "acp-claude",
        ]
        .iter()
        .map(|id| (*id, of(id).access(), of(id).full_label()))
        .collect();
        assert_eq!(
            rows,
            [
                ("claude", Access::Api, "Claude　API".to_owned()),
                ("chatgpt", Access::Plan, "ChatGPT　サブスク".to_owned()),
                ("openai", Access::Api, "ChatGPT　API".to_owned()),
                ("opencode-go", Access::Api, "OpenCode Go　API".to_owned()),
                ("cursor", Access::Api, "Grok Build　API".to_owned()),
                (
                    "grok-build",
                    Access::Plan,
                    "Grok Build　サブスク".to_owned()
                ),
                ("local", Access::Local, "ローカル AI".to_owned()),
                ("gemini", Access::Api, "Gemini　API".to_owned()),
                ("acp-claude", Access::Acp, "Claude Code　ACP".to_owned()),
            ]
        );
        let groups: Vec<(&str, &str, &str, String)> = Access::ALL
            .iter()
            .map(|a| (a.group(), a.badge(), a.icon(), a.tint()))
            .collect();
        assert_eq!(
            groups,
            [
                (
                    "サブスクリプション",
                    "サブスク",
                    "credit-card",
                    "#0b8e21".to_owned()
                ),
                (
                    "ACP エージェント",
                    "ACP",
                    "square-terminal",
                    "#e90c0c".to_owned()
                ),
                ("API", "API", "key-round", "#0a54ff".to_owned()),
                ("ローカル", "ローカル", "monitor", "#666666".to_owned()),
            ]
        );
    }

    #[test]
    fn agents_run_by_npx_ask_for_the_latest_version() {
        let packages: Vec<&str> = Compat::AGENTS
            .iter()
            .filter_map(|agent| agent.base.strip_prefix("npx -y "))
            .map(|rest| rest.split(' ').next().unwrap())
            .collect();
        assert_eq!(packages.len(), 4);
        for package in packages {
            assert!(package.ends_with("@latest"), "{package}");
        }
    }

    #[test]
    fn acp_agents_run_a_command_without_a_key() {
        let agents: Vec<Provider> = Provider::ALL.into_iter().filter(|p| p.is_agent()).collect();
        assert_eq!(agents.len(), Compat::AGENTS.len());
        for agent in &agents {
            assert!(!agent.needs_key() && agent.runs_cli() && agent.supports_effort());
            let error = endpoint(*agent, "", "").unwrap_err();
            let name = agent.compat().unwrap().name;
            assert!(Unsent::CommandOnly(name).shows(&error), "{error}");
        }
        assert!(Provider::Cursor.runs_cli() && !Provider::Claude.runs_cli());
        let custom = Provider::Compat(Compat::custom(
            3,
            "q7xk2mvp",
            " y9fz3wqd --acp/messages/ ",
            Shape::Acp,
        ));
        assert!(custom.is_agent() && custom.is_custom() && !custom.needs_key());
        assert_eq!(custom.compat().unwrap().base, "y9fz3wqd --acp/messages/");
        assert_eq!(custom.access(), Access::Acp);
        assert_eq!(Shape::Acp.target_label(), "コマンド");
        assert_eq!(Shape::OpenAi.target_label(), "ベース URL");
        let saved = serde_json::to_value(custom).unwrap();
        let read: Provider = serde_json::from_value(saved).unwrap();
        assert_eq!(read.compat().unwrap().shape, Shape::Acp);
        assert_eq!(read.compat().unwrap().base, "y9fz3wqd --acp/messages/");
    }

    #[test]
    fn efforts_and_shapes_have_labels() {
        let efforts: Vec<&str> = Effort::ALL.iter().map(|e| e.label()).collect();
        assert_eq!(efforts, ["標準", "low", "medium", "high", "xhigh", "max"]);
        let shapes: Vec<(&str, &str)> = Shape::ALL
            .iter()
            .map(|s| (s.label(), s.example()))
            .collect();
        assert_eq!(
            shapes,
            [
                ("OpenAI 互換", "https://example.com/v1"),
                ("Claude 互換", "https://example.com/v1"),
                ("Gemini 互換", "https://example.com/v1beta"),
                ("ACP", "npx -y @agentclientprotocol/claude-agent-acp@latest"),
            ]
        );
        assert!(Provider::Claude.supports_effort());
        assert!(!Provider::Cursor.supports_effort());
    }

    #[test]
    fn built_in_services_are_saved_by_their_name() {
        for p in Provider::ALL {
            let saved = serde_json::to_value(p).unwrap();
            assert_eq!(saved, serde_json::json!(p.as_str()));
            assert_eq!(serde_json::from_value::<Provider>(saved).unwrap(), p);
        }
    }

    #[test]
    fn custom_services_are_saved_with_their_name_url_and_shape() {
        let custom = Provider::Compat(Compat::custom_cached(
            7,
            "k2ujq9rw",
            "https://k2ujq9rw.example/v1beta/",
            Shape::Gemini,
        ));
        let saved = serde_json::to_value(custom).unwrap();
        assert_eq!(
            saved,
            serde_json::json!({
                "n": 7,
                "name": "k2ujq9rw",
                "url": "https://k2ujq9rw.example/v1beta",
                "api": "gemini",
            })
        );
        let read: Provider = serde_json::from_value(saved).unwrap();
        assert_eq!(read, custom);
        assert!(std::ptr::eq(
            read.compat().unwrap(),
            custom.compat().unwrap()
        ));
        assert_eq!(read.compat().unwrap().number(), Some(7));
    }

    #[test]
    fn a_cached_custom_service_is_made_once_per_name_url_and_shape() {
        let first =
            Compat::custom_cached(8, "m3pxe5tv", "https://m3pxe5tv.example/v1", Shape::OpenAi);
        let again = Compat::custom_cached(
            8,
            " m3pxe5tv ",
            "https://m3pxe5tv.example/v1/",
            Shape::OpenAi,
        );
        assert!(std::ptr::eq(first, again));
        let renamed =
            Compat::custom_cached(8, "w6dh0zqa", "https://m3pxe5tv.example/v1", Shape::OpenAi);
        assert!(!std::ptr::eq(first, renamed));
        assert_eq!(renamed.name, "w6dh0zqa");
        assert_eq!(first, renamed);
        let mut seen = std::collections::HashSet::new();
        seen.insert(Provider::Compat(first));
        assert!(seen.contains(&Provider::Compat(renamed)));
    }

    #[test]
    fn openai_shaped_custom_services_read_the_data_list() {
        let custom = Compat::custom(9, "v8tn2kcl", "https://v8tn2kcl.example/v1", Shape::OpenAi);
        let models = custom
            .parse_models(&serde_json::json!({"data": [{"id": "v8tn2kcl-a"}]}))
            .unwrap();
        assert_eq!(models, vec![("v8tn2kcl-a".to_owned(), None)]);
    }
}
