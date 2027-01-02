use malakt_words::{mark, say, tell};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use chrono::{Datelike, TimeZone, Timelike};
use malakt_core::ai_usage::UsageRow;
use serde_json::{json, Value};

use crate::context::{short_count, ContextSize, Part};
use crate::provider::Provider;
use crate::usage::{self as meter, How, Meter, Prices, Tokens};

pub const PRICES_AGE: Duration = Duration::from_secs(24 * 60 * 60);
pub const PRICES_FILE: &str = "model-prices.json";
pub const SERVICES: [&str; 9] = [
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
    OpenCode,
    Codex,
    ClaudeCode,
    CursorAgent,
    GrokBuild,
    Antigravity,
    Muse,
}

impl Plan {
    const ALL: [Plan; 10] = [
        Plan::ChatGpt,
        Plan::Cursor,
        Plan::Go,
        Plan::OpenCode,
        Plan::Codex,
        Plan::ClaudeCode,
        Plan::CursorAgent,
        Plan::GrokBuild,
        Plan::Antigravity,
        Plan::Muse,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Plan::ChatGpt => "chatgpt",
            Plan::Cursor => "cursor",
            Plan::Go => "go",
            Plan::OpenCode => "opencode",
            Plan::Codex => "codex",
            Plan::ClaudeCode => "claude-code",
            Plan::CursorAgent => "cursor-agent",
            Plan::GrokBuild => "grok-build",
            Plan::Antigravity => "antigravity",
            Plan::Muse => "muse",
        }
    }

    pub fn needs_official_usage(self) -> bool {
        matches!(
            self,
            Plan::ClaudeCode | Plan::GrokBuild | Plan::CursorAgent | Plan::Cursor | Plan::OpenCode
        )
    }

    pub fn unreadable(self) -> bool {
        self == Plan::Cursor
    }

    pub fn page(self) -> &'static str {
        match self {
            Plan::ChatGpt | Plan::Codex => meter::CODEX_PAGE,
            Plan::Cursor | Plan::CursorAgent => meter::CURSOR_PAGE,
            Plan::Go | Plan::OpenCode => meter::GO_PAGE,
            Plan::ClaudeCode => meter::CLAUDE_PAGE,
            Plan::GrokBuild => meter::GROK_PAGE,
            Plan::Antigravity => meter::AGY_PAGE,
            Plan::Muse => meter::MUSE_PAGE,
        }
    }

    pub fn runs_agent(self) -> bool {
        matches!(
            self,
            Plan::OpenCode
                | Plan::Codex
                | Plan::ClaudeCode
                | Plan::CursorAgent
                | Plan::GrokBuild
                | Plan::Antigravity
                | Plan::Muse
        )
    }

    pub fn named(name: &str) -> Option<Plan> {
        Plan::ALL.into_iter().find(|plan| plan.name() == name)
    }

    pub fn provider(self) -> Provider {
        match self {
            Plan::ChatGpt => Provider::ChatGpt,
            Plan::Cursor => Provider::Cursor,
            Plan::Go => Provider::OpenCodeGo,
            Plan::OpenCode => agent(OPENCODE_AGENT),
            Plan::Codex => agent(CODEX_AGENT),
            Plan::ClaudeCode => agent(CLAUDE_AGENT),
            Plan::CursorAgent => agent(CURSOR_AGENT),
            Plan::GrokBuild => agent(GROK_AGENT),
            Plan::Antigravity => agent(AGY_AGENT),
            Plan::Muse => agent(MUSE_AGENT),
        }
    }
}

const OPENCODE_AGENT: &str = "acp-opencode";
const GO_MODELS: &str = "opencode-go/";
const CODEX_AGENT: &str = "acp-codex";
pub const CLAUDE_AGENT: &str = "acp-claude";
const CURSOR_AGENT: &str = "acp-cursor";
const GROK_AGENT: &str = "acp-grok-v1";
const AGY_AGENT: &str = "acp-agy";
const MUSE_AGENT: &str = "acp-muse";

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

