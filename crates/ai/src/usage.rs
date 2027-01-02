use malakt_words::say;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use malakt_core::ai_usage::{Spent, UsageRow};
use malakt_core::Store;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::gauge::Plan;
use crate::provider::{Provider, Wire};

// https://models.dev/
pub const PRICES_URL: &str = "https://models.dev/api.json";
// https://learn.chatgpt.com/docs/pricing
pub const CODEX_PAGE: &str = "https://chatgpt.com/codex/settings/usage";
// https://forum.cursor.com/t/why-i-cannot-see-anything-on-menu/164142/5
pub const CURSOR_PAGE: &str = "https://cursor.com/dashboard/billing";
// https://opencode.ai/docs/console/go/
pub const GO_PAGE: &str = "https://opencode.ai/console";
// https://opencode.ai/docs/console/go/
pub const GO_USAGE_URL: &str = "https://opencode.ai/inference/go/v1/usage";
// https://code.claude.com/docs/en/costs
pub const CLAUDE_PAGE: &str = "https://claude.ai/settings/usage";
// https://docs.grok.com/build/agents-window/help/models-and-usage/usage-limits
pub const GROK_PAGE: &str = "https://grok.com/dashboard/usage";
// https://antigravity.google/docs/cli/reference/
pub const AGY_PAGE: &str = "https://antigravity.google";
// https://antigravity.google/docs/cli/commands/usage/
pub const AGY_USAGE: &str = "agy usage --json";
// https://dev.meta.ai/docs/muse-code/auth
pub const MUSE_PAGE: &str = "https://dev.meta.ai/usage";
pub const MUSE_USAGE: &str = "muse usage --json";
const MUSE_WINDOW_MINUTES: i64 = 300;
pub type GetDyn<'a> = dyn Fn(&str, &[(&'static str, String)]) -> Result<String, String> + 'a;

pub fn asks_usage(provider: Provider) -> bool {
    match provider {
        Provider::OpenCode => true,
        Provider::Compat(compat) => !compat.is_custom() && compat.id != "mistral",
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cost: Option<f64>,
}

fn count(value: &Value, path: &[&str]) -> u64 {
    path.iter()
        .try_fold(value, |v, key| v.get(key))
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

pub fn tokens(wire: Wire, response: &Value) -> Option<Tokens> {
    let (usage, found) = match wire {
        Wire::Gemini => {
            let usage = response.get("usageMetadata")?;
            let input = count(usage, &["promptTokenCount"]);
            let cached = count(usage, &["cachedContentTokenCount"]);
            let output =
                count(usage, &["candidatesTokenCount"]) + count(usage, &["thoughtsTokenCount"]);
            (
                usage,
                Tokens {
                    input: input.saturating_sub(cached),
                    output,
                    cache_read: cached,
                    ..Tokens::default()
                },
            )
        }
        Wire::Messages => {
            let usage = response.get("usage")?;
            (
                usage,
                Tokens {
                    input: count(usage, &["input_tokens"]),
                    output: count(usage, &["output_tokens"]),
                    cache_read: count(usage, &["cache_read_input_tokens"]),
                    cache_write: count(usage, &["cache_creation_input_tokens"]),
                    cost: None,
                },
            )
        }
        Wire::Chat => {
            let usage = response.get("usage")?;
            let prompt = count(usage, &["prompt_tokens"]);
            let cached = match usage.get("prompt_cache_hit_tokens") {
                Some(hit) => hit.as_u64().unwrap_or(0),
                None => count(usage, &["prompt_tokens_details", "cached_tokens"]),
            };
            let written = count(usage, &["prompt_tokens_details", "cache_write_tokens"]);
            (
                usage,
                Tokens {
                    input: prompt.saturating_sub(cached + written),
                    output: count(usage, &["completion_tokens"]),
                    cache_read: cached,
                    cache_write: written,
                    cost: None,
                },
            )
        }
        Wire::Responses => {
            let usage = response.get("usage")?;
            let input = count(usage, &["input_tokens"]);
            let cached = count(usage, &["input_tokens_details", "cached_tokens"]);
            let written = count(usage, &["input_tokens_details", "cache_write_tokens"]);
            (
                usage,
                Tokens {
                    input: input.saturating_sub(cached + written),
                    output: count(usage, &["output_tokens"]),
                    cache_read: cached,
                    cache_write: written,
                    ..Tokens::default()
                },
            )
        }
        Wire::Cursor | Wire::Ollama => return None,
    };
    let cost = usage.get("cost").and_then(Value::as_f64);
    let tokens = Tokens { cost, ..found };
    (tokens.input + tokens.output + tokens.cache_read + tokens.cache_write > 0 || cost.is_some())
        .then_some(tokens)
}

pub fn price_service(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::Claude => Some("anthropic"),
        Provider::OpenAi => Some("openai"),
        Provider::OpenCode => Some("opencode"),
        Provider::Compat(compat) => match compat.id {
            "gemini" => Some("google"),
            "openrouter" => Some("openrouter"),
            "xai" => Some("xai"),
            "deepseek" => Some("deepseek"),
            "groq" => Some("groq"),
            "mistral" => Some("mistral"),
            _ => None,
        },
        Provider::ChatGpt
        | Provider::OpenCodeGo
        | Provider::Cursor
        | Provider::GrokBuild
        | Provider::Local => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
}

pub type Prices = HashMap<String, HashMap<String, Price>>;

pub fn prices(catalog: &Value, services: &[&str]) -> Prices {
    services
        .iter()
        .map(|service| {
            let models = catalog[*service]["models"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(id, model)| {
                    let cost = model.get("cost")?;
                    Some((
                        id.clone(),
                        Price {
                            input: cost.get("input")?.as_f64()?,
                            output: cost.get("output")?.as_f64()?,
                            cache_read: cost.get("cache_read").and_then(Value::as_f64),
                            cache_write: cost.get("cache_write").and_then(Value::as_f64),
                        },
                    ))
                })
                .collect();
            ((*service).to_owned(), models)
        })
        .collect()
}

pub fn price_for<'a>(prices: &'a Prices, service: &str, model: &str) -> Option<&'a Price> {
    let models = prices.get(service)?;
    let bare = model.strip_prefix("models/").unwrap_or(model);
    models
        .get(bare)
        .or_else(|| bare.rsplit_once('/').and_then(|(_, tail)| models.get(tail)))
}

pub fn sent_price(service: &str, price: Price) -> Price {
    match service {
        "anthropic" => Price {
            cache_write: Some(price.input * 2.),
            ..price
        },
        _ => price,
    }
}

