use malakt_words::say;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Datelike;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::compact::{short_count, ContextSize, Part};
pub use malakt_ai::gauge::{
    billing, left_percent, left_text, money, month_start, part_label, today, Bill, Billing, Gauge,
    Plan, CONTEXT_LABEL, SHELL_LABEL,
};
use malakt_ai::gauge::{
    now_unix, read_prices, reset_label, spend_text, PriceList, PRICES_FILE, SERVICES,
};
use malakt_ai::keys::{self, Source};
use malakt_ai::provider::Access;
use malakt_ai::shell::Shell;
pub use malakt_ai::usage::asks_usage;
use malakt_ai::usage::{self as meter, How, Meter, Reading, TalkFn, Tokens};
pub use malakt_ai::usage::{GAP, SETTLE};
use malakt_ai::Provider;
use malakt_core::ai_usage::UsageRow;
use malakt_core::settings::CLAUDE_QUOTA;
use serde_json::Value;

use crate::ai::{AiConfig, KeyState, Session};
use crate::ai_pick::access_badge;
use crate::fonts::MonoFont;
use crate::press::button;
use crate::render::app_icon;
use crate::usage_help::{help, Help};

const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

pub const RETRY_SHOWN: Duration = Duration::from_millis(600);

const RECORDED_NOTE: &str = "usage.recorded";
const METER_NOTE: &str = "usage.meter";
const ASK_NOTE: &str = "usage.ask";
const QUOTA_NOTE: &str = "usage.quota_switched";
const CLAUDE_STATUS_FILE: &str = "claude-statusline.json";
const ASK_USED: &str = "used";
const ASK_RETRY: &str = "retry";
const ASK_OPENED: &str = "opened";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Slot {
    plan: Plan,
    shell: Option<Shell>,
}

#[derive(Default)]
struct Fetch {
    reading: Reading,
    later: Option<Task<()>>,
    filed: bool,
}