pub fn billing(provider: Provider, model: &str) -> Billing {
    match provider {
        provider if provider.as_str() == OPENCODE_AGENT && model.starts_with(GO_MODELS) => {
            Billing::Plan(Plan::OpenCode)
        }
        Provider::ChatGpt => Billing::Plan(Plan::ChatGpt),
        Provider::Cursor | Provider::GrokBuild => Billing::Plan(Plan::Cursor),
        Provider::OpenCodeGo => Billing::Plan(Plan::Go),
        provider if provider.as_str() == CODEX_AGENT => Billing::Plan(Plan::Codex),
        provider if provider.as_str() == CLAUDE_AGENT => Billing::Plan(Plan::ClaudeCode),
        provider if provider.as_str() == CURSOR_AGENT => Billing::Plan(Plan::CursorAgent),
        provider if provider.as_str() == GROK_AGENT => Billing::Plan(Plan::GrokBuild),
        provider if provider.as_str() == AGY_AGENT => Billing::Plan(Plan::Antigravity),
        provider if provider.as_str() == MUSE_AGENT => Billing::Plan(Plan::Muse),
        provider => meter::price_service(provider).map_or(Billing::Free, Billing::Api),
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bill {
    pub today: f64,
    pub month: f64,
    pub estimated: bool,
    pub models: Vec<(String, Option<f64>)>,
}

pub fn counted(row: &UsageRow) -> bool {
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
            price.map(|p| meter::cost(&tokens, &meter::sent_price(&row.service, *p)))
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
        say!("約 {text}", text)
    } else {
        text
    }
}

const WEEKDAYS: [&str; 7] = [
    mark!("月"),
    mark!("火"),
    mark!("水"),
    mark!("木"),
    mark!("金"),
    mark!("土"),
    mark!("日"),
];

pub fn reset_label(at: i64, now: i64) -> String {
    let local = |t: i64| chrono::Local.timestamp_opt(t, 0).single();
    let (Some(at), Some(now)) = (local(at), local(now)) else {
        return String::new();
    };
    let time = format!("{}:{:02}", at.hour(), at.minute());
    if at.date_naive() == now.date_naive() {
        say!("{time} にリセット", time)
    } else {
        say!(
            "{month}/{day} ({weekday}) {time} にリセット",
            month = at.month(),
            day = at.day(),
            weekday = tell(WEEKDAYS[at.weekday().num_days_from_monday() as usize]),
            time
        )
    }
}

fn month_name(day: chrono::NaiveDate) -> String {
    match malakt_words::counts_months(malakt_words::shown()) {
        true => day.month().to_string(),
        false => day.format("%b").to_string(),
    }
}

pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

pub fn month_start() -> String {
    chrono::Local::now().format("%Y-%m-01").to_string()
}

pub fn now_unix() -> i64 {
    chrono::Local::now().timestamp()
}

fn kept_prices(path: &std::path::Path) -> Option<Prices> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn fresh_prices(path: &std::path::Path) -> Option<Prices> {
    let written = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let age = SystemTime::now().duration_since(written).ok()?;
    (age < PRICES_AGE).then(|| kept_prices(path)).flatten()
}

pub fn read_prices(path: &std::path::Path, get: &meter::GetDyn<'_>) -> Result<Prices, String> {
    if let Some(prices) = fresh_prices(path) {
        return Ok(prices);
    }
    let cached = kept_prices(path);
    let fetched = get(meter::PRICES_URL, &[]).and_then(|text| {
        serde_json::from_str::<serde_json::Value>(&text)
            .map_err(|_| say!("モデルの単価の一覧を読めませんでした").to_owned())
    });
    match (fetched, cached) {
        (Ok(catalog), _) => {
            let prices = meter::prices(&catalog, &SERVICES);
            let text = serde_json::to_string(&prices).map_err(|e| e.to_string())?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)
                    .map_err(|e| say!("{path} を作れませんでした: {e}", path = dir.display(), e))?;
            }
            std::fs::write(path, text)
                .map_err(|e| say!("{path} に書けませんでした: {e}", path = path.display(), e))?;
            Ok(prices)
        }
        (Err(_), Some(prices)) => Ok(prices),
        (Err(_), None) => Err(say!("モデルの単価を読めませんでした").to_owned()),
    }
}

#[derive(Debug, Clone, Default)]
pub struct PriceList {
    kept: Option<Arc<Prices>>,
    loading: bool,
    fault: Option<String>,
}

impl PriceList {
    pub fn wants(&mut self, rows: &[UsageRow], how: How) -> bool {
        if matches!(how, How::Open | How::Retry) {
            self.fault = None;
        }
        rows.iter().any(counted) && self.kept.is_none() && !self.loading && self.fault.is_none()
    }

    pub fn begin(&mut self) {
        self.loading = true;
    }

