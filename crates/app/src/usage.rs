use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use chrono::{Datelike, TimeZone, Timelike};
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::compact::{short_count, ContextSize, Part};
use malakt_ai::keys::{self, Source};
use malakt_ai::usage::{self as meter, Meter, Prices, TalkFn, Tokens};
use malakt_ai::Provider;
use malakt_core::ai_usage::{Spent, UsageRow};

use crate::ai::{AiConfig, KeyState};
use crate::fonts::MonoFont;
use crate::press::button;
use crate::render::app_icon;

const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

pub const GAP: Duration = Duration::from_secs(60);
pub const SETTLE: Duration = Duration::from_secs(3);
pub const RETRY_SHOWN: Duration = Duration::from_millis(600);
pub const PRICES_AGE: Duration = Duration::from_secs(24 * 60 * 60);
const PRICES_FILE: &str = "model-prices.json";
const SERVICES: [&str; 9] = [
    "anthropic",
    "openai",
    "opencode",
    "google",
    "openrouter",
    "xai",
    "deepseek",
    "groq",
    "mistral",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Plan {
    ChatGpt,
    Cursor,
    Go,
    Codex,
    ClaudeCode,
    GrokBuild,
    Antigravity,
}

const RECORDED_NOTE: &str = "usage.recorded";
const METER_NOTE: &str = "usage.meter";
const ASK_NOTE: &str = "usage.ask";
const ASK_USED: &str = "used";
const ASK_RETRY: &str = "retry";
const ASK_OPENED: &str = "opened";

impl Plan {
    const ALL: [Plan; 7] = [
        Plan::ChatGpt,
        Plan::Cursor,
        Plan::Go,
        Plan::Codex,
        Plan::ClaudeCode,
        Plan::GrokBuild,
        Plan::Antigravity,
    ];

    fn name(self) -> &'static str {
        match self {
            Plan::ChatGpt => "chatgpt",
            Plan::Cursor => "cursor",
            Plan::Go => "go",
            Plan::Codex => "codex",
            Plan::ClaudeCode => "claude-code",
            Plan::GrokBuild => "grok-build",
            Plan::Antigravity => "antigravity",
        }
    }

    pub fn runs_agent(self) -> bool {
        matches!(
            self,
            Plan::Codex | Plan::ClaudeCode | Plan::GrokBuild | Plan::Antigravity
        )
    }

    fn named(name: &str) -> Option<Plan> {
        Plan::ALL.into_iter().find(|plan| plan.name() == name)
    }

    fn provider(self) -> Provider {
        match self {
            Plan::ChatGpt => Provider::ChatGpt,
            Plan::Cursor => Provider::Cursor,
            Plan::Go => Provider::OpenCodeGo,
            Plan::Codex => agent(CODEX_AGENT),
            Plan::ClaudeCode => agent(CLAUDE_AGENT),
            Plan::GrokBuild => agent(GROK_AGENT),
            Plan::Antigravity => agent(AGY_AGENT),
        }
    }
}

const CODEX_AGENT: &str = "acp-codex";
const CLAUDE_AGENT: &str = "acp-claude";
const CURSOR_AGENT: &str = "acp-cursor";
const GROK_AGENT: &str = "acp-grok";
const AGY_AGENT: &str = "acp-agy";