pub struct Usage {
    config: AiConfig,
    talk: Arc<TalkFn>,
    meters: HashMap<Slot, Fetch>,
    latest: HashMap<Plan, Slot>,
    rows: HashMap<&'static str, Result<Vec<UsageRow>, SharedString>>,
    prices: PriceList,
    codex_profile: Option<String>,
    acp_shell: Option<Shell>,
    _codex_watch: Option<Subscription>,
    run: Arc<RunFn>,
    quota: Arc<QuotaFn>,
    help: Option<Plan>,
    copied: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentShell {
    pub label: String,
    pub profile: Option<String>,
    pub runs: Option<String>,
}

pub type RunFn = dyn Fn(&str, &malakt_ai::shell::Shell) -> Result<String, String> + Send + Sync;
pub type QuotaFn = dyn Fn(&malakt_ai::shell::Shell) -> Result<Value, String> + Send + Sync;

struct SharedUsage(Entity<Usage>);

impl Global for SharedUsage {}

pub fn init(config: AiConfig, cx: &mut App) {
    let usage = cx.new(|_| Usage {
        config,
        talk: Arc::new(meter::talk),
        meters: HashMap::new(),
        latest: HashMap::new(),
        rows: HashMap::new(),
        prices: PriceList::default(),
        codex_profile: None,
        acp_shell: None,
        run: Arc::new(meter::run_in),
        quota: Arc::new(malakt_ai::acp::ask_quota),
        _codex_watch: None,
        help: None,
        copied: false,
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
                    usage.reload(service, How::See, cx);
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
            let slot = Slot {
                plan,
                shell: noted_shell(&body),
            };
            shared(cx).update(cx, |usage, cx| {
                usage.took(slot, read);
                cx.notify();
            });
        },
        cx,
    );
    crate::ipc::on_note(
        QUOTA_NOTE,
        |_, _, cx| {
            if !crate::ipc::is_child(cx) {
                shared(cx).update(cx, |usage, cx| usage.reread_claude(cx));
            }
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
            let slot = Slot {
                plan,
                shell: noted_shell(&body),
            };
            shared(cx).update(cx, |usage, cx| match ask.as_str() {
                ASK_USED => usage.soon(slot, cx),
                ASK_RETRY => usage.retry_at(Billing::Plan(plan), Some(slot), cx),
                _ => {
                    usage.open_at(Billing::Plan(plan), Some(slot.clone()), cx);
                    if !usage.loading_at(&slot) {
                        usage.tell(&slot, Some(from), cx);
                    }
                }
            });
        },
        cx,
    );
}

fn noted_shell(body: &Value) -> Option<Shell> {
    serde_json::from_value(body["shell"].clone()).ok().flatten()
}

fn slot_of(plan: Plan, runs: Option<&str>, cx: &App) -> Slot {
    Slot {
        plan,
        shell: plan
            .runs_agent()
            .then(|| crate::term::agent_shell(runs, cx)),
    }
}

fn slot_for(billing: Billing, agent: Option<&AgentShell>, cx: &App) -> Option<Slot> {
    match billing {
        Billing::Plan(plan) => {
            let runs = agent.and_then(|agent| agent.runs.as_deref());
            Some(slot_of(plan, runs, cx))
        }
        Billing::Api(_) | Billing::Free => None,
    }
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
            usage.acp_shell = Some(terms.read(cx).acp_shell());
            usage._codex_watch = Some(cx.observe(&terms, |usage, terms, cx| {
                let wanted = codex_profile(terms.read(cx));
                usage.follow_codex_shell(wanted, cx);
                let standard = terms.read(cx).acp_shell();
                usage.follow_acp_shell(standard, cx)
            }));
        }
        for plan in plans {
            let slot = slot_of(plan, None, cx);
            usage.ensure(Billing::Plan(plan), Some(slot), cx);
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
    [Plan::ChatGpt, Plan::Go]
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

pub fn set_shell_run(run: Arc<RunFn>, cx: &mut App) {
    shared(cx).update(cx, |usage, _| usage.run = run);
}

pub fn set_quota(quota: Arc<QuotaFn>, cx: &mut App) {
    shared(cx).update(cx, |usage, _| usage.quota = quota);
}

pub fn set_talk(talk: Arc<TalkFn>, cx: &mut App) {
    shared(cx).update(cx, |usage, _| usage.talk = talk);
}

pub fn record(
    chat: Option<&str>,
    service: &'static str,
    model: &str,
    tokens: Tokens,
    cx: &mut App,
) {
    let Some(usage) = present(cx) else {
        return;
    };
    let written = meter::record_in(
        &crate::db::shared(cx).read(cx).store,
        chat,
        service,
        model,
        &tokens,
    );
    let recorded = written.is_ok();
    usage.update(cx, |usage, cx| {
        match written {
            Ok(()) => usage.reload(service, How::See, cx),
            Err(e) => {
                usage.rows.insert(service, Err(e.into()));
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

pub(crate) fn help_of(plan: Plan, why: &str, shell: &Shell, cx: &App) -> Option<Help> {
    if why != meter::unset() && why != meter::unavailable() {
        return None;
    }
    let file = shared(cx).read(cx).config.files.join(CLAUDE_STATUS_FILE);
    help(plan, &file, shell, claude_quota_on(cx))
}

pub fn claude_quota_on(cx: &App) -> bool {
    let store = &crate::db::shared(cx).read(cx).store;
    CLAUDE_QUOTA.read(store).unwrap_or(false)
}

pub fn heard(status: &Value, shell: &Shell, cx: &mut App) {
    if !claude_quota_on(cx) {
        return;
    }
    if let Some(usage) = present(cx) {
        usage.update(cx, |usage, cx| {
            if let Some(slot) = usage.heard(status, shell) {
                usage.tell(&slot, None, cx);
                cx.notify();
            }
        });
    }
}

pub fn quota_switched(cx: &mut App) {
    let Some(usage) = present(cx) else {
        return;
    };
    if crate::ipc::is_child(cx) {
        crate::ipc::send_note(None, QUOTA_NOTE, serde_json::json!({}), cx);
    } else {
        usage.update(cx, |usage, cx| usage.reread_claude(cx));
    }
}

pub fn used(plan: Plan, cx: &mut App) {
    if let Some(usage) = present(cx) {
        let latest = usage.read(cx).latest.get(&plan).cloned();
        let slot = latest.unwrap_or_else(|| slot_of(plan, None, cx));
        usage.update(cx, |usage, cx| usage.soon(slot, cx));
    }
}

pub fn used_in(plan: Plan, shell: &Shell, cx: &mut App) {
    if let Some(usage) = present(cx) {
        let slot = Slot {
            plan,
            shell: plan.runs_agent().then(|| shell.clone()),
        };
        usage.update(cx, |usage, cx| usage.soon(slot, cx));
    }
}

impl Usage {
    fn prices_path(&self) -> PathBuf {
        self.config.files.join(PRICES_FILE)
    }

    fn latest_of(&self, plan: Plan) -> Slot {
        let none = Slot { plan, shell: None };
        self.latest.get(&plan).cloned().unwrap_or(none)
    }

    pub fn meter(&self, plan: Plan) -> Option<&Meter> {
        self.meter_at(&self.latest_of(plan))
    }

    fn meter_at(&self, slot: &Slot) -> Option<&Meter> {
        self.meters
            .get(slot)
            .filter(|f| !f.reading.expired())
            .and_then(|f| f.reading.meter.as_ref())
    }

    pub fn meter_error(&self, plan: Plan) -> Option<SharedString> {
        self.error_at(&self.latest_of(plan))
    }

    fn error_at(&self, slot: &Slot) -> Option<SharedString> {
        let reading = &self.meters.get(slot)?.reading;
        if reading.expired() {
            return Some(meter::unavailable().into());
        }
        reading.fault.clone().map(Into::into)
    }

    pub fn meter_error_note(&self, plan: Plan) -> Option<SharedString> {
        self.note_at(&self.latest_of(plan))
    }

    fn note_at(&self, slot: &Slot) -> Option<SharedString> {
        let reading = &self.meters.get(slot)?.reading;
        reading.note.clone().map(Into::into)
    }

    pub fn meter_loading(&self, plan: Plan) -> bool {
        self.loading_at(&self.latest_of(plan))
    }

    fn loading_at(&self, slot: &Slot) -> bool {
        self.meters.get(slot).is_some_and(|f| f.reading.loading)
    }

    fn reload(&mut self, service: &'static str, how: How, cx: &mut Context<Self>) {
        let store = &crate::db::shared(cx).read(cx).store;
        let rows = meter::recorded(store, service).map_err(SharedString::from);
        let ever = meter::ever_recorded(store, service).unwrap_or_default();
        let unpriced = self.prices.wants(&ever, how);
        self.rows.insert(service, rows);
        if unpriced {
            self.load_prices(cx);
        }
    }

    pub fn bill(&self, service: &'static str) -> Result<Option<Bill>, SharedString> {
        match self.rows.get(service) {
            None => Ok(None),
            Some(Err(e)) => Err(e.clone()),
            Some(Ok(rows)) => self.prices.bill(rows, &today()).map_err(Into::into),
        }
    }

    pub fn session(&self, conversation: &str, cx: &App) -> Result<Option<f64>, SharedString> {
        let rows = meter::recorded_in(&crate::db::shared(cx).read(cx).store, conversation)?;
        Ok(self.prices.session(&rows))
    }

    fn wants(&self, slot: &Slot, how: How) -> bool {
        let reading = self.meters.get(slot).map(|f| &f.reading);
        reading.is_none_or(|reading| reading.wants(how, Instant::now()))
    }

    fn ensure(&mut self, billing: Billing, slot: Option<Slot>, cx: &mut Context<Self>) {
        match billing {
            Billing::Plan(plan) => {
                let slot = slot.unwrap_or_else(|| self.latest_of(plan));
                if self.wants(&slot, How::See) {
                    self.read(slot, ASK_OPENED, Duration::ZERO, cx);
                }
            }
            Billing::Api(service) => {
                if !self.rows.contains_key(service) {
                    self.reload(service, How::See, cx);
                    cx.notify();
                }
            }
            Billing::Free => {}
        }
    }

    pub fn opened(&mut self, billing: Billing, cx: &mut Context<Self>) {
        self.open_at(billing, None, cx);
    }

    fn open_at(&mut self, billing: Billing, slot: Option<Slot>, cx: &mut Context<Self>) {
        match billing {
            Billing::Plan(plan) => {
                let slot = slot.unwrap_or_else(|| self.latest_of(plan));
                if self.wants(&slot, How::Open) {
                    self.read(slot, ASK_OPENED, Duration::ZERO, cx);
                }
            }
            Billing::Api(service) => {
                self.reload(service, How::Open, cx);
                cx.notify();
            }
            Billing::Free => {}
        }
    }

    fn toggle_help(&mut self, plan: Plan, cx: &mut Context<Self>) {
        self.help = (self.help != Some(plan)).then_some(plan);
        self.copied = false;
        cx.notify();
    }

    pub fn retry(&mut self, billing: Billing, cx: &mut Context<Self>) {
        self.retry_at(billing, None, cx);
    }

    fn retry_at(&mut self, billing: Billing, slot: Option<Slot>, cx: &mut Context<Self>) {
        match billing {
            Billing::Plan(plan) => {
                let slot = slot.unwrap_or_else(|| self.latest_of(plan));
                self.read(slot, ASK_RETRY, RETRY_SHOWN, cx)
            }
            Billing::Api(service) => {
                self.reload(service, How::Retry, cx);
                cx.notify();
            }
            Billing::Free => {}
        }
    }

    fn asks(&self, slot: &Slot, ask: &str, cx: &mut Context<Self>) -> bool {
        crate::ipc::is_child(cx)
            && crate::ipc::send_note(
                None,
                ASK_NOTE,
                serde_json::json!({
                    "plan": slot.plan.name(),
                    "ask": ask,
                    "shell": slot.shell,
                }),
                cx,
            )
    }

    fn read(&mut self, slot: Slot, ask: &str, shown: Duration, cx: &mut Context<Self>) {
        self.latest.insert(slot.plan, slot.clone());
        if self.asks(&slot, ask, cx) {
            self.meters.entry(slot).or_default().reading.loading = true;
            cx.notify();
        } else {
            self.fetch(slot, shown, cx);
        }
    }

    fn tell(&self, slot: &Slot, to: Option<u64>, cx: &mut Context<Self>) {
        let Some(Fetch { reading, .. }) = self.meters.get(slot) else {
            return;
        };
        let told = match (&reading.fault, &reading.meter) {
            (Some(error), _) => serde_json::json!({
                "plan": slot.plan.name(),
                "shell": slot.shell,
                "error": malakt_ai::fault(error, reading.note.as_deref().unwrap_or_default()),
            }),
            (None, meter) => serde_json::json!({
                "plan": slot.plan.name(),
                "shell": slot.shell,
                "meter": meter,
            }),
        };
        crate::ipc::send_note(to, METER_NOTE, told, cx);
    }

    fn follow_codex_shell(&mut self, wanted: Option<String>, cx: &mut Context<Self>) {
        if wanted == self.codex_profile {
            return;
        }
        self.codex_profile = wanted;
        let slot = Slot {
            plan: Plan::ChatGpt,
            shell: None,
        };
        if self.meters.contains_key(&slot) && !crate::ipc::is_child(cx) {
            self.fetch(slot, Duration::ZERO, cx);
        }
    }

    fn follow_acp_shell(&mut self, standard: Shell, cx: &mut Context<Self>) {
        if self.acp_shell.as_ref() == Some(&standard) {
            return;
        }
        self.acp_shell = Some(standard);
        cx.notify();
    }

    fn reread_claude(&mut self, cx: &mut Context<Self>) {
        let slots: Vec<Slot> = self
            .meters
            .keys()
            .filter(|slot| slot.plan == Plan::ClaudeCode)
            .cloned()
            .collect();
        for slot in slots {
            if let Some(entry) = self.meters.get_mut(&slot) {
                (entry.reading.fault, entry.reading.note) = (None, None);
            }
            self.fetch(slot, Duration::ZERO, cx);
        }
    }

    fn heard(&mut self, status: &Value, shell: &Shell) -> Option<Slot> {
        let meter = meter::quota_meter(status, now_unix()).ok()?;
        let slot = Slot {
            plan: Plan::ClaudeCode,
            shell: Some(shell.clone()),
        };
        self.latest.insert(slot.plan, slot.clone());
        let reading = &mut self.meters.entry(slot.clone()).or_default().reading;
        (reading.meter, reading.fault, reading.note) = (Some(meter), None, None);
        reading.at = Some(Instant::now());
        Some(slot)
    }

    fn took(&mut self, slot: Slot, read: Result<Meter, String>) {
        let read = read.map_err(|e| {
            let note = malakt_ai::shell::wsl_refusal_note_in(&e);
            (malakt_ai::brief(&e).to_owned(), note.map(|n| n.to_owned()))
        });
        let plan = slot.plan;
        let entry = self.meters.entry(slot).or_default();
        entry.reading.took(plan, read, Instant::now());
    }

    fn soon(&mut self, slot: Slot, cx: &mut Context<Self>) {
        if self.asks(&slot, ASK_USED, cx) {
            return;
        }
        let entry = self.meters.entry(slot.clone()).or_default();
        let Some(wait) = entry.reading.used(Instant::now()) else {
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |usage, cx| {
                if let Some(entry) = usage.meters.get_mut(&slot) {
                    entry.reading.due = None;
                    entry.later = None;
                }
                usage.fetch(slot, Duration::ZERO, cx);
            });
        });
        entry.later = Some(task);
    }

    fn fetch(&mut self, slot: Slot, shown: Duration, cx: &mut Context<Self>) {
        let plan = slot.plan;
        if !self.meters.entry(slot.clone()).or_default().reading.begin() {
            return;
        }
        cx.notify();
        let (config, talk) = (self.config.clone(), self.talk.clone());
        let run = self.run.clone();
        let filed = self
            .meters
            .get_mut(&slot)
            .is_some_and(|entry| std::mem::take(&mut entry.filed));
        let quota = claude_quota_on(cx).then(|| match filed {
            true => Arc::new(|_: &Shell| Err(meter::unavailable())) as Arc<QuotaFn>,
            false => self.quota.clone(),
        });
        let shell = slot
            .shell
            .clone()
            .unwrap_or_else(|| crate::term::usage_shell(cx));
        cx.spawn(async move |this, cx| {
            let shown = cx.background_executor().timer(shown);
            let read =
                cx.background_executor()
                    .spawn(async move {
                        read_meter(plan, &config, &shell, &*talk, &*run, quota.as_deref())
                    })
                    .await;
            shown.await;
            let _ = this.update(cx, |usage, cx| {
                usage.took(slot.clone(), read);
                usage.tell(&slot, None, cx);
                if let Some(until) = usage.meter_at(&slot).and_then(|m| m.valid_until) {
                    let wait = Duration::from_secs((until - now_unix()).max(1) as u64);
                    let slot = slot.clone();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(wait).await;
                        let _ = this.update(cx, |usage, cx| {
                            if usage.wants(&slot, How::See) {
                                if wait <= GAP {
                                    usage.meters.entry(slot.clone()).or_default().filed = true;
                                }
                                usage.fetch(slot, Duration::ZERO, cx);
                            }
                        });
                    })
                    .detach();
                }
                let entry = usage.meters.entry(slot.clone()).or_default();
                if std::mem::take(&mut entry.reading.again) {
                    usage.fetch(slot, Duration::ZERO, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn read_apart(
        &self,
        plan: Plan,
        profile: Option<&str>,
        email: Option<String>,
        cx: &App,
    ) -> Task<Result<Meter, String>> {
        let (config, talk) = (self.config.clone(), self.talk.clone());
        let run = self.run.clone();
        let quota = claude_quota_on(cx).then(|| self.quota.clone());
        let shell = match plan.runs_agent() {
            true => crate::term::agent_shell(profile, cx),
            false => crate::term::usage_shell(cx),
        };
        cx.background_executor().spawn(async move {
            match plan {
                Plan::ChatGpt => {
                    meter::codex(env!("CARGO_PKG_VERSION"), email.as_deref(), &shell, &*talk)
                }
                _ => read_meter(plan, &config, &shell, &*talk, &*run, quota.as_deref()),
            }
        })
    }

    fn load_prices(&mut self, cx: &mut Context<Self>) {
        self.prices.begin();
        let path = self.prices_path();
        let get = self.config.get.clone();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { read_prices(&path, &*get) })
                .await;
            let _ = this.update(cx, |usage, cx| {
                usage.prices.took(loaded);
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
    run: &RunFn,
    quota: Option<&QuotaFn>,
) -> Result<Meter, String> {
    match plan {
        Plan::Codex => meter::codex(env!("CARGO_PKG_VERSION"), None, shell, talk),
        Plan::ClaudeCode => {
            let asked = quota.map(|quota| {
                quota(shell).and_then(|status| meter::quota_meter(&status, now_unix()))
            });
            if let Some(Ok(meter)) = asked {
                return Ok(meter);
            }
            let path = config.files.join(CLAUDE_STATUS_FILE);
            if path
                .symlink_metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
            {
                return Err(match quota {
                    Some(_) => meter::unavailable(),
                    None => meter::unset(),
                });
            }
            let snapshot = || {
                let meta = path.symlink_metadata().ok()?;
                if !meta.is_file() || meta.len() > 4096 {
                    return None;
                }
                let modified = meta.modified().ok()?;
                let left = GAP.checked_sub(modified.elapsed().ok()?)?;
                let status = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
                Some((status, left.as_secs()))
            };
            let (status, left) = snapshot().ok_or_else(meter::unavailable)?;
            let now = now_unix();
            let mut meter = meter::claude_meter(&status, now)?;
            meter.valid_until = meter.valid_until.map(|reset| reset.min(now + left as i64));
            Ok(meter)
        }
        Plan::Cursor => Err(meter::unavailable()),
        Plan::CursorAgent | Plan::GrokBuild => {
            let (programs, name): (&[&str], _) = match plan {
                Plan::CursorAgent => (&["cursor-agent", "agent-host"], "Grok Build"),
                _ => (&["grok"], "Grok"),
            };
            programs
                .iter()
                .find_map(|program| {
                    if !meter::lists_usage(&run(&format!("{program} --help"), shell).ok()?) {
                        return None;
                    }
                    let help = run(&format!("{program} usage --help"), shell).ok()?;
                    if !meter::offers_usage(&help) {
                        return None;
                    }
                    let output = run(&format!("{program} usage --json"), shell).ok()?;
                    meter::agent_usage(&output, name, plan.page())
                })
                .and_then(Result::ok)
                .ok_or_else(meter::unavailable)
        }
        Plan::Antigravity => {
            let output = run(meter::AGY_USAGE, shell)
                .map_err(|e| say!("{e}。agy を最新にして、サインインしてください", e))?;
            meter::antigravity_meter(&output)
        }
        Plan::Muse => meter::muse_meter(&run(meter::MUSE_USAGE, shell)?),
        Plan::ChatGpt => {
            let email = malakt_ai::chatgpt::Account::load(&*config.keys)?.and_then(|a| a.email);
            meter::codex(env!("CARGO_PKG_VERSION"), email.as_deref(), shell, talk)
        }
        Plan::Go | Plan::OpenCode => {
            let (key, _) = keys::lookup(&*config.keys, Provider::OpenCodeGo, |n| (config.env)(n))?
                .ok_or_else(meter::unavailable)?;
            meter::opencode_go(&key, &*config.get)
        }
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

fn used_fraction(used: f64) -> f32 {
    (used / 100.).clamp(0., 1.) as f32
}

fn tone(percent: f64, cx: &App) -> Hsla {
    let theme = cx.theme();
    match malakt_ai::gauge::tone(percent) {
        "danger" => theme.danger,
        "warning" => theme.warning,
        _ => theme.primary,
    }
}

fn source_of(key: &KeyState) -> Option<Source> {
    match key {
        KeyState::Present { source, .. } => Some(*source),
        _ => None,
    }
}

fn shell_line(shell: &AgentShell, talk: &WeakEntity<Session>, cx: &App) -> impl IntoElement {
    let label = format!("{} {}", malakt_words::tell(SHELL_LABEL), shell.label);
    let (talk, chosen) = (talk.clone(), shell.profile.clone());
    let shown = shell.label.clone();
    let menu = button("ai-context-shell-pick")
        .outline()
        .xsmall()
        .max_w(px(200.))
        .label(shell.label.clone())
        .accessibility_label(label.clone())
        .dropdown_caret(true)
        .pop_menu_at(Anchor::BottomRight, move |mut menu, _, cx| {
            for (label, id) in crate::term::agent_shell_choices(cx) {
                let talk = talk.clone();
                let checked = id == chosen;
                let label = match checked {
                    true => shown.clone(),
                    false => label,
                };
                menu = menu.item(PopupMenuItem::new(label).checked(checked).on_click(
                    move |_, _, cx| {
                        let _ = talk.update(cx, |s, cx| s.set_agent_profile(id.as_deref(), cx));
                    },
                ));
            }
            menu
        });
    line(malakt_words::tell(SHELL_LABEL), menu, cx)
        .id("ai-context-shell")
        .aria_label(label)
        .test_support()
}

fn context_pill(
    context: ContextSize,
    shell: Option<AgentShell>,
    talk: WeakEntity<Session>,
    cx: &App,
) -> AnyElement {
    let text = context.text();
    let label = format!("{} {text}", malakt_words::tell(CONTEXT_LABEL));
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
                .when_some(shell.as_ref(), |d, shell| {
                    d.child(shell_line(shell, &talk, cx))
                })
                .into_any_element()
        })
        .into_any_element()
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
        .child(
            priced(
                "ai-usage-context",
                malakt_words::tell(CONTEXT_LABEL),
                text,
                cx,
            )
            .test_support(),
        )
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

#[derive(Clone)]
pub struct Watched {
    pub provider: Provider,
    pub model: String,
    pub key: KeyState,
    pub context: Option<ContextSize>,
    pub agent: Option<AgentShell>,
    pub conversation: String,
}

impl Watched {
    pub fn of(session: &crate::ai::Session, cx: &App) -> Self {
        let (profile, runs) = (session.agent_profile.clone(), session.agent_place());
        Self {
            provider: session.provider,
            model: session.model().to_owned(),
            key: session.key.clone(),
            context: session.context_meter(),
            conversation: session.conversation.clone(),
            agent: session.provider.is_agent().then(|| AgentShell {
                label: crate::term::agent_shell_shown(profile.as_deref(), runs.as_deref(), cx),
                profile,
                runs,
            }),
        }
    }

    fn billing(&self) -> Billing {
        match source_of(&self.key) {
            Some(_) => billing(self.provider, &self.model),
            None => Billing::Free,
        }
    }

    pub fn look(&self, how: &str, cx: &mut App) {
        let (Some(usage), billing) = (present(cx), self.billing()) else {
            return;
        };
        let slot = slot_for(billing, self.agent.as_ref(), cx);
        let how = how.to_owned();
        cx.defer(move |cx| {
            usage.update(cx, |usage, cx| match how.as_str() {
                "open" => usage.open_at(billing, slot, cx),
                "retry" => usage.retry_at(billing, slot, cx),
                _ => usage.ensure(billing, slot, cx),
            });
        });
    }

    pub(crate) fn help(&self, gauge: &Gauge, cx: &App) -> Option<Help> {
        let Billing::Plan(plan) = self.billing() else {
            return None;
        };
        let runs = self.agent.as_ref().and_then(|agent| agent.runs.as_deref());
        let shell = crate::term::agent_shell(runs, cx);
        help_of(plan, gauge.fault.as_deref()?, &shell, cx)
    }

    pub fn gauge(&self, cx: &App) -> Gauge {
        let mut gauge = Gauge {
            keyed: source_of(&self.key).is_some(),
            context: self.context.clone(),
            shell: self.agent.as_ref().map(|agent| agent.label.clone()),
            model: self.model.clone(),
            ..Gauge::of(self.provider)
        };
        let Some(usage) = present(cx) else {
            return gauge;
        };
        let usage = usage.read(cx);
        match self.billing() {
            Billing::Plan(plan) => {
                let runs = self.agent.as_ref().and_then(|agent| agent.runs.as_deref());
                let Some(fetch) = usage.meters.get(&slot_of(plan, runs, cx)) else {
                    gauge.loading = true;
                    return gauge;
                };
                fetch.reading.show(&mut gauge, Instant::now());
            }
            Billing::Api(service) => {
                match usage.session(&self.conversation, cx) {
                    Ok(session) => gauge.session = session,
                    Err(why) => gauge.fault = Some(why.to_string()),
                }
                match usage.bill(service) {
                    Ok(bill) => gauge.bill = bill,
                    Err(why) => gauge.fault = Some(why.to_string()),
                }
                gauge.loading = gauge.bill.is_none() && gauge.fault.is_none();
            }
            Billing::Free => {}
        }
        gauge
    }
}

#[allow(clippy::too_many_arguments)]
pub fn pill(
    provider: Provider,
    model: &str,
    key: &KeyState,
    context: Option<ContextSize>,
    agent: Option<AgentShell>,
    talk: WeakEntity<Session>,
    conversation: String,
    words: bool,
    cx: &mut App,
) -> Option<AnyElement> {
    let source = source_of(key);
    let billing = billing(provider, model);
    if source.is_none() || billing == Billing::Free {
        return context.map(|context| context_pill(context, agent, talk, cx));
    }
    let usage = present(cx)?;
    let slot = slot_for(billing, agent.as_ref(), cx);
    let started = usage.read(cx).started(billing, slot.as_ref());
    if !started {
        cx.defer({
            let (usage, slot) = (usage.clone(), slot.clone());
            move |cx| usage.update(cx, |u, cx| u.ensure(billing, slot, cx))
        });
    }
    let shown = usage.read(cx);
    let (face, label): (AnyElement, String) = match billing {
        Billing::Plan(plan) => {
            let slot = slot_of(plan, agent.as_ref().and_then(|a| a.runs.as_deref()), cx);
            let meter = shown.meter_at(&slot);
            let percent = meter.map_or(0., Meter::peak);
            let left = left_text(percent);
            let drawn = if words {
                left.clone()
            } else {
                left_percent(percent)
            };
            let label = match meter {
                Some(_) => say!("使用量 {left}", left),
                None => say!("使用量").into(),
            };
            let face = div()
                .flex()
                .items_center()
                .gap_1p5()
                .map(|d| {
                    if plan.unreadable() {
                        d.child(
                            context
                                .as_ref()
                                .map_or_else(|| say!("使用量").to_string(), |c| c.text()),
                        )
                    } else if meter.is_none() && plan.needs_official_usage() {
                        d.child(match shown.error_at(&slot) {
                            Some(e) if e == meter::unset() => meter::unset(),
                            Some(_) => meter::unavailable(),
                            None => "…".into(),
                        })
                    } else {
                        d.child(ring(percent, cx))
                            .when(meter.is_some(), |d| d.child(drawn))
                    }
                })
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
                say!("API 料金 {text}", text),
            )
        }
        Billing::Free => return None,
    };
    let opened = usage.downgrade();
    let shown_context = context.clone();
    let shown_conversation = conversation.clone();
    let (shown_slot, opened_slot) = (slot.clone(), slot);
    Some(
        div()
            .id("ai-usage-hover")
            .flex_none()
            .tooltip(move |window, cx| {
                let context = shown_context.clone();
                let conversation = shown_conversation.clone();
                let slot = shown_slot.clone();
                gpui_kit::component::tooltip::Tooltip::element(move |_, cx| {
                    tip(billing, slot.as_ref(), &conversation, context.clone(), cx)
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
                            let _ = opened.update(cx, |u, cx| {
                                u.help = None;
                                u.open_at(billing, opened_slot.clone(), cx)
                            });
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
                        panel(
                            provider,
                            billing,
                            &conversation,
                            context.clone(),
                            agent.as_ref(),
                            &talk,
                            cx,
                        )
                    }),
            )
            .into_any_element(),
    )
}

fn tip_lines(
    billing: Billing,
    slot: Option<&Slot>,
    conversation: &str,
    usage: &Usage,
    cx: &App,
) -> Vec<(String, Option<String>)> {
    match billing {
        Billing::Plan(plan) => match slot.and_then(|slot| usage.meter_at(slot)) {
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
                    let text = spend_text(spend);
                    lines.push((say!("従量 {text}", text), None));
                }
                lines
            }
            None if plan.unreadable() => vec![(say!("使用量").to_owned(), None)],
            None => vec![(
                slot.and_then(|slot| usage.error_at(slot))
                    .map_or_else(|| say!("使用量").to_owned(), |e| e.to_string()),
                None,
            )],
        },
        Billing::Api(service) => match usage.bill(service) {
            Ok(Some(bill)) => vec![
                (
                    match usage.session(conversation, cx) {
                        Ok(Some(session)) => say!(
                            "セッション {amount}",
                            amount = money(session, bill.estimated)
                        ),
                        Ok(None) => say!("セッション {amount}", amount = "…"),
                        Err(e) => e.to_string(),
                    },
                    None,
                ),
                (
                    say!("今日 {amount}", amount = money(bill.today, bill.estimated)),
                    None,
                ),
                (
                    say!(
                        "{month} 月 {amount}",
                        month = month_text(chrono::Local::now().date_naive()),
                        amount = money(bill.month, bill.estimated)
                    ),
                    None,
                ),
            ],
            Ok(None) => vec![(say!("API 料金").to_owned(), None)],
            Err(e) => vec![(e.to_string(), None)],
        },
        Billing::Free => Vec::new(),
    }
}

fn tip(
    billing: Billing,
    slot: Option<&Slot>,
    conversation: &str,
    context: Option<ContextSize>,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let mut lines = tip_lines(billing, slot, conversation, shared(cx).read(cx), cx);
    if let Some(context) = context {
        lines.push((
            format!("{} {}", malakt_words::tell(CONTEXT_LABEL), context.text()),
            None,
        ));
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
    fn started(&self, billing: Billing, slot: Option<&Slot>) -> bool {
        match billing {
            Billing::Plan(_) => slot
                .and_then(|slot| self.meters.get(slot))
                .is_some_and(|f| f.reading.at.is_some() || f.reading.loading),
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

fn head(
    title: SharedString,
    access: Access,
    sub: Option<String>,
    page: Option<String>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(title)
                .child(access_badge(access, true))
                .when_some(sub, |d, sub| {
                    d.child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(sub.to_owned()),
                    )
                }),
        )
        .when_some(page, |d, page| {
            d.child(
                button("ai-usage-page")
                    .ghost()
                    .xsmall()
                    .icon(app_icon("external-link"))
                    .tooltip(say!("使用量のページ"))
                    .on_click(move |_, _, cx| cx.open_url(&page)),
            )
        })
}

fn panel(
    provider: Provider,
    billing: Billing,
    conversation: &str,
    context: Option<ContextSize>,
    shell: Option<&AgentShell>,
    talk: &WeakEntity<Session>,
    cx: &App,
) -> AnyElement {
    let usage = usage_panel(provider, billing, conversation, shell, cx);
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
                .when_some(shell, |d, shell| d.child(shell_line(shell, talk, cx))),
        )
        .into_any_element()
}

fn help_button(plan: Plan) -> AnyElement {
    button("ai-usage-help")
        .ghost()
        .xsmall()
        .flex_none()
        .icon(app_icon("circle-question-mark"))
        .tooltip(say!("取得できない理由"))
        .on_click(move |_, _, cx| shared(cx).update(cx, |usage, cx| usage.toggle_help(plan, cx)))
        .into_any_element()
}

fn help_block(help: Help, copied: bool, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let Help { why, prompt } = help;
    let told = why.join(" ");
    let copy = button("ai-usage-copy")
        .outline()
        .xsmall()
        .icon(app_icon(if copied { "check" } else { "copy" }))
        .label(say!("コピー"))
        .on_click({
            let prompt = prompt.clone();
            move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(prompt.clone()));
                shared(cx).update(cx, |usage, cx| {
                    usage.copied = true;
                    cx.notify();
                });
            }
        });
    div()
        .id("ai-usage-help-block")
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .id("ai-usage-why")
                .aria_label(told)
                .flex()
                .flex_col()
                .gap_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .children(why.into_iter().map(|line| div().child(line)))
                .test_support(),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded(px(8.))
                .overflow_hidden()
                .bg(theme.muted)
                .child(line(say!("AI に送るプロンプト"), copy, cx))
                .child(
                    div()
                        .id("ai-usage-prompt")
                        .h(px(140.))
                        .aria_label(prompt.clone())
                        .overflow_y_scrollbar()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .text_xs()
                                .children(prompt.lines().map(|line| div().child(line.to_owned()))),
                        ),
                ),
        )
        .test_support()
}

fn usage_panel(
    provider: Provider,
    billing: Billing,
    conversation: &str,
    agent: Option<&AgentShell>,
    cx: &App,
) -> AnyElement {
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
    let slot = slot_for(billing, agent, cx);
    let retried = slot.clone();
    let error_line =
        |text: SharedString, note: Option<SharedString>, loading: bool, ask: Option<AnyElement>| {
            let retried = retried.clone();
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
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_start()
                        .gap_1()
                        .child(
                            div()
                                .id("ai-usage-error-text")
                                .min_w_0()
                                .child(text)
                                .when_some(note, |text, note| {
                                    text.tooltip(move |window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(note.clone())
                                            .build(window, cx)
                                    })
                                }),
                        )
                        .children(ask),
                )
                .child(
                    button("ai-usage-retry")
                        .ghost()
                        .xsmall()
                        .flex_none()
                        .icon(app_icon("rotate-cw"))
                        .tooltip(say!("再読み込み"))
                        .loading(loading)
                        .on_click(move |_, _, cx| {
                            let slot = retried.clone();
                            shared(cx).update(cx, |usage, cx| usage.retry_at(billing, slot, cx))
                        }),
                )
                .test_support()
        };
    let access = provider.access();
    match billing {
        Billing::Plan(plan) => {
            let slot = slot.unwrap_or_else(|| usage.latest_of(plan));
            let loading = usage.loading_at(&slot);
            let Some(meter) = usage.meter_at(&slot) else {
                let body = body.child(head(
                    provider.label().into(),
                    access,
                    None,
                    Some(plan.page().into()),
                    cx,
                ));
                if plan.unreadable() {
                    return body.into_any_element();
                }
                return match usage.error_at(&slot) {
                    Some(e) => {
                        let shell = crate::term::agent_shell(
                            agent.and_then(|agent| agent.runs.as_deref()),
                            cx,
                        );
                        let help = help_of(plan, &e, &shell, cx);
                        let ask = help.as_ref().map(|_| help_button(plan));
                        let note = usage.note_at(&slot);
                        body.child(error_line(e, note, loading, ask))
                            .when_some(help.filter(|_| usage.help == Some(plan)), |body, help| {
                                body.child(help_block(help, usage.copied, cx))
                            })
                    }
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
                access,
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
                let text = spend_text(spend);
                body = body.child(priced("ai-usage-spend", say!("従量"), text, cx).test_support());
            }
            if let Some(e) = usage.error_at(&slot) {
                body = body.child(error_line(e, usage.note_at(&slot), loading, None));
            }
            body.into_any_element()
        }
        Billing::Api(service) => {
            let body = body.child(head(
                provider.label().into(),
                access,
                Some(say!("API 料金").into()),
                None,
                cx,
            ));
            match usage.bill(service) {
                Err(e) => body
                    .child(error_line(e, None, false, None))
                    .into_any_element(),
                Ok(None) => body
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("…"),
                    )
                    .into_any_element(),
                Ok(Some(bill)) => {
                    let month = month_text(chrono::Local::now().date_naive());
                    let mut body = match usage.session(conversation, cx) {
                        Ok(session) => body.child(
                            priced(
                                "ai-usage-session",
                                say!("セッション"),
                                session.map_or_else(
                                    || "…".into(),
                                    |session| money(session, bill.estimated),
                                ),
                                cx,
                            )
                            .test_support(),
                        ),
                        Err(e) => body.child(error_line(e, None, false, None)),
                    };
                    body = body
                        .child(
                            priced(
                                "ai-usage-today",
                                say!("今日"),
                                money(bill.today, bill.estimated),
                                cx,
                            )
                            .test_support(),
                        )
                        .child(
                            priced(
                                "ai-usage-month",
                                say!("{month} 月", month),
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

fn month_text(day: chrono::NaiveDate) -> String {
    match malakt_words::counts_months(malakt_words::shown()) {
        true => day.month().to_string(),
        false => day.format("%b").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use malakt_ai::keys::KeyStore;
    use malakt_ai::shell::Shell;
    use serde_json::json;

    use super::{asks_usage, month_text, read_meter, used_fraction, AiConfig, Plan, Provider};
    use malakt_words::{say, within, Lang};

    #[test]
    fn the_month_is_a_number_in_japanese_and_a_name_in_english() {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let shown = || say!("{month} 月", month = month_text(day));
        assert_eq!(shown(), "12 月");
        assert_eq!(within(Lang::En, shown), "Dec");
    }

    struct LockedKeys;

    impl KeyStore for LockedKeys {
        fn read(&self, _: &str, _: &str) -> Result<Option<String>, String> {
            panic!()
        }

        fn write(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
            panic!()
        }

        fn remove(&self, _: &str, _: &str) -> Result<(), String> {
            panic!()
        }
    }

    #[test]
    fn the_agent_quota_is_used_first_and_the_status_line_when_it_fails() {
        let dir = tempfile::tempdir().unwrap();
        let config = AiConfig {
            files: dir.path().into(),
            ..AiConfig::default()
        };
        let read = |answer: Result<u64, ()>| {
            read_meter(
                Plan::ClaudeCode,
                &config,
                &Shell::standard(),
                &|_, _| panic!(),
                &|_, _| panic!(),
                Some(&move |_| match answer {
                    Ok(percent) => Ok(json!({"pools": [{"poolId": "plan", "meters": [
                        {"meterId": "five_hour", "usedPercent": percent}
                    ]}]})),
                    Err(()) => Err("q7xk2mvp".into()),
                }),
            )
        };
        assert_eq!(read(Err(())), Err("未取得".into()));
        let status = dir.path().join("claude-statusline.json");
        let limits = json!({"rate_limits":{"five_hour":{"used_percentage":12,"resets_at":super::now_unix()+60}}});
        std::fs::write(&status, limits.to_string()).unwrap();
        assert_eq!(read(Err(())).unwrap().peak(), 12.);
        assert_eq!(read(Ok(34)).unwrap().peak(), 34.);
    }

    #[test]
    fn missing_usage_never_reads_keys_or_falls_back_to_http() {
        let dir = tempfile::tempdir().unwrap();
        let config = AiConfig {
            files: dir.path().into(),
            keys: Arc::new(LockedKeys),
            env: Arc::new(|_| panic!()),
            post: Arc::new(|_, _, _, _| panic!()),
            get: Arc::new(|_, _| panic!()),
            ..AiConfig::default()
        };
        let read = |plan| {
            read_meter(
                plan,
                &config,
                &Shell::standard(),
                &|_, _| panic!(),
                &|command, _| {
                    assert!(!command.contains("npx"));
                    if command.ends_with("usage --help") {
                        Ok("Usage: q7xk2mvp usage [options]\n  --json".into())
                    } else if command.ends_with(" --help") {
                        Ok("  usage [options]".into())
                    } else {
                        assert!(command.ends_with(" usage --json"));
                        Err("q7xk2mvp".into())
                    }
                },
                None,
            )
        };
        assert_eq!(read(Plan::ClaudeCode), Err("未設定".into()));
        for plan in [Plan::Cursor, Plan::CursorAgent, Plan::GrokBuild] {
            assert_eq!(read(plan), Err("未取得".into()));
        }
        let go = AiConfig {
            keys: Arc::new(malakt_ai::keys::MemoryKeys::default()),
            env: Arc::new(|_| None),
            get: Arc::new(|_, _| panic!()),
            post: Arc::new(|_, _, _, _| panic!()),
            ..AiConfig::default()
        };
        assert_eq!(
            read_meter(
                Plan::OpenCode,
                &go,
                &Shell::standard(),
                &|_, _| panic!(),
                &|_, _| panic!(),
                None
            ),
            Err("未取得".into())
        );
        let status = dir.path().join("claude-statusline.json");
        let limits = json!({"rate_limits":{"five_hour":{"used_percentage":12,"resets_at":super::now_unix()+60}}});
        std::fs::write(&status, limits.to_string()).unwrap();
        assert_eq!(read(Plan::ClaudeCode).unwrap().peak(), 12.);
        std::fs::File::options()
            .write(true)
            .open(&status)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - super::GAP)
            .unwrap();
        assert_eq!(read(Plan::ClaudeCode), Err("未取得".into()));
    }

    #[test]
    fn the_ring_fills_with_what_was_used() {
        assert_eq!(used_fraction(12.), 0.12);
    }

    #[test]
    fn a_reply_asks_for_its_tokens_where_the_service_needs_it() {
        assert!(asks_usage(Provider::OpenCode));
        assert!(!asks_usage(Provider::Claude));
        assert!(!asks_usage(Provider::Compat(
            &malakt_ai::provider::Compat::BUILT_IN[5]
        )));
    }
}