    pub fn took(&mut self, read: Result<Prices, String>) {
        self.loading = false;
        match read {
            Ok(prices) => (self.kept, self.fault) = (Some(Arc::new(prices)), None),
            Err(why) => self.fault = Some(why),
        }
    }

    pub fn session(&self, rows: &[UsageRow]) -> Option<f64> {
        bill(rows, self.kept.as_deref(), "").map(|bill| bill.month)
    }

    pub fn bill(&self, rows: &[UsageRow], today: &str) -> Result<Option<Bill>, String> {
        match (bill(rows, self.kept.as_deref(), today), &self.fault) {
            (None, Some(why)) => Err(why.clone()),
            (bill, _) => Ok(bill),
        }
    }
}

pub fn left_text(used: f64) -> String {
    say!("残り {percent}", percent = left_percent(used))
}

pub fn left_percent(used: f64) -> String {
    format!("{:.0}%", (100. - used).clamp(0., 100.))
}

pub fn part_label(part: Part) -> &'static str {
    match part {
        Part::System => say!("システムプロンプト"),
        Part::Skills => say!("スキル"; "context"),
        Part::Tools => say!("ツール定義"),
        Part::Plugins => say!("プラグインのツール"),
        Part::Index => say!("会話の索引"),
        Part::Notes => say!("アプリの補足"),
        Part::Talk => say!("会話"),
        Part::Results => say!("ツールの結果"),
        Part::Files => say!("添付ファイル"),
    }
}

pub const CONTEXT_LABEL: &str = mark!("コンテキスト");

pub const SHELL_LABEL: &str = mark!("シェル");

pub fn part_colors(part: Part) -> Option<[&'static str; 2]> {
    Some(match part {
        Part::System => return None,
        Part::Skills => ["#16a34a", "#4ade80"],
        Part::Tools => ["#9333ea", "#c084fc"],
        Part::Plugins => ["#f87171", "#fca5a5"],
        Part::Index => ["#0891b2", "#22d3ee"],
        Part::Notes => ["#facc15", "#fde047"],
        Part::Talk => ["#2563eb", "#60a5fa"],
        Part::Results => ["#ca8a04", "#facc15"],
        Part::Files => ["#dc2626", "#f87171"],
    })
}

pub fn tone(percent: f64) -> &'static str {
    if percent >= 100. {
        "danger"
    } else if percent >= 80. {
        "warning"
    } else {
        "primary"
    }
}

pub fn spend_text(spend: &meter::Spend) -> String {
    match spend.limit {
        Some(limit) => format!("{} / {}", money(spend.used, false), money(limit, false)),
        None => money(spend.used, false),
    }
}

#[derive(Debug, Clone)]
pub struct Gauge {
    pub provider: Provider,
    pub model: String,
    pub keyed: bool,
    pub meter: Option<Meter>,
    pub bill: Option<Bill>,
    pub fault: Option<String>,
    pub note: Option<String>,
    pub loading: bool,
    pub again: Option<u64>,
    pub context: Option<ContextSize>,
    pub shell: Option<String>,
    pub session: Option<f64>,
}

impl Gauge {
    pub fn of(provider: Provider) -> Self {
        Self {
            provider,
            model: String::new(),
            keyed: true,
            meter: None,
            bill: None,
            fault: None,
            note: None,
            loading: false,
            again: None,
            context: None,
            shell: None,
            session: None,
        }
    }

    pub fn drawn(&self) -> Value {
        let billing = if self.keyed {
            billing(self.provider, &self.model)
        } else {
            Billing::Free
        };
        let context = self.context.as_ref().map(context_drawn);
        let mut told = match billing {
            Billing::Free => {
                let Some(size) = &self.context else {
                    return Value::Null;
                };
                let text = size.text();
                json!({"face": {"text": text}, "label": format!("{} {text}", tell(CONTEXT_LABEL))})
            }
            Billing::Plan(plan) => self.plan_drawn(plan),
            Billing::Api(_) => self.bill_drawn(),
        };
        if billing != Billing::Free {
            let hidden = matches!(billing, Billing::Plan(plan) if plan.unreadable());
            told["fault"] = json!(self.fault.as_ref().filter(|_| !hidden));
            told["note"] = json!(self.note);
            told["again"] = json!(self.again);
        }
        told["loading"] = json!(self.loading);
        told["context"] = json!(context);
        told["shell"] = json!(self.shell);
        told
    }