pub fn cost(tokens: &Tokens, price: &Price) -> f64 {
    let per = |n: u64, rate: f64| n as f64 * rate;
    (per(tokens.input, price.input)
        + per(tokens.output, price.output)
        + per(tokens.cache_read, price.cache_read.unwrap_or(price.input))
        + per(tokens.cache_write, price.cache_write.unwrap_or(price.input)))
        / 1_000_000.
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub label: String,
    pub percent: f64,
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spend {
    pub used: f64,
    pub limit: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meter {
    pub service: String,
    pub plan: Option<String>,
    pub windows: Vec<Window>,
    pub spend: Option<Spend>,
    pub page: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<i64>,
}

impl Meter {
    pub fn peak(&self) -> f64 {
        self.windows
            .iter()
            .map(|w| w.percent)
            .fold(0., f64::max)
            .clamp(0., 100.)
    }
}

pub const GAP: Duration = Duration::from_secs(60);
pub const SETTLE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Now,
    See,
    Open,
    Retry,
}

#[derive(Debug, Clone, Default)]
pub struct Reading {
    pub meter: Option<Meter>,
    pub fault: Option<String>,
    pub note: Option<String>,
    pub at: Option<Instant>,
    pub due: Option<Instant>,
    pub loading: bool,
    pub again: bool,
}

impl Reading {
    pub fn expired(&self) -> bool {
        self.meter
            .as_ref()
            .and_then(|meter| meter.valid_until)
            .is_some_and(|at| at <= crate::gauge::now_unix())
    }

    pub fn wants(&self, how: How, now: Instant) -> bool {
        match (how, self.at) {
            (How::Now, _) => false,
            (How::Retry, _) => true,
            _ if self.loading => false,
            _ if self.expired() => true,
            (_, None) => true,
            (How::See, Some(_)) => self.due.is_some_and(|due| now >= due),
            (How::Open, Some(at)) => now.saturating_duration_since(at) >= GAP,
        }
    }

    pub fn used(&mut self, now: Instant) -> Option<Duration> {
        if self.due.is_some() {
            return None;
        }
        let wait = self.at.map_or(SETTLE, |at| {
            GAP.saturating_sub(now.saturating_duration_since(at))
                .max(SETTLE)
        });
        self.due = Some(now + wait);
        Some(wait)
    }

    pub fn begin(&mut self) -> bool {
        self.again = self.loading;
        !std::mem::replace(&mut self.loading, true)
    }

    pub fn took(
        &mut self,
        plan: Plan,
        read: Result<Meter, (String, Option<String>)>,
        now: Instant,
    ) {
        self.at = Some(now);
        self.loading = false;
        match read {
            Ok(meter) => (self.meter, self.fault, self.note) = (Some(meter), None, None),
            Err((fault, note)) => {
                if plan.needs_official_usage() {
                    self.meter = None;
                }
                (self.fault, self.note) = (Some(fault), note);
            }
        }
    }

    pub fn put_off(&mut self, now: Instant) {
        self.due = self.due.map(|due| due.max(now + GAP));
    }

    pub fn show(&self, gauge: &mut crate::gauge::Gauge, now: Instant) {
        let expires = self
            .meter
            .as_ref()
            .and_then(|meter| meter.valid_until)
            .and_then(|at| u64::try_from(at - crate::gauge::now_unix()).ok())
            .filter(|left| *left > 0);
        if self.expired() {
            gauge.meter = None;
            gauge.fault = Some(unavailable());
        } else {
            gauge.meter = self.meter.clone();
            gauge.fault = self.fault.clone();
        }
        gauge.note = self.note.clone();
        gauge.loading |= self.loading || self.at.is_none();
        let due = self
            .due
            .map(|due| due.saturating_duration_since(now).as_secs() + 1);
        gauge.again = due.into_iter().chain(expires).min();
    }
}

pub fn record(store: &Store, service: &str, model: &str, tokens: &Tokens) -> Result<(), String> {
    record_in(store, None, service, model, tokens)
}

pub fn record_in(
    store: &Store,
    chat: Option<&str>,
    service: &str,
    model: &str,
    tokens: &Tokens,
) -> Result<(), String> {
    let spent = Spent {
        input: tokens.input,
        output: tokens.output,
        cache_read: tokens.cache_read,
        cache_write: tokens.cache_write,
        reported: tokens.cost,
    };
    store
        .add_ai_usage_in(chat, &crate::gauge::today(), service, model, &spent)
        .map_err(|e| say!("API 料金を記録できませんでした: {e}", e))
}

pub fn charge(
    store: &Store,
    chat: Option<&str>,
    provider: Provider,
    model: &str,
    tokens: &Tokens,
) -> Result<(), String> {
    match crate::gauge::billing(provider, model) {
        crate::gauge::Billing::Api(service) => record_in(store, chat, service, model, tokens),
        _ => Ok(()),
    }
}

pub fn recorded(store: &Store, service: &str) -> Result<Vec<UsageRow>, String> {
    store
        .ai_usage_since(service, &crate::gauge::month_start())
        .map_err(|e| say!("API 料金の記録を読めませんでした: {e}", e))
}

pub fn ever_recorded(store: &Store, service: &str) -> Result<Vec<UsageRow>, String> {
    store
        .ai_usage_since(service, "")
        .map_err(|e| say!("API 料金の記録を読めませんでした: {e}", e))
}

pub fn recorded_in(store: &Store, chat: &str) -> Result<Vec<UsageRow>, String> {
    store
        .chat_ai_usage(chat)
        .map_err(|e| say!("API 料金の記録を読めませんでした: {e}", e))
}

pub fn window_label(minutes: i64) -> String {
    match minutes {
        10080 => say!("週間").into(),
        1440 => say!("1 日").into(),
        m if m >= 40320 => say!("月間").into(),
        m if m % 1440 == 0 => say!("{n} 日", n = m / 1440),
        m if m % 60 == 0 => say!("{n} 時間", n = m / 60),
        m => say!("{m} 分", m),
    }
}

fn plan_name(raw: &str) -> String {
    let mut chars = raw.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

pub const CODEX_ARGS: [&str; 1] = ["app-server"];

pub fn codex_requests(version: &str) -> Vec<String> {
    [
        json!({"method": "initialize", "id": 0, "params": {"clientInfo": {"name": "malakt_mahoz", "title": "Malakt Mahoz", "version": version}}}),
        json!({"method": "initialized"}),
        json!({"method": "account/read", "id": 1, "params": {}}),
        json!({"method": "account/rateLimits/read", "id": 2}),
    ]
    .iter()
    .map(Value::to_string)
    .collect()
}

pub fn codex_done(lines: &[String]) -> bool {
    let answered = |id: i64| {
        lines.iter().any(|line| {
            serde_json::from_str::<Value>(line.trim())
                .is_ok_and(|v| v.get("id") == Some(&json!(id)))
        })
    };
    answered(1) && answered(2)
}

pub fn codex_meter(lines: &[String], email: Option<&str>) -> Result<Meter, String> {
    let replies: Vec<Value> = lines
        .iter()
        .filter_map(|line| serde_json::from_str(line.trim()).ok())
        .collect();
    let reply = |id: i64| replies.iter().find(|v| v.get("id") == Some(&json!(id)));
    let failed = |v: &Value| v.get("error").is_some();
    let account = reply(1).ok_or(say!("codex のアカウントの応答がありません"))?;
    if failed(account) {
        return Err(say!("codex のアカウントを読めません").into());
    }
    let account = &account["result"]["account"];
    if account["type"] != "chatgpt" {
        return Err(
            say!("codex が ChatGPT 未ログインです。codex login でログインしてください").into(),
        );
    }
    if let (Some(signed), Some(codex)) = (email, account["email"].as_str()) {
        if !signed.eq_ignore_ascii_case(codex) {
            return Err(say!(
                "codex のログインが別のアカウントです（{codex}）",
                codex
            ));
        }
    }
    let limits = reply(2).ok_or(say!("codex の使用量の応答がありません"))?;
    if failed(limits) {
        return Err(say!("codex の使用量を読めません").into());
    }
    let snapshot = &limits["result"]["rateLimits"];
    let windows = ["primary", "secondary"]
        .iter()
        .filter_map(|key| {
            let w = snapshot.get(*key).filter(|w| w.is_object())?;
            Some(Window {
                label: w["windowDurationMins"]
                    .as_i64()
                    .map_or_else(|| say!("上限").into(), window_label),
                percent: w["usedPercent"].as_f64()?,
                resets_at: w["resetsAt"].as_i64(),
            })
        })
        .collect::<Vec<_>>();
    if windows.is_empty() {
        return Err(say!("codex の返事に使用量の枠がありません").into());
    }
    let plan = snapshot["planType"]
        .as_str()
        .or_else(|| account["planType"].as_str())
        .map(plan_name);
    Ok(Meter {
        valid_until: None,
        service: "ChatGPT".into(),
        plan,
        windows,
        spend: None,
        page: CODEX_PAGE.into(),
    })
}

#[cfg(feature = "desktop")]
pub type TalkFn =
    dyn Fn(&crate::shell::Spec, &[String]) -> std::io::Result<Vec<String>> + Send + Sync;
#[cfg(feature = "desktop")]
pub type TalkDyn<'a> = dyn Fn(&crate::shell::Spec, &[String]) -> std::io::Result<Vec<String>> + 'a;

#[cfg(feature = "desktop")]
pub const CODEX_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(feature = "desktop")]
pub fn talk(spec: &crate::shell::Spec, lines: &[String]) -> std::io::Result<Vec<String>> {
    crate::shell::converse(spec, lines, codex_done, CODEX_WAIT)
}

#[cfg(feature = "desktop")]
pub fn codex(
    version: &str,
    email: Option<&str>,
    shell: &crate::shell::Shell,
    talk: &TalkDyn<'_>,
) -> Result<Meter, String> {
    let spec = shell.program_spec("codex", &CODEX_ARGS);
    let place = shell.label();
    let lines = talk(&spec, &codex_requests(version)).map_err(|e| {
        let said = e.get_ref().map(ToString::to_string).unwrap_or_default();
        let headline = match e.kind() {
            std::io::ErrorKind::NotFound => Gap::CodexMissing(&place).headline(),
            std::io::ErrorKind::ConnectionRefused => Gap::Unstartable(&place).headline(),
            std::io::ErrorKind::UnexpectedEof => Gap::CodexEnded(&place).headline(),
            std::io::ErrorKind::TimedOut => say!("{place} の codex の応答がありません", place),
            _ => say!("{place} の codex を起動できません", place),
        };
        crate::fault(&headline, said)
    })?;
    codex_meter(&lines, email)
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap<'a> {
    CodexMissing(&'a str),
    Unstartable(&'a str),
    CodexEnded(&'a str),
    GoKey,
    GoOffline,
    Unmetered(&'a str),
}

impl Gap<'_> {
    pub fn headline(self) -> String {
        match self {
            Self::CodexMissing(place) => say!("{place} に codex がありません", place),
            Self::Unstartable(place) => say!("{place} を起動できません", place),
            Self::CodexEnded(place) => say!("{place} の codex が途中で終了しました", place),
            Self::GoKey => say!("OpenCode Go の API キーが無効です").into(),
            Self::GoOffline => say!("OpenCode Go に接続できません").into(),
            Self::Unmetered(service) => say!("{service} の返事に使用量がありません", service),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        crate::brief(error) == self.headline()
    }
}

pub fn key_rejected(error: &str) -> bool {
    error.contains("（401）") || error.contains("（403）")
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn parse_time(text: &str) -> Option<i64> {
    let text = text.trim();
    let field = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (field(0..4)?, field(5..7)?, field(8..10)?);
    let (hour, minute, second) = (field(11..13)?, field(14..16)?, field(17..19)?);
    let rest = text.get(19..)?;
    let zone = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match zone {
        "Z" | "z" | "" => 0,
        zone => {
            let sign = match zone.chars().next()? {
                '+' => 1,
                '-' => -1,
                _ => return None,
            };
            let hours: i64 = zone.get(1..3)?.parse().ok()?;
            let minutes: i64 = zone.get(4..6).unwrap_or("00").parse().ok()?;
            sign * (hours * 3600 + minutes * 60)
        }
    };
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

pub fn go_meter(value: &Value) -> Result<Meter, String> {
    let usage = value
        .get("usage")
        .filter(|u| u.is_object())
        .ok_or(say!("OpenCode Go の返事に使用量がありません"))?;
    let windows: Vec<Window> = [
        ("rolling", say!("5 時間")),
        ("weekly", say!("週間")),
        ("monthly", say!("月間")),
    ]
    .iter()
    .filter_map(|(key, label)| {
        let meter = usage.get(*key)?;
        Some(Window {
            label: (*label).into(),
            percent: number(&meter["percent"])?,
            resets_at: meter["resetsAt"].as_str().and_then(parse_time),
        })
    })
    .collect();
    if windows.is_empty() {
        return Err(say!("OpenCode Go の返事に使用量がありません").into());
    }
    Ok(Meter {
        valid_until: None,
        service: "OpenCode Go".into(),
        plan: None,
        windows,
        spend: None,
        page: GO_PAGE.into(),
    })
}

pub fn opencode_go(key: &str, get: &GetDyn<'_>) -> Result<Meter, String> {
    let text = get(GO_USAGE_URL, &[("authorization", format!("Bearer {key}"))]).map_err(|e| {
        if key_rejected(&e) {
            Gap::GoKey.headline()
        } else {
            Gap::GoOffline.headline()
        }
    })?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|_| say!("OpenCode Go の使用量の返事を読めませんでした").to_owned())?;
    go_meter(&value)
}

pub fn unavailable() -> String {
    say!("未取得").into()
}

pub fn unset() -> String {
    say!("未設定").into()
}

pub fn claude_meter(status: &Value, now: i64) -> Result<Meter, String> {
    let limits = &status["rate_limits"];
    let windows: Vec<_> = [("five_hour", 300), ("seven_day", 10080)]
        .into_iter()
        .filter_map(|(key, minutes)| {
            let window = &limits[key];
            let percent = window["used_percentage"].as_f64()?;
            let reset = window["resets_at"].as_i64()?;
            (reset > now && (0.0..=100.0).contains(&percent)).then(|| Window {
                label: window_label(minutes),
                percent,
                resets_at: Some(reset),
            })
        })
        .collect();
    if windows.is_empty() {
        return Err(unavailable());
    }
    Ok(Meter {
        valid_until: windows.iter().filter_map(|w| w.resets_at).min(),
        service: "Claude".into(),
        plan: None,
        windows,
        spend: None,
        page: CLAUDE_PAGE.into(),
    })
}

pub fn quota_meter(status: &Value, now: i64) -> Result<Meter, String> {
    let plan = status["pools"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|pool| pool["poolId"] == "plan")
        .ok_or_else(unavailable)?;
    let meters = plan["meters"].as_array().ok_or_else(unavailable)?;
    let windows: Vec<Window> = [("five_hour", 300), ("seven_day", 10080)]
        .into_iter()
        .filter_map(|(id, minutes)| {
            let window = meters.iter().find(|meter| meter["meterId"] == id)?;
            let percent = window["usedPercent"].as_f64()?;
            let resets_at = window["resetsAt"].as_str().and_then(parse_time);
            resets_at.is_none_or(|at| at > now).then(|| Window {
                label: window_label(minutes),
                percent: percent.clamp(0., 100.),
                resets_at,
            })
        })
        .collect();
    if windows.is_empty() {
        return Err(unavailable());
    }
    Ok(Meter {
        valid_until: windows.iter().filter_map(|w| w.resets_at).min(),
        service: "Claude".into(),
        plan: None,
        windows,
        spend: None,
        page: CLAUDE_PAGE.into(),
    })
}

fn seconds_of(value: &Value) -> Option<i64> {
    match value {
        Value::String(text) => text.trim().parse::<i64>().ok().or_else(|| parse_time(text)),
        value => value.as_i64(),
    }
    .map(|n| if n > 100_000_000_000 { n / 1000 } else { n })
}

fn printed_json(output: &str) -> Option<Value> {
    for (start, _) in output.match_indices(['{', '[']) {
        let mut values = serde_json::Deserializer::from_str(&output[start..]).into_iter::<Value>();
        match values.next()? {
            Ok(value) => return Some(value),
            Err(error) if error.is_eof() => return None,
            Err(_) => {}
        }
    }
    None
}

pub fn lists_usage(help: &str) -> bool {
    help.lines()
        .any(|line| line.split_whitespace().next() == Some("usage"))
}

pub fn offers_usage(help: &str) -> bool {
    help.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some("Usage:") && words.nth(1) == Some("usage")
    }) && help
        .lines()
        .any(|line| line.split_whitespace().next() == Some("--json"))
}

pub fn agent_usage(output: &str, service: &str, page: &str) -> Option<Result<Meter, String>> {
    let said = printed_json(output)?;
    let part = ["planUsage", "usage", "spend"]
        .iter()
        .find_map(|key| said.get(*key).filter(|v| v.is_object()))
        .unwrap_or(&said);
    let resets_at = seconds_of(&part["resetsAtMs"]);
    let cents = |of: &Value| {
        Some(Spend {
            used: number(&of["usedCents"])? / 100.,
            limit: number(&of["limitCents"])
                .filter(|l| *l > 0.)
                .map(|l| l / 100.),
        })
    };
    let spend = cents(&part["onDemand"]).or_else(|| cents(part));
    let percent = number(&part["usedPercent"]).or_else(|| {
        let spend = spend.as_ref()?;
        Some(spend.used / spend.limit? * 100.)
    });
    let Some(percent) = percent else {
        return match said["status"].as_str()? {
            "managedByTeam" => Some(Err(say!(
                "{service} の使用量はチームが管理しています",
                service
            ))),
            "planUsage" | "spend" | "noBillingData" => {
                Some(Err(say!("{service} の返事に使用量がありません", service)))
            }
            _ => None,
        };
    };
    let label = match part["period"].as_str() {
        Some("weekly") => window_label(10080),
        Some("monthly") => say!("月間").into(),
        _ => say!("プラン").into(),
    };
    Some(Ok(Meter {
        valid_until: None,
        service: service.into(),
        plan: None,
        windows: vec![Window {
            label,
            percent: percent.clamp(0., 100.),
            resets_at,
        }],
        spend,
        page: page.into(),
    }))
}

#[cfg(feature = "desktop")]
pub fn run_in(command: &str, shell: &crate::shell::Shell) -> Result<String, String> {
    let spec = crate::acp::spec(command, shell);
    let done = |lines: &[String]| {
        let output = lines.join("\n");
        if command.ends_with(" usage --help") {
            offers_usage(&output)
        } else if command.ends_with(" --help") {
            lists_usage(&output)
        } else {
            printed_json(&output).is_some()
        }
    };
    crate::shell::converse(&spec, &[], done, CODEX_WAIT)
        .map(|lines| lines.join("\n"))
        .map_err(|_| {
            say!(
                "{shell} で {command} が失敗しました",
                shell = shell.label(),
                command
            )
        })
}

fn agy_window(window: &str) -> String {
    let window = window.trim().to_ascii_lowercase();
    let count = |unit: char| {
        window
            .strip_suffix(unit)
            .and_then(|n| n.parse::<i64>().ok())
    };
    match window.as_str() {
        "weekly" | "week" => window_label(10080),
        "daily" | "day" => window_label(1440),
        "monthly" | "month" => window_label(43200),
        _ => count('h')
            .map(|h| window_label(h * 60))
            .or_else(|| count('d').map(|d| window_label(d * 1440)))
            .unwrap_or(window),
    }
}

fn first_text<'a>(map: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| map.get(*k).and_then(Value::as_str))
        .filter(|t| !t.trim().is_empty())
}

const AGY_NAMES: [&str; 8] = [
    "display_name",
    "displayName",
    "model_group",
    "modelGroup",
    "group",
    "name",
    "label",
    "title",
];

fn agy_windows(value: &Value, group: Option<&str>, hint: Option<&str>, out: &mut Vec<Window>) {
    match value {
        Value::Array(items) => items
            .iter()
            .for_each(|item| agy_windows(item, group, None, out)),
        Value::Object(map) => {
            let left = number(map.get("remaining_fraction").unwrap_or(&Value::Null))
                .or_else(|| number(map.get("remainingFraction").unwrap_or(&Value::Null)))
                .or_else(|| {
                    number(map.get("remaining_percentage").unwrap_or(&Value::Null))
                        .map(|p| p / 100.)
                });
            let Some(left) = left else {
                let group = first_text(map, &AGY_NAMES).or(group);
                for (key, item) in map {
                    agy_windows(item, group, Some(key), out);
                }
                return;
            };
            if map.get("disabled").and_then(Value::as_bool) == Some(true) {
                return;
            }
            let own = first_text(map, &["window", "kind", "period"])
                .map(agy_window)
                .or_else(|| first_text(map, &AGY_NAMES).map(str::to_owned))
                .or_else(|| hint.map(str::to_owned));
            let label = match (group, own) {
                (Some(group), Some(own)) => format!("{group} {own}"),
                (Some(group), None) => group.to_owned(),
                (None, Some(own)) => own,
                (None, None) => say!("上限").to_owned(),
            };
            let resets_at = ["reset_time", "resetTime", "reset_at", "resetAt"]
                .iter()
                .find_map(|k| map.get(*k).and_then(seconds_of));
            out.push(Window {
                label,
                percent: ((1. - left) * 100.).clamp(0., 100.),
                resets_at,
            });
        }
        _ => {}
    }
}

pub fn antigravity_meter(output: &str) -> Result<Meter, String> {
    let unreadable = || say!("Antigravity の使用量の返事を読めませんでした").to_owned();
    let value = printed_json(output).ok_or_else(unreadable)?;
    let mut windows = Vec::new();
    agy_windows(&value, None, None, &mut windows);
    if windows.is_empty() {
        return Err(say!("Antigravity の返事に使用量の枠がありません").into());
    }
    Ok(Meter {
        valid_until: None,
        service: "Antigravity".into(),
        plan: None,
        windows,
        spend: None,
        page: AGY_PAGE.into(),
    })
}

pub fn muse_meter(output: &str) -> Result<Meter, String> {
    let said = printed_json(output).unwrap_or_default();
    let allowance = &said["allowance"];
    let of = |key: &str, minutes: i64| {
        let window = &allowance[key];
        let minutes = window["windowDurationMins"].as_i64().unwrap_or(minutes);
        Some(Window {
            label: window_label(minutes),
            percent: number(&window["usedPercent"])?.clamp(0., 100.),
            resets_at: seconds_of(&window["resetsAtMs"]),
        })
    };
    let windows: Vec<Window> = [of("window", MUSE_WINDOW_MINUTES), of("weekly", 10080)]
        .into_iter()
        .flatten()
        .collect();
    if windows.is_empty() {
        return Err(Gap::Unmetered("Muse Code").headline());
    }
    Ok(Meter {
        valid_until: None,
        service: "Muse Code".into(),
        plan: None,
        windows,
        spend: None,
        page: MUSE_PAGE.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = Duration::from_millis(1);

    fn empty() -> Meter {
        Meter {
            valid_until: None,
            service: "q7xk2mvp".into(),
            plan: None,
            windows: Vec::new(),
            spend: None,
            page: String::new(),
        }
    }

    fn read_at(at: Instant) -> Reading {
        let mut reading = Reading::default();
        reading.took(Plan::Antigravity, Err(("q7xk2mvp".into(), None)), at);
        reading
    }

    #[test]
    fn a_meter_is_read_at_first_and_again_after_the_gap() {
        let at = Instant::now();
        let first = Reading::default();
        let wants = |reading: &Reading, now| {
            [How::Now, How::See, How::Open, How::Retry].map(|how| reading.wants(how, now))
        };
        assert_eq!(wants(&first, at), [false, true, true, true]);
        let read = read_at(at);
        assert_eq!(wants(&read, at + GAP - TICK), [false, false, false, true]);
        assert_eq!(wants(&read, at + GAP), [false, false, true, true]);
    }

    #[test]
    fn a_reply_is_followed_by_one_reading_after_it_settles() {
        let at = Instant::now();
        assert_eq!(Reading::default().used(at), Some(SETTLE));
        let mut read = read_at(at);
        assert_eq!(read.used(at), Some(GAP));
        assert_eq!(read.used(at + SETTLE), None);
        assert!(!read.wants(How::See, at + GAP - TICK));
        assert!(read.wants(How::See, at + GAP));
        for (after, wait) in [
            (GAP - SETTLE - TICK, SETTLE + TICK),
            (GAP - SETTLE, SETTLE),
            (GAP - SETTLE + TICK, SETTLE),
        ] {
            assert_eq!(read_at(at).used(at + after), Some(wait));
        }
    }

    #[test]
    fn a_reply_that_ends_during_a_reading_is_followed_a_gap_after_it() {
        let at = Instant::now();
        let mut read = read_at(at);
        read.used(at + GAP);
        let took = at + GAP + TICK;
        read.took(Plan::Antigravity, Ok(empty()), took);
        read.put_off(took);
        assert!(!read.wants(How::See, took + GAP - TICK));
        assert!(read.wants(How::See, took + GAP));
    }

    #[test]
    fn a_reading_asked_while_loading_is_repeated_once() {
        let mut reading = Reading::default();
        assert!(reading.begin());
        assert!(!reading.wants(How::Open, Instant::now()));
        assert!(!reading.begin());
        assert!(reading.again);
        reading.took(Plan::Antigravity, Ok(empty()), Instant::now());
        assert!(reading.begin());
        assert!(!reading.again);
    }

    #[test]
    fn a_failed_antigravity_reading_keeps_the_last_meter() {
        let now = Instant::now();
        let mut reading = Reading::default();
        let mut gauge = crate::gauge::Gauge::of(Provider::Local);
        reading.show(&mut gauge, now);
        assert!(gauge.loading && gauge.again.is_none());
        reading.took(Plan::Antigravity, Ok(empty()), now);
        reading.took(
            Plan::Antigravity,
            Err(("q7xk2mvp".into(), Some("k3vn8rtc".into()))),
            now,
        );
        reading.used(now);
        let mut gauge = crate::gauge::Gauge::of(Provider::Local);
        reading.show(&mut gauge, now);
        assert!(gauge.meter.is_some() && !gauge.loading);
        assert_eq!(gauge.fault.as_deref(), Some("q7xk2mvp"));
        assert_eq!(gauge.note.as_deref(), Some("k3vn8rtc"));
        assert_eq!(gauge.again, Some(GAP.as_secs() + 1));
    }

    #[test]
    fn a_meter_that_expires_is_asked_again_when_it_does() {
        let now = Instant::now();
        let until = |left: i64| Meter {
            valid_until: Some(crate::gauge::now_unix() + left),
            ..empty()
        };
        let shown = |reading: &Reading| {
            let mut gauge = crate::gauge::Gauge::of(Provider::Local);
            reading.show(&mut gauge, now);
            gauge.again
        };
        let mut reading = Reading::default();
        reading.took(Plan::ClaudeCode, Ok(until(30)), now);
        assert!(shown(&reading).is_some_and(|secs| (28..=30).contains(&secs)));
        reading.used(now);
        assert!(shown(&reading).is_some_and(|secs| secs <= 30));
        reading.took(Plan::ClaudeCode, Ok(until(3600)), now);
        assert_eq!(shown(&reading), Some(GAP.as_secs() + 1));
    }

    #[test]
    fn a_recorded_reply_is_read_back_for_its_service() {
        let store = Store::open_in_memory().unwrap();
        let tokens = Tokens {
            input: 12,
            output: 30,
            ..Tokens::default()
        };
        record(&store, "openai", "q7xk2mvp", &tokens).unwrap();
        let rows = recorded(&store, "openai").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].model, "q7xk2mvp");
        assert!(recorded(&store, "mistral").unwrap().is_empty());
    }

    #[test]
    fn a_reply_from_a_service_paid_by_use_is_charged_to_it() {
        let store = Store::open_in_memory().unwrap();
        let tokens = Tokens {
            input: 12,
            output: 30,
            ..Tokens::default()
        };
        charge(&store, None, Provider::OpenAi, "q7xk2mvp", &tokens).unwrap();
        let rows = recorded(&store, "openai").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].input, rows[0].output), (12, 30));
    }

    #[test]
    fn claude_usage_counts_cache_reads_and_writes_apart() {
        let response = json!({"usage": {"input_tokens": 12, "output_tokens": 30, "cache_read_input_tokens": 400, "cache_creation_input_tokens": 50}});
        assert_eq!(
            tokens(Wire::Messages, &response),
            Some(Tokens {
                input: 12,
                output: 30,
                cache_read: 400,
                cache_write: 50,
                cost: None
            })
        );
    }

    #[test]
    fn chat_usage_takes_cached_tokens_out_of_the_prompt_and_keeps_the_reported_cost() {
        let response = json!({"usage": {"prompt_tokens": 1200, "completion_tokens": 300, "prompt_tokens_details": {"cached_tokens": 1000}, "cost": 0.00412}});
        assert_eq!(
            tokens(Wire::Chat, &response),
            Some(Tokens {
                input: 200,
                output: 300,
                cache_read: 1000,
                cache_write: 0,
                cost: Some(0.00412)
            })
        );
        let deepseek = json!({"usage": {"prompt_tokens": 90, "completion_tokens": 5, "prompt_cache_hit_tokens": 60}});
        assert_eq!(tokens(Wire::Chat, &deepseek).unwrap().input, 30);
    }

    #[test]
    fn responses_and_gemini_usage_are_read() {
        let responses = json!({"usage": {"input_tokens": 80, "output_tokens": 9, "input_tokens_details": {"cached_tokens": 64, "cache_write_tokens": 10}}});
        assert_eq!(
            tokens(Wire::Responses, &responses),
            Some(Tokens {
                input: 6,
                output: 9,
                cache_read: 64,
                cache_write: 10,
                ..Tokens::default()
            })
        );
        let gemini = json!({"usageMetadata": {"promptTokenCount": 40, "candidatesTokenCount": 7, "thoughtsTokenCount": 3, "cachedContentTokenCount": 10}});
        assert_eq!(
            tokens(Wire::Gemini, &gemini),
            Some(Tokens {
                input: 30,
                output: 10,
                cache_read: 10,
                ..Tokens::default()
            })
        );
    }

    #[test]
    fn a_reply_without_usage_records_nothing() {
        assert_eq!(tokens(Wire::Chat, &json!({"choices": []})), None);
        assert_eq!(
            tokens(Wire::Cursor, &json!({"usage": {"input_tokens": 3}})),
            None
        );
    }

    #[test]
    fn prices_come_from_the_catalog_and_price_tokens_per_million() {
        let catalog = json!({
            "anthropic": {"models": {"q7xk2mvp": {"cost": {"input": 4, "output": 20, "cache_read": 0.2, "cache_write": 5}}, "r4tn": {}}},
            "openrouter": {"models": {"x5gt/e5tq": {"cost": {"input": 1, "output": 2}}}}
        });
        let prices = prices(&catalog, &["anthropic", "openrouter"]);
        let price = price_for(&prices, "anthropic", "q7xk2mvp").unwrap();
        assert!(price_for(&prices, "anthropic", "r4tn").is_none());
        let used = Tokens {
            input: 1_000_000,
            output: 100_000,
            cache_read: 1_000_000,
            cache_write: 200_000,
            cost: None,
        };
        assert!((cost(&used, price) - 7.2).abs() < 1e-9);
        assert!(price_for(&prices, "openrouter", "x5gt/e5tq").is_some());
        assert!(price_for(&prices, "openrouter", "w8dz/e5tq").is_none());
        let fallback = Price {
            input: 2.,
            output: 0.,
            cache_read: None,
            cache_write: None,
        };
        let cached = Tokens {
            cache_read: 500_000,
            ..Tokens::default()
        };
        assert!((cost(&cached, &fallback) - 1.).abs() < 1e-9);
    }

    #[test]
    fn every_priced_service_names_a_catalog_entry() {
        assert_eq!(price_service(Provider::Claude), Some("anthropic"));
        assert_eq!(
            price_service(Provider::Compat(&crate::provider::Compat::BUILT_IN[0])),
            Some("google")
        );
        assert_eq!(price_service(Provider::Cursor), None);
        assert_eq!(price_service(Provider::OpenCodeGo), None);
    }

    #[test]
    fn window_lengths_get_short_names() {
        assert_eq!(window_label(300), "5 時間");
        assert_eq!(window_label(10080), "週間");
        assert_eq!(window_label(1440), "1 日");
        assert_eq!(window_label(43200), "月間");
        assert_eq!(window_label(2880), "2 日");
        assert_eq!(window_label(45), "45 分");
    }

    fn codex_lines(account: Value, limits: Value) -> Vec<String> {
        vec![
            json!({"id": 0, "result": {}}).to_string(),
            json!({"method": "account/updated", "params": {}}).to_string(),
            json!({"id": 1, "result": {"account": account}}).to_string(),
            json!({"id": 2, "result": limits}).to_string(),
        ]
    }

    #[test]
    fn codex_answers_the_five_hour_and_weekly_windows() {
        let lines = codex_lines(
            json!({"type": "chatgpt", "email": "q7xk2mvp@x5gt.example", "planType": "pro"}),
            json!({"rateLimits": {"primary": {"usedPercent": 42, "windowDurationMins": 300, "resetsAt": 1_765_000_000}, "secondary": {"usedPercent": 84, "windowDurationMins": 10080, "resetsAt": 1_765_300_000}, "planType": "pro"}}),
        );
        let meter = codex_meter(&lines, Some("Q7XK2MVP@x5gt.example")).unwrap();
        assert_eq!(meter.plan.as_deref(), Some("Pro"));
        assert_eq!(
            meter.windows,
            vec![
                Window {
                    label: "5 時間".into(),
                    percent: 42.,
                    resets_at: Some(1_765_000_000)
                },
                Window {
                    label: "週間".into(),
                    percent: 84.,
                    resets_at: Some(1_765_300_000)
                },
            ]
        );
        assert_eq!(meter.peak(), 84.);
        assert!(codex_done(&lines));
        let limits_first = [lines[0].clone(), lines[3].clone()];
        assert!(!codex_done(&limits_first));
        let mut either_order = limits_first.to_vec();
        either_order.push(lines[2].clone());
        assert!(codex_done(&either_order));
    }

    #[test]
    fn a_rejected_key_is_told_apart_from_other_failures() {
        let get: &GetDyn<'_> = &|_, _| Err("サーバーがエラーを返しました（403）。q7xk".into());
        let error = opencode_go("q7xk2mvp", get).unwrap_err();
        assert!(Gap::GoKey.shows(&error), "{error}");
        let get: &GetDyn<'_> = &|_, _| Err("r4tn".into());
        let error = opencode_go("q7xk2mvp", get).unwrap_err();
        assert!(Gap::GoOffline.shows(&error), "{error}");
    }

    #[test]
    fn codex_must_be_signed_in_to_the_same_chatgpt_account() {
        let limits = json!({"rateLimits": {"primary": {"usedPercent": 1}}});
        let other = codex_lines(
            json!({"type": "chatgpt", "email": "r4tn@x5gt.example"}),
            limits.clone(),
        );
        assert!(codex_meter(&other, Some("q7xk2mvp@x5gt.example"))
            .unwrap_err()
            .contains("r4tn@x5gt.example"));
        let key = codex_lines(json!({"type": "apiKey"}), limits);
        assert!(codex_meter(&key, None).unwrap_err().contains("codex login"));
        let requests = codex_requests("0.1.2");
        assert_eq!(requests.len(), 4);
        assert!(requests[3].contains("account/rateLimits/read"));
    }

    #[test]
    fn codex_runs_its_app_server_and_reports_a_missing_codex() {
        let talk = |spec: &crate::shell::Spec, lines: &[String]| {
            assert_eq!(spec.display, "codex app-server");
            assert_eq!(lines.len(), 4);
            Ok(codex_lines(
                json!({"type": "chatgpt", "planType": "plus"}),
                json!({"rateLimits": {"primary": {"usedPercent": 7, "windowDurationMins": 300}}}),
            ))
        };
        let native = crate::shell::Shell::Unix {
            program: "bash".into(),
        };
        assert_eq!(
            codex("0.1.2", None, &native, &talk)
                .unwrap()
                .plan
                .as_deref(),
            Some("Plus")
        );
        let missing = |_: &crate::shell::Spec, _: &[String]| {
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        };
        let error = codex("0.1.2", None, &native, &missing).unwrap_err();
        assert!(Gap::CodexMissing(&native.label()).shows(&error), "{error}");
    }

    #[test]
    fn codex_runs_in_the_wsl_the_ai_tabs_use() {
        let wsl = crate::shell::Shell::Wsl {
            distro: "q7xk2mvp".into(),
        };
        let talk = |spec: &crate::shell::Spec, _: &[String]| {
            assert_eq!(spec.program, "wsl.exe");
            assert_eq!(&spec.args[..2], ["-d", "q7xk2mvp"]);
            Ok(codex_lines(
                json!({"type": "chatgpt", "planType": "pro"}),
                json!({"rateLimits": {"primary": {"usedPercent": 7, "windowDurationMins": 300}}}),
            ))
        };
        assert_eq!(
            codex("0.1.2", None, &wsl, &talk).unwrap().plan.as_deref(),
            Some("Pro")
        );
        let ended = |_: &crate::shell::Spec, _: &[String]| {
            Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
        };
        let error = codex("0.1.2", None, &wsl, &ended).unwrap_err();
        assert!(Gap::CodexEnded(&wsl.label()).shows(&error), "{error}");
        let said = |_: &crate::shell::Spec, _: &[String]| {
            Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "q7xk2mvp: y9fz3wqd",
            ))
        };
        let error = codex("0.1.2", None, &wsl, &said).unwrap_err();
        assert!(Gap::CodexEnded(&wsl.label()).shows(&error), "{error}");
        assert!(error.ends_with("\nq7xk2mvp: y9fz3wqd"));
        let refused = |_: &crate::shell::Spec, _: &[String]| {
            Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionRefused,
                "q7xk2mvp\nWsl/Service/y9fz3wqd",
            ))
        };
        let error = codex("0.1.2", None, &wsl, &refused).unwrap_err();
        assert!(Gap::Unstartable(&wsl.label()).shows(&error), "{error}");
        assert!(error.ends_with("\nWsl/Service/y9fz3wqd"));
        let missing = |_: &crate::shell::Spec, _: &[String]| {
            Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "q7xk2mvp: codex: y9fz3wqd",
            ))
        };
        let error = codex("0.1.2", None, &wsl, &missing).unwrap_err();
        assert!(Gap::CodexMissing(&wsl.label()).shows(&error), "{error}");
    }

    #[test]
    fn the_usage_command_of_the_agent_gives_its_plan_window() {
        assert!(lists_usage("  usage [options]"));
        assert!(!lists_usage("  --json  q7xk2mvp usage"));
        assert!(offers_usage("Usage: q7xk2mvp usage [options]\n  --json"));
        assert!(!offers_usage("Usage: q7xk2mvp [options]\n  --json"));
        let said = json!({"status": "planUsage", "period": "weekly", "usedPercent": 35.5,
            "resetsAtMs": 1_797_238_800_000_i64});
        let meter = agent_usage(&format!("q7xk2mvp\n{said}\n"), "Cursor", CURSOR_PAGE)
            .unwrap()
            .unwrap();
        assert_eq!(meter.service, "Cursor");
        assert_eq!(meter.page, CURSOR_PAGE);
        assert_eq!(
            meter.windows,
            [Window {
                label: "週間".into(),
                percent: 35.5,
                resets_at: Some(1_797_238_800)
            }]
        );
        let spent = json!({"status": "spend", "usedCents": 500, "limitCents": 2000}).to_string();
        let meter = agent_usage(&spent, "Grok", GROK_PAGE).unwrap().unwrap();
        assert_eq!(meter.windows[0].percent, 25.);
        assert_eq!(meter.page, GROK_PAGE);
        let team = json!({"status": "managedByTeam"}).to_string();
        assert!(agent_usage(&team, "Grok", GROK_PAGE).unwrap().is_err());
        assert_eq!(
            agent_usage(&json!({"status": "apiKey"}).to_string(), "Grok", GROK_PAGE),
            None
        );
    }

    #[test]
    fn iso_times_become_unix_seconds() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_time("2026-12-14T09:00:00.000Z"), Some(1_797_238_800));
        assert_eq!(parse_time("2026-12-14T18:00:00+09:00"), Some(1_797_238_800));
    }

    #[test]
    fn opencode_go_reads_the_three_meters() {
        let body = json!({"usage": {
            "rolling": {"status": "ok", "percent": 30, "resetsAt": "2026-12-09T15:10:00Z"},
            "weekly": {"status": "rate-limited", "percent": 100, "resetsAt": "2026-12-14T00:00:00Z"},
            "monthly": {"status": "ok", "percent": 45, "resetsAt": "2026-12-31T00:00:00Z"}
        }});
        let get = move |url: &str, headers: &[(&'static str, String)]| {
            assert_eq!(url, GO_USAGE_URL);
            assert_eq!(headers[0].1, "Bearer q7xk2mvp");
            Ok(body.to_string())
        };
        let meter = opencode_go("q7xk2mvp", &get).unwrap();
        let labels: Vec<&str> = meter.windows.iter().map(|w| w.label.as_str()).collect();
        assert_eq!(labels, ["5 時間", "週間", "月間"]);
        assert_eq!(meter.peak(), 100.);
        assert_eq!(
            meter.windows[0].resets_at,
            parse_time("2026-12-09T15:10:00Z")
        );
    }

    #[test]
    fn status_line_only_shows_reported_windows_until_their_reset() {
        let status = json!({"rate_limits": {
            "five_hour": {"used_percentage": 0, "resets_at": 120},
            "seven_day": {"used_percentage": 45.5, "resets_at": 240}
        }});
        let meter = claude_meter(&status, 110).unwrap();
        assert_eq!(meter.windows.len(), 2);
        assert_eq!(meter.windows[0].percent, 0.);
        assert_eq!(meter.windows[1].percent, 45.5);
        assert_eq!(meter.page, CLAUDE_PAGE);
        let now = Instant::now();
        let mut reading = Reading::default();
        reading.took(Plan::ClaudeCode, Ok(meter.clone()), now);
        assert!(reading.wants(How::Open, now));
        let mut gauge = crate::gauge::Gauge::of(crate::gauge::Plan::ClaudeCode.provider());
        gauge.keyed = true;
        reading.show(&mut gauge, now);
        let drawn = gauge.drawn();
        assert_eq!(drawn["fault"], unavailable());
        assert_eq!(drawn["face"]["text"], unavailable());
        assert!(drawn["face"]["ring"].is_null());
        assert_eq!(drawn["head"]["page"], CLAUDE_PAGE);
        assert_eq!(drawn["rows"], json!([]));
        reading.took(Plan::ClaudeCode, Err((unavailable(), None)), now);
        assert!(reading.meter.is_none());
        assert_eq!(
            claude_meter(&status, 120).unwrap().windows,
            meter.windows[1..]
        );
        assert_eq!(claude_meter(&status, 240), Err(unavailable()));
        assert_eq!(claude_meter(&json!({}), 110), Err(unavailable()));
        assert_eq!(
            claude_meter(&json!({"rate_limits":{"five_hour":{"resets_at":120}}}), 110),
            Err(unavailable())
        );
    }

    #[test]
    fn the_agent_quota_gives_the_windows_of_the_plan_until_they_reset() {
        let status = json!({"pools": [
            {"poolId": "extra_usage", "meters": [{"meterId": "monthly_cap", "usedPercent": 90}]},
            {"poolId": "plan", "meters": [
                {"meterId": "five_hour", "usedPercent": 12.5, "resetsAt": "1970-01-01T00:02:00.000Z"},
                {"meterId": "seven_day", "usedPercent": 130, "resetsAt": "1970-01-01T00:04:00.000Z"}
            ]}
        ]});
        let meter = quota_meter(&status, 119).unwrap();
        assert_eq!(meter.windows.len(), 2);
        assert_eq!(meter.windows[0].percent, 12.5);
        assert_eq!(meter.windows[1].percent, 100.);
        assert_eq!(meter.valid_until, Some(120));
        assert_eq!(
            quota_meter(&status, 120).unwrap().windows,
            meter.windows[1..]
        );
        assert_eq!(quota_meter(&status, 240), Err(unavailable()));
        assert_eq!(quota_meter(&json!({"pools": []}), 0), Err(unavailable()));
    }

    #[test]
    fn muse_code_reads_its_two_windows_from_its_command() {
        let said = json!({"schemaVersion": 1, "allowance": {
            "window": {"usedPercent": 40, "resetsAtMs": 1_797_238_800_000_i64},
            "weekly": {"usedPercent": 120, "resetsAtMs": 1_797_238_900_000_i64}
        }});
        let meter = muse_meter(&said.to_string()).unwrap();
        assert_eq!(
            meter.windows,
            [
                Window {
                    label: "5 時間".into(),
                    percent: 40.,
                    resets_at: Some(1_797_238_800)
                },
                Window {
                    label: "週間".into(),
                    percent: 100.,
                    resets_at: Some(1_797_238_900)
                }
            ]
        );
        let none = json!({"schemaVersion": 1, "allowance": null, "reason": "api_key"});
        let error = muse_meter(&none.to_string()).unwrap_err();
        assert!(Gap::Unmetered("Muse Code").shows(&error), "{error}");
    }

    #[test]
    fn a_printed_list_is_read_once_its_last_line_arrives() {
        let lines = [
            "[q7xk2mvp] h3nd8wzr",
            "[",
            r#"{"window": "5h", "remaining_fraction": 0.75},"#,
            r#"{"window": "weekly", "remaining_fraction": 0.4}"#,
            "]",
        ];
        assert_eq!(printed_json(&lines[..4].join("\n")), None);
        let output = lines.join("\n");
        assert!(printed_json(&output).is_some());
        let percents: Vec<f64> = antigravity_meter(&output)
            .unwrap()
            .windows
            .iter()
            .map(|window| window.percent)
            .collect();
        assert_eq!(percents, [25., 60.]);
    }

    #[test]
    fn antigravity_reads_the_windows_of_each_model_group_from_agy_usage() {
        let output = format!(
            "q7xk2mvp\n{}\n",
            json!({"groups": [
                {"name": "Gemini Pro", "buckets": [
                    {"window": "5h", "remaining_fraction": 0.75, "reset_time": "2026-12-14T09:00:00Z"},
                    {"window": "weekly", "remaining_fraction": 0.4}
                ]},
                {"name": "Claude", "buckets": [
                    {"window": "5h", "remaining_fraction": 1, "disabled": true}
                ]}
            ]})
        );
        let meter = antigravity_meter(&output).unwrap();
        assert_eq!(meter.service, "Antigravity");
        assert_eq!(
            meter.windows,
            [
                Window {
                    label: "Gemini Pro 5 時間".into(),
                    percent: 25.,
                    resets_at: Some(1_797_238_800)
                },
                Window {
                    label: "Gemini Pro 週間".into(),
                    percent: 60.,
                    resets_at: None
                }
            ]
        );
        assert_eq!(meter.page, AGY_PAGE);
        assert_eq!(AGY_USAGE, "agy usage --json");
        let percentage =
            json!({"groups": [{"name": "Gemini Pro", "remaining_percentage": 25}]}).to_string();
        assert_eq!(
            antigravity_meter(&percentage).unwrap().windows[0].percent,
            75.
        );
    }

    #[test]
    fn a_limit_of_zero_cents_is_no_limit() {
        let said = r#"{"usage":{"usedCents":500,"limitCents":0,"usedPercent":10}}"#;
        let meter = agent_usage(said, "q7xk2mvp", "").unwrap().unwrap();
        assert_eq!(
            meter.spend,
            Some(Spend {
                used: 5.,
                limit: None
            })
        );
    }
}