fn agent(id: &str) -> Provider {
    Provider::ALL
        .into_iter()
        .find(|p| p.as_str() == id)
        .expect("組み込みの ACP エージェント")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Billing {
    Plan(Plan),
    Api(&'static str),
    Free,
}

pub fn billing(provider: Provider) -> Billing {
    match provider {
        Provider::ChatGpt => Billing::Plan(Plan::ChatGpt),
        Provider::Cursor => Billing::Plan(Plan::Cursor),
        Provider::OpenCodeGo => Billing::Plan(Plan::Go),
        provider if provider.as_str() == CODEX_AGENT => Billing::Plan(Plan::Codex),
        provider if provider.as_str() == CLAUDE_AGENT => Billing::Plan(Plan::ClaudeCode),
        provider if provider.as_str() == CURSOR_AGENT => Billing::Plan(Plan::Cursor),
        provider if provider.as_str() == GROK_AGENT => Billing::Plan(Plan::GrokBuild),
        provider if provider.as_str() == AGY_AGENT => Billing::Plan(Plan::Antigravity),
        provider => meter::price_service(provider).map_or(Billing::Free, Billing::Api),
    }
}

pub fn asks_usage(provider: Provider) -> bool {
    match provider {
        Provider::OpenCode => true,
        Provider::Compat(compat) => !compat.is_custom() && compat.id != "mistral",
        _ => false,
    }
}

#[derive(Default)]
struct Fetch {
    meter: Option<Meter>,
    error: Option<SharedString>,
    note: Option<SharedString>,
    at: Option<Instant>,
    loading: bool,
    again: bool,
    later: Option<Task<()>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bill {
    pub today: f64,
    pub month: f64,
    pub estimated: bool,
    pub models: Vec<(String, Option<f64>)>,
}

fn counted(row: &UsageRow) -> bool {
    row.input + row.output + row.cache_read + row.cache_write > 0
}

pub fn bill(rows: &[UsageRow], prices: Option<&Prices>, today: &str) -> Option<Bill> {
    let mut bill = Bill::default();
    let mut models: Vec<(String, Option<f64>)> = Vec::new();
    for row in rows {
        let tokens = Tokens {
            input: row.input,
            output: row.output,
            cache_read: row.cache_read,
            cache_write: row.cache_write,
            cost: None,
        };
        let estimate = if counted(row) {
            bill.estimated = true;
            let price = meter::price_for(prices?, &row.service, &row.model);
            price.map(|p| meter::cost(&tokens, p))
        } else {
            Some(0.)
        };
        let cost = estimate.map(|e| e + row.reported);
        if let Some(cost) = cost {
            bill.month += cost;
            if row.day == today {
                bill.today += cost;
            }
        }
        match models.iter_mut().find(|(m, _)| *m == row.model) {
            Some((_, sum)) => *sum = sum.zip(cost).map(|(a, b)| a + b),
            None => models.push((row.model.clone(), cost)),
        }
    }
    models.sort_by(|a, b| b.1.unwrap_or(-1.).total_cmp(&a.1.unwrap_or(-1.)));
    bill.models = models;
    Some(bill)
}

pub fn money(amount: f64, estimated: bool) -> String {
    let text = if amount > 0. && amount < 0.01 {
        "<$0.01".to_owned()
    } else {
        format!("${amount:.2}")
    };
    if estimated {
        format!("約 {text}")
    } else {
        text
    }
}

const WEEKDAYS: [&str; 7] = ["月", "火", "水", "木", "金", "土", "日"];

pub fn reset_label(at: i64, now: i64) -> String {
    let local = |t: i64| chrono::Local.timestamp_opt(t, 0).single();
    let (Some(at), Some(now)) = (local(at), local(now)) else {
        return String::new();
    };
    let time = format!("{}:{:02}", at.hour(), at.minute());
    if at.date_naive() == now.date_naive() {
        format!("{time} にリセット")
    } else {
        format!(
            "{}/{} ({}) {time} にリセット",
            at.month(),
            at.day(),
            WEEKDAYS[at.weekday().num_days_from_monday() as usize]
        )
    }
}

pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

pub fn month_start() -> String {
    chrono::Local::now().format("%Y-%m-01").to_string()
}

fn now_unix() -> i64 {
    chrono::Local::now().timestamp()
}

pub struct Usage {
    config: AiConfig,
    talk: Arc<TalkFn>,
    meters: HashMap<Plan, Fetch>,
    rows: HashMap<&'static str, Result<Vec<UsageRow>, SharedString>>,
    prices: Option<Arc<Prices>>,
    prices_loading: bool,
    prices_error: Option<SharedString>,
    codex_profile: Option<String>,
    _codex_watch: Option<Subscription>,
    agent_profiles: HashMap<Plan, Option<String>>,
    credentials: Arc<CredentialsFn>,
    run: Arc<RunFn>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentShell {
    pub label: String,
    pub profile: Option<String>,
}

pub type RunFn = dyn Fn(&str, &malakt_ai::shell::Shell) -> Result<String, String> + Send + Sync;

pub type CredentialsFn =
    dyn Fn(&meter::SignIn, &malakt_ai::shell::Shell) -> Result<String, String> + Send + Sync;

struct SharedUsage(Entity<Usage>);

impl Global for SharedUsage {}

pub fn init(config: AiConfig, cx: &mut App) {
    let usage = cx.new(|_| Usage {
        config,
        talk: Arc::new(meter::talk),
        meters: HashMap::new(),
        rows: HashMap::new(),
        prices: None,
        prices_loading: false,
        prices_error: None,
        codex_profile: None,
        agent_profiles: HashMap::new(),
        credentials: Arc::new(|sign_in: &meter::SignIn, shell: &malakt_ai::shell::Shell| {
            sign_in.read(shell)
        }),
        run: Arc::new(meter::run_in),
        _codex_watch: None,
    });
    cx.set_global(SharedUsage(usage));
    crate::ipc::on_note(
        RECORDED_NOTE,
        |body, _, cx| {
            let Some(service) = body["service"]
                .as_str()
                .and_then(|name| SERVICES.into_iter().find(|s| *s == name))
            else {
                return;
            };
            shared(cx).update(cx, |usage, cx| {
                if usage.rows.contains_key(service) {
                    usage.reload(service, cx);
                    cx.notify();
                }
            });
        },
        cx,
    );
    crate::ipc::on_note(
        METER_NOTE,
        |body, _, cx| {
            let Some(plan) = body["plan"].as_str().and_then(Plan::named) else {
                return;
            };
            let read = match serde_json::from_value::<Meter>(body["meter"].clone()) {
                Ok(meter) => Ok(meter),
                Err(_) => Err(body["error"].as_str().unwrap_or_default().to_owned()),
            };
            shared(cx).update(cx, |usage, cx| {
                usage.took(plan, read);
                cx.notify();
            });
        },
        cx,
    );
    crate::ipc::on_note(
        ASK_NOTE,
        |body, from, cx| {
            let Some(plan) = body["plan"].as_str().and_then(Plan::named) else {
                return;
            };
            if crate::ipc::is_child(cx) {
                return;
            }
            let ask = body["ask"].as_str().unwrap_or_default().to_owned();
            let profile = body["profile"].as_str().map(str::to_owned);
            shared(cx).update(cx, |usage, cx| {
                if plan.runs_agent() {
                    usage.agent_profiles.insert(plan, profile);
                }
                match ask.as_str() {
                    ASK_USED => usage.soon(plan, cx),
                    ASK_RETRY => usage.retry(Billing::Plan(plan), cx),
                    _ => {
                        usage.opened(Billing::Plan(plan), cx);
                        if !usage.meter_loading(plan) {
                            usage.tell(plan, Some(from), cx);
                        }
                    }
                }
            });
        },
        cx,
    );
}

pub fn start(cx: &mut App) {
    let Some(usage) = present(cx) else {
        return;
    };
    let plans = signed_plans(&usage.read(cx).config);
    let terms = cx
        .try_global::<crate::term::SharedTerms>()
        .map(|t| t.0.clone());
    usage.update(cx, |usage, cx| {
        if let Some(terms) = terms {
            usage.codex_profile = codex_profile(terms.read(cx));
            usage._codex_watch = Some(cx.observe(&terms, |usage, terms, cx| {
                let wanted = codex_profile(terms.read(cx));
                usage.follow_codex_shell(wanted, cx)
            }));
        }
        for plan in plans {
            usage.ensure(Billing::Plan(plan), cx);
        }
    });
}

fn codex_profile(terms: &crate::term::Terms) -> Option<String> {
    terms
        .usage_profile
        .clone()
        .or_else(|| terms.ai_profile.clone())
}

fn signed_plans(config: &AiConfig) -> Vec<Plan> {
    [Plan::ChatGpt, Plan::Cursor, Plan::Go]
        .into_iter()
        .filter(|plan| {
            keys::lookup(&*config.keys, plan.provider(), |n| (config.env)(n))
                .ok()
                .flatten()
                .is_some()
        })
        .collect()
}

pub fn shared(cx: &App) -> Entity<Usage> {
    cx.global::<SharedUsage>().0.clone()
}

pub fn present(cx: &App) -> Option<Entity<Usage>> {
    cx.try_global::<SharedUsage>().map(|u| u.0.clone())
}

pub fn set_claude_credentials(read: Arc<CredentialsFn>, cx: &mut App) {
    shared(cx).update(cx, |usage, _| usage.credentials = read);
}

pub fn set_shell_run(run: Arc<RunFn>, cx: &mut App) {
    shared(cx).update(cx, |usage, _| usage.run = run);
}

pub fn set_talk(talk: Arc<TalkFn>, cx: &mut App) {
    shared(cx).update(cx, |usage, _| usage.talk = talk);
}

pub fn record(service: &'static str, model: &str, tokens: Tokens, cx: &mut App) {
    let spent = Spent {
        input: tokens.input,
        output: tokens.output,
        cache_read: tokens.cache_read,
        cache_write: tokens.cache_write,
        reported: tokens.cost,
    };
    let Some(usage) = present(cx) else {
        return;
    };
    let written =
        crate::db::shared(cx)
            .read(cx)
            .store
            .add_ai_usage(&today(), service, model, &spent);
    let recorded = written.is_ok();
    usage.update(cx, |usage, cx| {
        match written {
            Ok(()) => usage.reload(service, cx),
            Err(e) => {
                usage.rows.insert(
                    service,
                    Err(format!("API 料金を記録できませんでした: {e}").into()),
                );
            }
        }
        cx.notify();
    });
    if recorded {
        crate::ipc::send_note(
            None,
            RECORDED_NOTE,
            serde_json::json!({ "service": service }),
            cx,
        );
    }
}

pub fn used(plan: Plan, cx: &mut App) {
    if let Some(usage) = present(cx) {
        usage.update(cx, |usage, cx| usage.soon(plan, cx));
    }
}

impl Usage {
    fn prices_path(&self) -> PathBuf {
        self.config.files.join(PRICES_FILE)
    }

    pub fn meter(&self, plan: Plan) -> Option<&Meter> {
        self.meters.get(&plan).and_then(|f| f.meter.as_ref())
    }

    pub fn meter_error(&self, plan: Plan) -> Option<SharedString> {
        self.meters.get(&plan).and_then(|f| f.error.clone())
    }

    pub fn meter_error_note(&self, plan: Plan) -> Option<SharedString> {
        self.meters.get(&plan).and_then(|f| f.note.clone())
    }

    pub fn meter_loading(&self, plan: Plan) -> bool {
        self.meters.get(&plan).is_some_and(|f| f.loading)
    }

    fn reload(&mut self, service: &'static str, cx: &mut Context<Self>) {
        let rows = crate::db::shared(cx)
            .read(cx)
            .store
            .ai_usage_since(service, &month_start())
            .map_err(|e| format!("API 料金の記録を読めませんでした: {e}").into());
        let unpriced = rows.as_ref().is_ok_and(|rows| rows.iter().any(counted));
        self.rows.insert(service, rows);
        if unpriced && self.prices.is_none() && !self.prices_loading && self.prices_error.is_none()
        {
            self.load_prices(cx);
        }
    }

    pub fn bill(&self, service: &'static str) -> Result<Option<Bill>, SharedString> {
        match self.rows.get(service) {
            None => Ok(None),
            Some(Err(e)) => Err(e.clone()),
            Some(Ok(rows)) => match bill(rows, self.prices.as_deref(), &today()) {
                Some(bill) => Ok(Some(bill)),
                None => match &self.prices_error {
                    Some(e) => Err(e.clone()),
                    None => Ok(None),
                },
            },
        }
    }

    fn ensure(&mut self, billing: Billing, cx: &mut Context<Self>) {
        match billing {
            Billing::Plan(plan) => {
                if self
                    .meters
                    .get(&plan)
                    .is_none_or(|f| f.at.is_none() && !f.loading)
                {
                    self.read(plan, ASK_OPENED, Duration::ZERO, cx);
                }
            }
            Billing::Api(service) => {
                if !self.rows.contains_key(service) {
                    self.reload(service, cx);
                    cx.notify();
                }
            }
            Billing::Free => {}
        }
    }

    pub fn opened(&mut self, billing: Billing, cx: &mut Context<Self>) {
        match billing {
            Billing::Plan(plan) => {
                let fresh = self
                    .meters
                    .get(&plan)
                    .is_some_and(|f| f.loading || f.at.is_some_and(|at| at.elapsed() < GAP));
                if !fresh {
                    self.read(plan, ASK_OPENED, Duration::ZERO, cx);
                }
            }
            Billing::Api(service) => {
                if self.prices.is_none() && !self.prices_loading {
                    self.prices_error = None;
                }
                self.reload(service, cx);
                cx.notify();
            }
            Billing::Free => {}
        }
    }

    pub fn retry(&mut self, billing: Billing, cx: &mut Context<Self>) {
        match billing {
            Billing::Plan(plan) => self.read(plan, ASK_RETRY, RETRY_SHOWN, cx),
            Billing::Api(service) => {
                self.prices_error = None;
                self.reload(service, cx);
                cx.notify();
            }
            Billing::Free => {}
        }
    }

    fn asks(&self, plan: Plan, ask: &str, cx: &mut Context<Self>) -> bool {
        crate::ipc::is_child(cx)
            && crate::ipc::send_note(
                None,
                ASK_NOTE,
                serde_json::json!({
                    "plan": plan.name(),
                    "ask": ask,
                    "profile": self.agent_profiles.get(&plan).cloned().flatten(),
                }),
                cx,
            )
    }

    fn read(&mut self, plan: Plan, ask: &str, shown: Duration, cx: &mut Context<Self>) {
        if self.asks(plan, ask, cx) {
            self.meters.entry(plan).or_default().loading = true;
            cx.notify();
        } else {
            self.fetch(plan, shown, cx);
        }
    }

    fn tell(&self, plan: Plan, to: Option<u64>, cx: &mut Context<Self>) {
        let Some(entry) = self.meters.get(&plan) else {
            return;
        };
        let told = match (&entry.error, &entry.meter) {
            (Some(error), _) => serde_json::json!({
                "plan": plan.name(),
                "error": malakt_ai::fault(error, entry.note.as_deref().unwrap_or_default()),
            }),
            (None, meter) => serde_json::json!({ "plan": plan.name(), "meter": meter }),
        };
        crate::ipc::send_note(to, METER_NOTE, told, cx);
    }

    fn use_profile(&mut self, plan: Plan, profile: Option<String>, cx: &mut Context<Self>) {
        if self.agent_profiles.get(&plan) == Some(&profile) {
            return;
        }
        let known = self.agent_profiles.insert(plan, profile).is_some();
        if known && self.meters.contains_key(&plan) {
            self.read(plan, ASK_OPENED, Duration::ZERO, cx);
        }
    }

    fn follow_codex_shell(&mut self, wanted: Option<String>, cx: &mut Context<Self>) {
        if wanted == self.codex_profile {
            return;
        }
        self.codex_profile = wanted;
        if self.meters.contains_key(&Plan::ChatGpt) && !crate::ipc::is_child(cx) {
            self.fetch(Plan::ChatGpt, Duration::ZERO, cx);
        }
    }

    fn took(&mut self, plan: Plan, read: Result<Meter, String>) {
        let entry = self.meters.entry(plan).or_default();
        entry.at = Some(Instant::now());
        entry.loading = false;
        match read {
            Ok(meter) => {
                entry.meter = Some(meter);
                entry.error = None;
                entry.note = None;
            }
            Err(e) => {
                entry.error = Some(malakt_ai::brief(&e).to_owned().into());
                entry.note = malakt_ai::shell::wsl_refusal_note_in(&e).map(|n| n.to_owned().into());
            }
        }
    }

    fn soon(&mut self, plan: Plan, cx: &mut Context<Self>) {
        if self.asks(plan, ASK_USED, cx) {
            return;
        }
        let entry = self.meters.entry(plan).or_default();
        if entry.later.is_some() {
            return;
        }
        let wait = entry
            .at
            .map_or(SETTLE, |at| GAP.saturating_sub(at.elapsed()).max(SETTLE));
        entry.later = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |usage, cx| {
                if let Some(entry) = usage.meters.get_mut(&plan) {
                    entry.later = None;
                }
                usage.fetch(plan, Duration::ZERO, cx);
            });
        }));
    }

    fn fetch(&mut self, plan: Plan, shown: Duration, cx: &mut Context<Self>) {
        let entry = self.meters.entry(plan).or_default();
        if entry.loading {
            entry.again = true;
            return;
        }
        entry.loading = true;
        cx.notify();
        let (config, talk) = (self.config.clone(), self.talk.clone());
        let credentials = self.credentials.clone();
        let run = self.run.clone();
        let shell = if plan.runs_agent() {
            let profile = self.agent_profiles.get(&plan).cloned().flatten();
            crate::term::profile_shell(profile.as_deref(), cx)
        } else {
            crate::term::usage_shell(cx)
        };
        cx.spawn(async move |this, cx| {
            let shown = cx.background_executor().timer(shown);
            let read = cx
                .background_executor()
                .spawn(
                    async move { read_meter(plan, &config, &shell, &*talk, &*credentials, &*run) },
                )
                .await;
            shown.await;
            let _ = this.update(cx, |usage, cx| {
                usage.took(plan, read);
                usage.tell(plan, None, cx);
                let entry = usage.meters.entry(plan).or_default();
                if std::mem::take(&mut entry.again) {
                    usage.fetch(plan, Duration::ZERO, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_prices(&mut self, cx: &mut Context<Self>) {
        self.prices_loading = true;
        let path = self.prices_path();
        let get = self.config.get.clone();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { read_prices(&path, &*get) })
                .await;
            let _ = this.update(cx, |usage, cx| {
                usage.prices_loading = false;
                match loaded {
                    Ok(prices) => {
                        usage.prices = Some(Arc::new(prices));
                        usage.prices_error = None;
                    }
                    Err(e) => usage.prices_error = Some(e.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn read_meter(
    plan: Plan,
    config: &AiConfig,
    shell: &malakt_ai::shell::Shell,
    talk: &meter::TalkDyn<'_>,
    credentials: &CredentialsFn,
    run: &RunFn,
) -> Result<Meter, String> {
    let found = keys::lookup(&*config.keys, plan.provider(), |n| (config.env)(n))?;
    match plan {
        Plan::Codex => meter::codex(env!("CARGO_PKG_VERSION"), None, shell, talk),
        Plan::ClaudeCode => {
            let text = credentials(&meter::CLAUDE_SIGN_IN, shell)?;
            meter::claude_code(&text, malakt_core::now_ms(), &*config.get)
        }
        Plan::GrokBuild => {
            let text = credentials(&meter::GROK_SIGN_IN, shell)?;
            meter::grok_build(&text, malakt_core::now_ms() / 1000, &*config.get)
        }
        Plan::Antigravity => {
            let output = run(meter::AGY_USAGE, shell)
                .map_err(|e| format!("{e}。agy を最新にして、サインインしてください"))?;
            meter::antigravity_meter(&output)
        }
        Plan::ChatGpt => {
            let email = malakt_ai::chatgpt::Account::load(&*config.keys)?.and_then(|a| a.email);
            meter::codex(env!("CARGO_PKG_VERSION"), email.as_deref(), shell, talk)
        }
        Plan::Cursor => {
            let (key, _) = found.ok_or("Cursor の API キーがありません")?;
            let post = |url: &str, headers: &[(&'static str, String)], body: &serde_json::Value| {
                (config.post)(url, headers, body, &|_| {})
            };
            meter::cursor(&key, &post)
        }
        Plan::Go => {
            let (key, _) = found.ok_or("OpenCode の API キーがありません")?;
            meter::opencode_go(&key, &*config.get)
        }
    }
}

fn read_prices(path: &std::path::Path, get: &crate::ai::GetFn) -> Result<Prices, String> {
    let cached = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Prices>(&text).ok());
    let age = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|at| SystemTime::now().duration_since(at).ok());
    if let (Some(prices), Some(age)) = (&cached, age) {
        if age < PRICES_AGE {
            return Ok(prices.clone());
        }
    }
    let fetched = get(meter::PRICES_URL, &[]).and_then(|text| {
        serde_json::from_str::<serde_json::Value>(&text)
            .map_err(|_| "モデルの単価の一覧を読めませんでした".to_owned())
    });
    match (fetched, cached) {
        (Ok(catalog), _) => {
            let prices = meter::prices(&catalog, &SERVICES);
            let text = serde_json::to_string(&prices).map_err(|e| e.to_string())?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)
                    .map_err(|e| format!("{} を作れませんでした: {e}", dir.display()))?;
            }
            std::fs::write(path, text)
                .map_err(|e| format!("{} に書けませんでした: {e}", path.display()))?;
            Ok(prices)
        }
        (Err(_), Some(prices)) => Ok(prices),
        (Err(_), None) => Err("モデルの単価を読めませんでした".to_owned()),
    }
}

fn ring(percent: f64, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let color = tone(percent, cx);
    div()
        .relative()
        .size(px(16.))
        .child(crate::clock::thin_ring(
            used_fraction(percent),
            color,
            theme.muted,
            px(2.5),
        ))
        .into_any_element()
}

fn left_text(used: f64) -> String {
    format!("残り {}", left_percent(used))
}

fn left_percent(used: f64) -> String {
    format!("{:.0}%", (100. - used).clamp(0., 100.))
}

fn used_fraction(used: f64) -> f32 {
    (used / 100.).clamp(0., 1.) as f32
}

fn tone(percent: f64, cx: &App) -> Hsla {
    let theme = cx.theme();
    if percent >= 100. {
        theme.danger
    } else if percent >= 80. {
        theme.warning
    } else {
        theme.primary
    }
}

fn source_of(key: &KeyState) -> Option<Source> {
    match key {
        KeyState::Present { source, .. } => Some(*source),
        _ => None,
    }
}

pub const SHELL_LABEL: &str = "シェル";

fn shell_line(shell: &str, cx: &App) -> impl IntoElement {
    line(
        SHELL_LABEL,
        div()
            .text_color(cx.theme().foreground)
            .child(shell.to_owned()),
        cx,
    )
    .id("ai-context-shell")
    .aria_label(format!("{SHELL_LABEL} {shell}"))
    .test_support()
}

fn context_pill(context: ContextSize, shell: Option<String>, cx: &App) -> AnyElement {
    let text = context.text();
    let label = format!("{CONTEXT_LABEL} {text}");
    gpui_kit::component::popover::Popover::new("ai-context-menu")
        .anchor(Anchor::BottomLeft)
        .p_0()
        .w(px(300.))
        .trigger(
            button("ai-context")
                .ghost()
                .small()
                .h(px(28.))
                .px_2()
                .tooltip(label.clone())
                .child(
                    div()
                        .id("ai-context-face")
                        .mono_font(cx)
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .aria_label(label)
                        .child(text)
                        .test_support(),
                )
                .on_click(|_, _, _| {}),
        )
        .content(move |_, _, cx| {
            div()
                .px_4()
                .py_3()
                .flex()
                .flex_col()
                .gap_3()
                .child(context_gauge(&context, cx))
                .when_some(shell.as_deref(), |d, shell| d.child(shell_line(shell, cx)))
                .into_any_element()
        })
        .into_any_element()
}

pub fn part_label(part: Part) -> &'static str {
    match part {
        Part::System => "システムプロンプト",
        Part::Skills => "スキル",
        Part::Tools => "ツール定義",
        Part::Plugins => "プラグインのツール",
        Part::Index => "会話の索引",
        Part::Notes => "アプリの補足",
        Part::Talk => "会話",
        Part::Results => "ツールの結果",
        Part::Files => "添付ファイル",
    }
}

fn part_color(part: Part, cx: &App) -> Hsla {
    let theme = cx.theme();
    match part {
        Part::System => theme.muted_foreground,
        Part::Skills => theme.green,
        Part::Tools => theme.magenta,
        Part::Plugins => theme.red_light,
        Part::Index => theme.cyan,
        Part::Notes => theme.yellow_light,
        Part::Talk => theme.blue,
        Part::Results => theme.yellow,
        Part::Files => theme.red,
    }
}

fn context_gauge(context: &ContextSize, cx: &App) -> Div {
    let theme = cx.theme();
    let text = context.text();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(priced("ai-usage-context", CONTEXT_LABEL, text, cx).test_support())
        .child(
            div()
                .id("ai-context-bar")
                .h(px(6.))
                .w_full()
                .flex()
                .gap(px(2.))
                .children(context.parts.iter().map(|(part, size)| {
                    div()
                        .id(("ai-context-fill", *part as usize))
                        .flex_shrink(1.)
                        .min_w(px(2.))
                        .h_full()
                        .rounded_full()
                        .bg(part_color(*part, cx))
                        .w(relative(context.share(*size)))
                        .test_support()
                }))
                .child(div().flex_1().h_full().rounded_full().bg(theme.muted))
                .test_support(),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(context.parts.iter().map(|(part, size)| {
                    let label = part_label(*part);
                    let count = short_count(*size);
                    div()
                        .id(("ai-context-part", *part as usize))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .aria_label(format!("{label} {count}"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div()
                                        .flex_none()
                                        .size(px(8.))
                                        .rounded(px(2.))
                                        .bg(part_color(*part, cx)),
                                )
                                .child(div().truncate().child(label)),
                        )
                        .child(number(count, cx))
                        .test_support()
                })),
        )
}

pub fn pill(
    provider: Provider,
    key: &KeyState,
    context: Option<ContextSize>,
    agent: Option<AgentShell>,
    cx: &mut App,
) -> Option<AnyElement> {
    let source = source_of(key);
    let billing = billing(provider);
    let shell = agent.as_ref().map(|a| a.label.clone());
    if source.is_none() || billing == Billing::Free {
        return context.map(|context| context_pill(context, shell, cx));
    }
    let usage = present(cx)?;
    if let (Billing::Plan(plan), Some(agent)) = (billing, &agent) {
        let moved =
            plan.runs_agent() && usage.read(cx).agent_profiles.get(&plan) != Some(&agent.profile);
        if moved {
            let (usage, profile) = (usage.clone(), agent.profile.clone());
            cx.defer(move |cx| usage.update(cx, |u, cx| u.use_profile(plan, profile, cx)));
        }
    }
    let started = usage.read(cx).started(billing);
    if !started {
        cx.defer({
            let usage = usage.clone();
            move |cx| usage.update(cx, |u, cx| u.ensure(billing, cx))
        });
    }
    let shown = usage.read(cx);
    let (face, label): (AnyElement, String) = match billing {
        Billing::Plan(plan) => {
            let meter = shown.meter(plan);
            let percent = meter.map_or(0., Meter::peak);
            let left = left_text(percent);
            let label = match meter {
                Some(_) => format!("使用量 {left}"),
                None => "使用量".into(),
            };
            let face = div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(ring(percent, cx))
                .when(meter.is_some(), |d| d.child(left.clone()))
                .into_any_element();
            (face, label)
        }
        Billing::Api(service) => {
            let text = match shown.bill(service) {
                Ok(Some(bill)) => money(bill.month, false),
                Ok(None) => "…".into(),
                Err(_) => "$—".into(),
            };
            (
                div().child(text.clone()).into_any_element(),
                format!("API 料金 {text}"),
            )
        }
        Billing::Free => return None,
    };
    let opened = usage.downgrade();
    let shown_context = context.clone();
    Some(
        div()
            .id("ai-usage-hover")
            .flex_none()
            .tooltip(move |window, cx| {
                let context = shown_context.clone();
                gpui_kit::component::tooltip::Tooltip::element(move |_, cx| {
                    tip(billing, context.clone(), cx)
                })
                .build(window, cx)
            })
            .child(
                gpui_kit::component::popover::Popover::new("ai-usage-menu")
                    .anchor(Anchor::BottomLeft)
                    .p_0()
                    .w(px(300.))
                    .on_open_change(move |open, _, cx| {
                        if *open {
                            let _ = opened.update(cx, |u, cx| u.opened(billing, cx));
                        }
                    })
                    .trigger(
                        button("ai-usage")
                            .ghost()
                            .small()
                            .h(px(28.))
                            .px_2()
                            .child(
                                div()
                                    .id("ai-usage-face")
                                    .aria_label(label)
                                    .child(face)
                                    .test_support(),
                            )
                            .on_click(|_, _, _| {}),
                    )
                    .content(move |_, _, cx| {
                        panel(provider, billing, context.clone(), shell.clone(), cx)
                    }),
            )
            .into_any_element(),
    )
}

fn tip_lines(billing: Billing, usage: &Usage) -> Vec<(String, Option<String>)> {
    match billing {
        Billing::Plan(plan) => match usage.meter(plan) {
            Some(meter) => {
                let now = now_unix();
                let mut lines: Vec<(String, Option<String>)> = meter
                    .windows
                    .iter()
                    .map(|w| {
                        (
                            format!("{} {}", w.label, left_text(w.percent)),
                            w.resets_at.map(|at| reset_label(at, now)),
                        )
                    })
                    .collect();
                if let Some(spend) = &meter.spend {
                    let text = match spend.limit {
                        Some(limit) => {
                            format!("{} / {}", money(spend.used, false), money(limit, false))
                        }
                        None => money(spend.used, false),
                    };
                    lines.push((format!("従量 {text}"), None));
                }
                lines
            }
            None => vec![(
                usage
                    .meter_error(plan)
                    .map_or_else(|| "使用量".to_owned(), |e| e.to_string()),
                None,
            )],
        },
        Billing::Api(service) => match usage.bill(service) {
            Ok(Some(bill)) => vec![
                (format!("今日 {}", money(bill.today, bill.estimated)), None),
                (
                    format!(
                        "{} 月 {}",
                        chrono::Local::now().month(),
                        money(bill.month, bill.estimated)
                    ),
                    None,
                ),
            ],
            Ok(None) => vec![("API 料金".to_owned(), None)],
            Err(e) => vec![(e.to_string(), None)],
        },
        Billing::Free => Vec::new(),
    }
}

fn tip(billing: Billing, context: Option<ContextSize>, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let mut lines = tip_lines(billing, shared(cx).read(cx));
    if let Some(context) = context {
        lines.push((format!("{CONTEXT_LABEL} {}", context.text()), None));
    }
    div()
        .id("ai-usage-tip")
        .max_w(px(320.))
        .flex()
        .flex_col()
        .gap_1p5()
        .children(lines.into_iter().enumerate().map(|(ix, (main, sub))| {
            div()
                .id(("ai-usage-tip-line", ix))
                .aria_label(main.clone())
                .flex()
                .flex_col()
                .child(main)
                .when_some(sub, |d, sub| {
                    d.child(div().text_xs().text_color(muted).child(sub))
                })
                .test_support()
        }))
        .test_support()
        .into_any_element()
}

impl Usage {
    fn started(&self, billing: Billing) -> bool {
        match billing {
            Billing::Plan(plan) => self
                .meters
                .get(&plan)
                .is_some_and(|f| f.at.is_some() || f.loading),
            Billing::Api(service) => self.rows.contains_key(service),
            Billing::Free => true,
        }
    }
}

fn bar(ix: usize, percent: f64, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .id(("ai-usage-bar", ix))
        .h(px(6.))
        .w_full()
        .rounded_full()
        .bg(theme.muted)
        .child(
            div()
                .id(("ai-usage-used", ix))
                .h_full()
                .rounded_full()
                .bg(tone(percent, cx))
                .w(relative(used_fraction(percent)))
                .test_support(),
        )
        .test_support()
}

fn line(label: impl Into<SharedString>, right: impl IntoElement, cx: &App) -> Div {
    let theme = cx.theme();
    let label = label.into();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .text_sm()
        .child(div().min_w_0().truncate().child(label))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_none()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(right),
        )
}

fn priced(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    text: String,
    cx: &App,
) -> Stateful<Div> {
    let label = label.into();
    line(label.clone(), number(text.clone(), cx), cx)
        .id(id)
        .aria_label(format!("{label} {text}"))
}

fn number(text: String, cx: &App) -> Div {
    div()
        .mono_font(cx)
        .text_color(cx.theme().foreground)
        .child(text)
}

fn head(title: SharedString, sub: Option<String>, page: Option<String>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(div().flex().gap_1().child(title).when_some(sub, |d, sub| {
            d.child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(format!("· {sub}")),
            )
        }))
        .when_some(page, |d, page| {
            d.child(
                button("ai-usage-page")
                    .ghost()
                    .xsmall()
                    .icon(app_icon("external-link"))
                    .tooltip("使用量のページ")
                    .on_click(move |_, _, cx| cx.open_url(&page)),
            )
        })
}

fn panel(
    provider: Provider,
    billing: Billing,
    context: Option<ContextSize>,
    shell: Option<String>,
    cx: &App,
) -> AnyElement {
    let usage = usage_panel(provider, billing, cx);
    if context.is_none() && shell.is_none() {
        return usage;
    }
    div()
        .flex()
        .flex_col()
        .child(usage)
        .child(
            div()
                .px_4()
                .py_3()
                .flex()
                .flex_col()
                .gap_3()
                .border_t_1()
                .border_color(cx.theme().border)
                .when_some(context, |d, context| d.child(context_gauge(&context, cx)))
                .when_some(shell, |d, shell| d.child(shell_line(&shell, cx))),
        )
        .into_any_element()
}

pub const CONTEXT_LABEL: &str = "コンテキスト";

fn usage_panel(provider: Provider, billing: Billing, cx: &App) -> AnyElement {
    let theme = cx.theme().clone();
    let usage = shared(cx).read(cx);
    let body = div()
        .id("ai-usage-panel")
        .flex()
        .flex_col()
        .gap_3()
        .px_4()
        .py_3()
        .test_support();
    let error_line = |text: SharedString, note: Option<SharedString>, loading: bool| {
        div()
            .id("ai-usage-error")
            .aria_label(text.clone())
            .flex()
            .items_start()
            .gap_2()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(
                app_icon("circle-alert")
                    .size(px(14.))
                    .mt(px(3.))
                    .flex_none()
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .id("ai-usage-error-text")
                    .flex_1()
                    .min_w_0()
                    .child(text)
                    .when_some(note, |text, note| {
                        text.tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(note.clone())
                                .build(window, cx)
                        })
                    }),
            )
            .child(
                button("ai-usage-retry")
                    .ghost()
                    .xsmall()
                    .flex_none()
                    .icon(app_icon("rotate-cw"))
                    .tooltip("再読み込み")
                    .loading(loading)
                    .on_click(move |_, _, cx| {
                        shared(cx).update(cx, |usage, cx| usage.retry(billing, cx))
                    }),
            )
            .test_support()
    };
    match billing {
        Billing::Plan(plan) => {
            let fetch = usage.meters.get(&plan);
            let loading = fetch.is_some_and(|f| f.loading);
            let Some(meter) = usage.meter(plan) else {
                let body = body.child(head(provider.label().into(), None, None, cx));
                return match usage.meter_error(plan) {
                    Some(e) => body.child(error_line(e, usage.meter_error_note(plan), loading)),
                    None => body.child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("…"),
                    ),
                }
                .into_any_element();
            };
            let now = now_unix();
            let mut body = body.child(head(
                meter.service.clone().into(),
                meter.plan.clone(),
                Some(meter.page.clone()),
                cx,
            ));
            for (ix, window) in meter.windows.iter().enumerate() {
                let reset = window
                    .resets_at
                    .map(|at| reset_label(at, now))
                    .unwrap_or_default();
                body = body.child(
                    div()
                        .id(("ai-usage-window", ix))
                        .aria_label(format!("{} {}", window.label, left_text(window.percent)))
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(line(
                            window.label.clone(),
                            div()
                                .flex()
                                .gap_2()
                                .child(reset)
                                .child(number(left_text(window.percent), cx)),
                            cx,
                        ))
                        .child(bar(ix, window.percent, cx))
                        .test_support(),
                );
            }
            if let Some(spend) = &meter.spend {
                let text = match spend.limit {
                    Some(limit) => {
                        format!("{} / {}", money(spend.used, false), money(limit, false))
                    }
                    None => money(spend.used, false),
                };
                body = body.child(priced("ai-usage-spend", "従量", text, cx).test_support());
            }
            if let Some(e) = usage.meter_error(plan) {
                body = body.child(error_line(e, usage.meter_error_note(plan), loading));
            }
            body.into_any_element()
        }
        Billing::Api(service) => {
            let body = body.child(head(
                provider.label().into(),
                Some("API 料金".into()),
                None,
                cx,
            ));
            match usage.bill(service) {
                Err(e) => body.child(error_line(e, None, false)).into_any_element(),
                Ok(None) => body
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("…"),
                    )
                    .into_any_element(),
                Ok(Some(bill)) => {
                    let month = chrono::Local::now().month();
                    let mut body = body
                        .child(
                            priced(
                                "ai-usage-today",
                                "今日",
                                money(bill.today, bill.estimated),
                                cx,
                            )
                            .test_support(),
                        )
                        .child(
                            priced(
                                "ai-usage-month",
                                format!("{month} 月"),
                                money(bill.month, bill.estimated),
                                cx,
                            )
                            .test_support(),
                        );
                    if !bill.models.is_empty() {
                        let mut list = div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .pt_2()
                            .border_t_1()
                            .border_color(theme.border);
                        for (ix, (model, cost)) in bill.models.iter().enumerate() {
                            let text = cost.map_or("—".into(), |c| money(c, bill.estimated));
                            list = list.child(
                                priced(
                                    ("ai-usage-model", ix),
                                    malakt_ai::provider::display_name(model),
                                    text,
                                    cx,
                                )
                                .test_support(),
                            );
                        }
                        body = body.child(list);
                    }
                    body.into_any_element()
                }
            }
        }
        Billing::Free => body.into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        asks_usage, bill, billing, left_percent, left_text, money, reset_label, used_fraction,
        Billing, Plan, Prices, Provider, UsageRow,
    };

    #[test]
    fn usage_is_told_by_what_is_left() {
        assert_eq!(left_text(12.), "残り 88%");
        assert_eq!(left_percent(12.), "88%");
        assert_eq!(used_fraction(12.), 0.12);
    }
    use chrono::TimeZone;

    fn row(day: &str, model: &str, input: u64, reported: f64) -> UsageRow {
        UsageRow {
            day: day.into(),
            service: "anthropic".into(),
            model: model.into(),
            requests: 1,
            input,
            reported,
            ..UsageRow::default()
        }
    }

    #[test]
    fn the_bill_adds_reported_and_estimated_costs_by_day_and_model() {
        let mut prices = Prices::new();
        prices.insert(
            "anthropic".into(),
            [(
                "q7xk2mvp".to_owned(),
                malakt_ai::usage::Price {
                    input: 2.,
                    output: 10.,
                    cache_read: None,
                    cache_write: None,
                },
            )]
            .into(),
        );
        let rows = [
            row("2026-12-01", "q7xk2mvp", 1_000_000, 0.),
            row("2026-12-09", "q7xk2mvp", 500_000, 0.),
            row("2026-12-09", "r4tn", 0, 0.5),
            row("2026-12-09", "x5gt", 10, 0.),
        ];
        let bill = bill(&rows, Some(&prices), "2026-12-09").unwrap();
        assert!(bill.estimated);
        assert!((bill.month - 3.5).abs() < 1e-9);
        assert!((bill.today - 1.5).abs() < 1e-9);
        assert_eq!(bill.models[0].0, "q7xk2mvp");
        assert_eq!(bill.models[2], ("x5gt".to_owned(), None));
        assert_eq!(super::bill(&rows, None, "2026-12-09"), None);
        let reported = [row("2026-12-09", "r4tn", 0, 0.25)];
        let only = super::bill(&reported, None, "2026-12-09").unwrap();
        assert!(!only.estimated);
        assert_eq!(money(only.month, only.estimated), "$0.25");
    }

    #[test]
    fn money_and_reset_times_are_short() {
        assert_eq!(money(12.481, true), "約 $12.48");
        assert_eq!(money(0.004, false), "<$0.01");
        assert_eq!(money(0., false), "$0.00");
        let now = chrono::Local
            .with_ymd_and_hms(2026, 12, 9, 13, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        assert_eq!(
            reset_label(now + 5 * 3600 + 40 * 60, now),
            "18:40 にリセット"
        );
        assert_eq!(
            reset_label(now + 4 * 86_400 + 20 * 3600, now),
            "12/14 (月) 9:00 にリセット"
        );
    }

    #[test]
    fn each_service_is_billed_by_plan_or_by_api() {
        assert_eq!(billing(Provider::ChatGpt), Billing::Plan(Plan::ChatGpt));
        assert_eq!(billing(Provider::OpenAi), Billing::Api("openai"));
        assert_eq!(billing(Provider::Cursor), Billing::Plan(Plan::Cursor));
        assert_eq!(billing(Provider::OpenCodeGo), Billing::Plan(Plan::Go));
        use super::{agent, AGY_AGENT, CLAUDE_AGENT, CODEX_AGENT, CURSOR_AGENT, GROK_AGENT};
        assert_eq!(billing(agent(GROK_AGENT)), Billing::Plan(Plan::GrokBuild));
        assert_eq!(billing(agent(AGY_AGENT)), Billing::Plan(Plan::Antigravity));
        assert_eq!(billing(agent(CODEX_AGENT)), Billing::Plan(Plan::Codex));
        assert_eq!(
            billing(agent(CLAUDE_AGENT)),
            Billing::Plan(Plan::ClaudeCode)
        );
        assert_eq!(billing(agent(CURSOR_AGENT)), Billing::Plan(Plan::Cursor));
        assert!(Plan::ALL.iter().all(|p| Plan::named(p.name()) == Some(*p)));
        assert_eq!(billing(Provider::Local), Billing::Free);
        assert!(asks_usage(Provider::OpenCode));
        assert!(!asks_usage(Provider::Claude));
        assert!(!asks_usage(Provider::Compat(
            &malakt_ai::provider::Compat::BUILT_IN[5]
        )));
    }
}