    fn head(&self, name: &str, sub: Option<&str>, page: Option<&str>) -> Value {
        let access = self.provider.access();
        json!({"name": name, "badge": access.badge(), "mark": access.icon(), "tint": access.tint(), "sub": sub, "page": page})
    }

    fn plan_drawn(&self, plan: Plan) -> Value {
        let Some(meter) = &self.meter else {
            let face = if plan.unreadable() {
                let text = self
                    .context
                    .as_ref()
                    .map_or_else(|| say!("使用量").to_string(), |c| c.text());
                json!({ "text": text })
            } else if plan.needs_official_usage() {
                let text = match &self.fault {
                    Some(fault) if *fault == meter::unset() => meter::unset(),
                    Some(_) => meter::unavailable(),
                    None => "…".into(),
                };
                json!({ "text": text })
            } else {
                json!({"ring": 0., "tone": tone(0.)})
            };
            return json!({
                "face": face,
                "label": say!("使用量"),
                "head": self.head(self.provider.label(), None, Some(plan.page())),
                "rows": [],
                "waiting": self.fault.is_none() && !plan.unreadable(),
            });
        };
        let (peak, now) = (meter.peak(), now_unix());
        let left = left_text(peak);
        let spend = meter
            .spend
            .as_ref()
            .map(|spend| json!({"kind": "line", "label": say!("従量"), "text": spend_text(spend)}));
        let rows: Vec<Value> = meter
            .windows
            .iter()
            .map(|w| {
                json!({
                    "kind": "window", "label": w.label, "text": left_text(w.percent),
                    "reset": w.resets_at.map(|at| reset_label(at, now)),
                    "percent": w.percent.clamp(0., 100.), "tone": tone(w.percent),
                })
            })
            .chain(spend)
            .collect();
        json!({
            "face": {"ring": peak, "tone": tone(peak), "text": left},
            "label": say!("使用量 {left}", left),
            "head": self.head(&meter.service, meter.plan.as_deref(), Some(&meter.page)),
            "rows": rows,
        })
    }

    fn bill_drawn(&self) -> Value {
        let text = match &self.bill {
            Some(bill) => money(bill.month, false),
            None if self.fault.is_some() => "$—".into(),
            None => "…".into(),
        };
        let line = |kind: &str, label: String, text: String| json!({"kind": kind, "label": label, "text": text});
        let mut rows = Vec::new();
        if let Some(bill) = &self.bill {
            let month = month_name(chrono::Local::now().date_naive());
            let cost = |amount: f64| money(amount, bill.estimated);
            if let Some(session) = self.session {
                rows.push(line("line", say!("セッション").into(), cost(session)));
            }
            rows.push(line("line", say!("今日").into(), cost(bill.today)));
            rows.push(line("line", say!("{month} 月", month), cost(bill.month)));
            rows.extend(bill.models.iter().map(|(model, sum)| {
                line(
                    "model",
                    crate::provider::display_name(model),
                    sum.map_or("—".into(), cost),
                )
            }));
        }
        json!({
            "face": {"text": text},
            "label": say!("API 料金 {text}", text),
            "head": self.head(self.provider.label(), Some(say!("API 料金")), None),
            "rows": rows,
            "waiting": self.bill.is_none() && self.fault.is_none(),
        })
    }
}

fn context_drawn(context: &ContextSize) -> Value {
    let parts: Vec<Value> = context
        .parts
        .iter()
        .map(|(part, size)| {
            json!({
                "label": part_label(*part), "count": short_count(*size),
                "share": context.share(*size), "colors": part_colors(*part),
            })
        })
        .collect();
    json!({"label": tell(CONTEXT_LABEL), "text": context.text(), "parts": parts})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::{Spend, Window};
    use malakt_words::Lang;

    fn meter() -> Meter {
        Meter {
            valid_until: None,
            service: "q7xk2mvp".into(),
            plan: Some("r4tn".into()),
            windows: vec![
                Window {
                    label: "x5gt".into(),
                    percent: 12.,
                    resets_at: None,
                },
                Window {
                    label: "w8jz".into(),
                    percent: 84.,
                    resets_at: Some(now_unix() + 60),
                },
            ],
            spend: Some(Spend {
                used: 3.,
                limit: Some(20.),
            }),
            page: "https://q7xk2mvp.example/usage".into(),
        }
    }

    #[test]
    fn a_plan_shows_what_is_left_of_each_window() {
        let told = Gauge {
            meter: Some(meter()),
            context: Some(ContextSize::new(40_000, Some(200_000), &[10, 0, 30])),
            shell: Some("k3vn".into()),
            ..Gauge::of(Plan::Antigravity.provider())
        }
        .drawn();
        assert_eq!(
            told["face"],
            json!({"ring": 84., "tone": "warning", "text": "残り 16%"})
        );
        assert_eq!(told["label"], "使用量 残り 16%");
        assert_eq!(told["head"]["page"], "https://q7xk2mvp.example/usage");
        assert_eq!(told["rows"][0]["text"], "残り 88%");
        assert!(told["rows"][1]["reset"]
            .as_str()
            .unwrap()
            .ends_with("にリセット"));
        assert_eq!(told["rows"][2]["text"], "$3.00 / $20.00");
        assert_eq!(told["context"]["text"], "40K / 200K 20%");
        assert_eq!(told["context"]["parts"][1]["label"], "ツール定義");
        assert_eq!(told["context"]["parts"][1]["count"], "30K");
        assert_eq!(told["shell"], "k3vn");
    }

    #[test]
    fn an_api_shows_the_bill_of_the_month_and_of_each_model() {
        let told = Gauge {
            bill: Some(Bill {
                today: 0.5,
                month: 12.48,
                estimated: true,
                models: vec![("q7xk2mvp".into(), Some(12.48)), ("r4tn".into(), None)],
            }),
            ..Gauge::of(Provider::Claude)
        }
        .drawn();
        assert_eq!(told["face"], json!({"text": "$12.48"}));
        assert_eq!(told["head"]["sub"], "API 料金");
        assert_eq!(told["rows"][0]["text"], "約 $0.50");
        assert_eq!(told["rows"][3]["text"], "—");
        assert_eq!(told["context"], Value::Null);
    }

    #[test]
    fn without_a_key_or_a_price_only_the_context_is_shown() {
        let context = Some(ContextSize::new(1_200, None, &[1]));
        let local = Gauge {
            context: context.clone(),
            ..Gauge::of(Provider::Local)
        };
        assert_eq!(local.drawn()["face"], json!({"text": "1.2K"}));
        assert_eq!(local.drawn()["label"], "コンテキスト 1.2K");
        assert_eq!(local.drawn().get("head"), None);
        let missing = Gauge {
            keyed: false,
            context,
            ..Gauge::of(Provider::Claude)
        };
        assert_eq!(missing.drawn()["face"], json!({"text": "1.2K"}));
        assert_eq!(Gauge::of(Provider::Local).drawn(), Value::Null);
    }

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
    fn usage_is_told_by_what_is_left() {
        assert_eq!(left_text(12.), "残り 88%");
        assert_eq!(left_percent(12.), "88%");
    }

    #[test]
    fn the_bill_adds_reported_and_estimated_costs_by_day_and_model() {
        let mut prices = Prices::new();
        prices.insert(
            "anthropic".into(),
            [(
                "q7xk2mvp".to_owned(),
                crate::usage::Price {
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
    fn prices_are_read_once_and_a_failure_waits_until_the_panel_opens() {
        let rows = [row("2026-12-09", "q7xk2mvp", 500_000, 0.)];
        let reported = [row("2026-12-09", "r4tn", 0, 0.25)];
        let mut list = PriceList::default();
        assert!(!list.wants(&reported, How::See));
        assert!(list.wants(&rows, How::See));
        list.begin();
        assert!(!list.wants(&rows, How::Open));
        assert_eq!(list.bill(&rows, "2026-12-09"), Ok(None));
        list.took(Err("h3nd8wzr".into()));
        assert!(!list.wants(&rows, How::See));
        assert_eq!(list.bill(&rows, "2026-12-09"), Err("h3nd8wzr".into()));
        assert!(list.bill(&reported, "2026-12-09").unwrap().is_some());
        assert_eq!(list.session(&rows), None);
        assert_eq!(list.session(&reported), Some(0.25));
        assert!(list.wants(&rows, How::Open));
        let price = crate::usage::Price {
            input: 2.,
            ..Default::default()
        };
        let models = [("q7xk2mvp".to_owned(), price)].into();
        list.took(Ok([("anthropic".to_owned(), models)].into()));
        assert!(!list.wants(&rows, How::Retry));
        let bill = list.bill(&rows, "2026-12-09").unwrap().unwrap();
        assert!((bill.today - 1.).abs() < 1e-9);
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
    fn an_api_key_grok_build_draws_neither_a_missing_usage_nor_a_wait() {
        let mut gauge = Gauge::of(Provider::Cursor);
        gauge.fault = Some(meter::unavailable());
        let drawn = gauge.drawn();
        assert!(drawn["fault"].is_null());
        assert_eq!(drawn["face"]["text"], "使用量");
        assert_eq!(drawn["waiting"], false);
        assert_eq!(drawn["head"]["page"], meter::CURSOR_PAGE);
    }

    #[test]
    fn claude_code_that_was_never_set_up_says_so_below_the_input() {
        let mut gauge = Gauge::of(Plan::ClaudeCode.provider());
        gauge.fault = Some(meter::unset());
        let drawn = gauge.drawn();
        assert_eq!(drawn["face"]["text"], "未設定");
        assert_eq!(drawn["fault"], "未設定");
    }

    #[test]
    fn each_service_is_billed_by_plan_or_by_api() {
        assert_eq!(billing(Provider::ChatGpt, ""), Billing::Plan(Plan::ChatGpt));
        assert_eq!(billing(Provider::OpenAi, ""), Billing::Api("openai"));
        assert_eq!(billing(Provider::Cursor, ""), Billing::Plan(Plan::Cursor));
        assert_eq!(billing(Provider::OpenCodeGo, ""), Billing::Plan(Plan::Go));
        assert_eq!(
            billing(agent(GROK_AGENT), ""),
            Billing::Plan(Plan::GrokBuild)
        );
        assert_eq!(billing(agent(MUSE_AGENT), ""), Billing::Plan(Plan::Muse));
        assert_eq!(
            billing(agent(AGY_AGENT), ""),
            Billing::Plan(Plan::Antigravity)
        );
        assert_eq!(billing(agent(CODEX_AGENT), ""), Billing::Plan(Plan::Codex));
        assert_eq!(
            billing(agent(CLAUDE_AGENT), ""),
            Billing::Plan(Plan::ClaudeCode)
        );
        assert_eq!(
            billing(agent(CURSOR_AGENT), ""),
            Billing::Plan(Plan::CursorAgent)
        );
        assert!(Plan::ALL.iter().all(|p| Plan::named(p.name()) == Some(*p)));
        assert_eq!(billing(Provider::Local, ""), Billing::Free);
        assert_eq!(
            billing(agent(OPENCODE_AGENT), "opencode-go/q7xk2m"),
            Billing::Plan(Plan::OpenCode)
        );
        assert_eq!(
            billing(agent(OPENCODE_AGENT), "opencode/q7xk2m"),
            Billing::Free
        );
    }

    fn used(input: u64, output: u64, reported: f64) -> UsageRow {
        UsageRow {
            day: "2026-11-25".into(),
            service: "q7xk2mvp".into(),
            model: "r4tn8wzc".into(),
            requests: 1,
            input,
            output,
            cache_read: 0,
            cache_write: 0,
            reported,
        }
    }

    #[test]
    fn a_row_with_as_many_tokens_in_as_out_is_counted() {
        assert!(counted(&used(5, 5, 0.)));
        assert!(!counted(&used(0, 0, 0.)));
    }

    #[test]
    fn the_costs_of_one_model_are_added_up() {
        let rows = [used(0, 0, 2.), used(0, 0, 3.)];
        let bill = bill(&rows, None, "2026-11-25").unwrap();
        assert_eq!(bill.models, [("r4tn8wzc".to_owned(), Some(5.))]);
    }

    #[test]
    fn the_time_now_is_counted_from_the_unix_epoch() {
        assert!(now_unix() > 1_700_000_000);
    }

    #[test]
    fn labels_are_told_in_the_language_of_the_screen() {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        assert_eq!(month_name(day), "12");
        assert_eq!(left_text(64.), "残り 36%");
        malakt_words::within(Lang::En, || {
            assert_eq!(month_name(day), "Dec");
            assert_eq!(left_text(64.), "36% left");
            assert_eq!(part_label(Part::Talk), "Chat");
        });
    }

    #[test]
    fn prices_written_just_now_are_used_without_asking_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(PRICES_FILE);
        std::fs::write(&path, r#"{"h3nd8wzr":{}}"#).unwrap();
        assert_eq!(
            fresh_prices(&path).unwrap().keys().collect::<Vec<_>>(),
            ["h3nd8wzr"]
        );
    }
}
