use super::{agent, services, work, Values};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use malakt_ai::context::{known_window, tokens_of, ContextSize, Part};
use malakt_ai::gauge::{self, Billing, Gauge, Plan};
use malakt_ai::provider::Provider;
use malakt_ai::reply;
use malakt_ai::usage::{self as meter, Meter, Tokens};
use malakt_core::{ai_usage::Spent, Store};
use serde::Deserialize;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const GAP: Duration = Duration::from_secs(60);
const SETTLE: Duration = Duration::from_secs(3);
const UPDATE_PC: &str = "PC のアプリを更新してください";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Now,
    See,
    Open,
    Retry,
}

type Paid = (&'static str, String, Tokens);

#[derive(Default)]
struct Turned {
    used: Option<u64>,
    parts: Vec<u64>,
}

thread_local! {
    static TURNED: RefCell<Turned> = RefCell::default();
    static PLUGINS: Cell<u64> = const { Cell::new(0) };
    static PAID: RefCell<Vec<Paid>> = const { RefCell::new(Vec::new()) };
}

type Key = (PathBuf, &'static str, String, String);

#[derive(Default, Clone)]
struct Seen {
    meter: Option<Meter>,
    fault: Option<String>,
    note: Option<String>,
    at: Option<Instant>,
    used: Option<Instant>,
    reading: Arc<Mutex<()>>,
}

impl Seen {
    fn due(&self) -> Option<Instant> {
        let used = self.used?;
        let settled = used + SETTLE;
        Some(self.at.map_or(settled, |at| settled.max(at + GAP)))
    }

    fn wants(&self, how: How) -> bool {
        let Some(at) = self.at else {
            return how != How::Now;
        };
        match how {
            How::Now => false,
            How::See => self.due().is_some_and(|due| Instant::now() >= due),
            How::Open => at.elapsed() >= GAP,
            How::Retry => true,
        }
    }
}

static SEEN: LazyLock<Mutex<HashMap<Key, Seen>>> = LazyLock::new(Mutex::default);
static UNKEPT: LazyLock<Mutex<HashMap<(PathBuf, &'static str), String>>> =
    LazyLock::new(Mutex::default);
type Windows = HashMap<(String, String), Option<u64>>;

static WINDOWS: LazyLock<Mutex<Windows>> = LazyLock::new(Mutex::default);

fn held<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

fn provider(v: &Values) -> Option<Provider> {
    Provider::parse(v.get("provider")?)
}

fn home(s: &Store) -> PathBuf {
    s.path().map(PathBuf::from).unwrap_or_default()
}

fn account(plan: Plan, v: &Values) -> String {
    let token = v.get("token").map(|key| key.trim()).unwrap_or_default();
    match plan {
        Plan::Go => malakt_core::attachment::hash_of(token.as_bytes()),
        Plan::ChatGpt => email(token).unwrap_or_default(),
        _ => String::new(),
    }
}

fn seat(s: &Store, v: &Values, plan: Plan) -> Key {
    let place = match plan {
        Plan::Go => String::new(),
        _ => agent::at(s).unwrap_or_default(),
    };
    (home(s), plan.name(), place, account(plan, v))
}

pub(super) fn begin() {
    TURNED.take();
    PLUGINS.set(0);
}

pub(super) fn plugins(tools: &[Value]) {
    let own = tools.iter().filter(|tool| {
        let name = tool["name"].as_str().unwrap_or_default();
        crate::manifest::split_tool_name(name).is_some()
    });
    PLUGINS.set(own.map(|tool| tokens_of(&tool.to_string())).sum());
}

fn parts(payload: &Value) -> Vec<u64> {
    let mut sizes = [0; Part::ALL.len()];
    for message in payload["messages"].as_array().into_iter().flatten() {
        let text = message["content"].as_str().unwrap_or_default();
        let size = tokens_of(text);
        let part = match message["role"].as_str() {
            Some("system") if text.ends_with(malakt_ai::tools::CARRY_OUT) => Part::Tools,
            Some("system") if super::tells_skills(text) => Part::Skills,
            Some("system") => Part::System,
            _ if text.starts_with(work::RESULT) || text.starts_with(super::TOOL_RESULT) => {
                Part::Results
            }
            _ => Part::Talk,
        };
        let note = match part {
            Part::Talk => text.find(malakt_ai::tools::NOTE_HEAD),
            _ => None,
        };
        let note = note.map_or(0, |at| tokens_of(&text[at..])).min(size);
        sizes[Part::Notes as usize] += note;
        sizes[part as usize] += size - note;
    }
    let plugins = PLUGINS.get().min(sizes[Part::Tools as usize]);
    sizes[Part::Tools as usize] -= plugins;
    sizes[Part::Plugins as usize] += plugins;
    sizes.to_vec()
}

pub(super) fn spent(
    place: Option<&agent::Place>,
    v: &Values,
    payload: &Value,
    tokens: Option<Tokens>,
) {
    let parts = parts(payload);
    let all = tokens.map(|t| t.input + t.output + t.cache_read + t.cache_write);
    TURNED.set(Turned {
        used: Some(all.unwrap_or_else(|| parts.iter().sum())),
        parts,
    });
    let Some(provider) = provider(v) else {
        return;
    };
    match (gauge::billing(provider), tokens) {
        (Billing::Api(service), Some(tokens)) => {
            let model = payload["model"].as_str().unwrap_or_default().to_owned();
            PAID.with_borrow_mut(|paid| paid.push((service, model, tokens)));
        }
        (Billing::Plan(plan), _) => {
            let now = Instant::now();
            let own = account(plan, v);
            for ((_, name, at, who), seen) in held(&SEEN).iter_mut() {
                let here = *who == own && place.is_none_or(|place| place.at() == *at);
                if *name == plan.name() && here && seen.used.is_none() {
                    seen.used = Some(now);
                }
            }
        }
        _ => {}
    }
}

pub(super) fn keep(chat: &mut Value) {
    let turned = TURNED.take();
    if let Some(used) = turned.used {
        chat["ctx"] = json!(used);
        chat["ctxp"] = json!(turned.parts);
    }
}

pub(in crate::native) fn record(s: &Store) {
    for (service, model, tokens) in PAID.take() {
        let spent = Spent {
            input: tokens.input,
            output: tokens.output,
            cache_read: tokens.cache_read,
            cache_write: tokens.cache_write,
            reported: tokens.cost,
        };
        let at = (home(s), service);
        match s.add_ai_usage(&gauge::today(), service, &model, &spent) {
            Ok(()) => held(&UNKEPT).remove(&at),
            Err(why) => held(&UNKEPT).insert(at, format!("API 料金を記録できませんでした: {why}")),
        };
    }
}

fn get(url: &str, headers: &[(&'static str, String)]) -> Result<String, String> {
    services::get(url, headers, false, reply::describe)
}

fn email(token: &str) -> Option<String> {
    let claims = URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?).ok()?;
    let claims: Value = serde_json::from_slice(&claims).ok()?;
    let profile = &claims["https://api.openai.com/profile"]["email"];
    let found = profile.as_str().or(claims["email"].as_str());
    found.map(str::to_owned)
}

type Read = Result<Meter, (String, Option<String>)>;

fn read(s: &Store, v: &Values, plan: Plan) -> Read {
    let token = v.get("token").map(|key| key.trim()).unwrap_or_default();
    #[cfg(feature = "stage")]
    if let Some(meter) = crate::stage::meter(v) {
        return Ok(meter);
    }
    if plan == Plan::Go {
        return meter::opencode_go(token, &get)
            .map_err(|why| (malakt_ai::brief(&why).to_owned(), None));
    }
    let email = (plan == Plan::ChatGpt).then(|| email(token)).flatten();
    let told = agent::meter(s, v, plan.name(), email);
    let told = told.map_err(|why| (malakt_ai::brief(&why.to_string()).to_owned(), None))?;
    if let Some(why) = told["error"].as_str() {
        return Err((why.to_owned(), told["note"].as_str().map(str::to_owned)));
    }
    serde_json::from_value(told["meter"].clone()).map_err(|_| (UPDATE_PC.to_owned(), None))
}

fn plan_seen(s: &Store, v: &Values, plan: Plan, how: How) -> Seen {
    let key = seat(s, v, plan);
    let find = || held(&SEEN).entry(key.clone()).or_default().clone();
    let before = find();
    if !before.wants(how) {
        return before;
    }
    let _reading = held(&before.reading);
    let now = find();
    if now.at != before.at {
        return now;
    }
    let started = Instant::now();
    let done = read(s, v, plan);
    let mut all = held(&SEEN);
    let seen = all.entry(key).or_default();
    seen.at = Some(Instant::now());
    seen.used = seen.used.filter(|used| *used > started);
    match done {
        Ok(meter) => (seen.meter, seen.fault, seen.note) = (Some(meter), None, None),
        Err((fault, note)) => (seen.fault, seen.note) = (Some(fault), note),
    }
    seen.clone()
}

fn bill(s: &Store, service: &'static str, how: How, gauge: &mut Gauge) {
    let at = (home(s), service);
    if matches!(how, How::Open | How::Retry) {
        held(&UNKEPT).remove(&at);
    }
    if let Some(why) = held(&UNKEPT).get(&at) {
        gauge.fault = Some(why.clone());
        return;
    }
    let rows = match s.ai_usage_since(service, &gauge::month_start()) {
        Ok(rows) => rows,
        Err(why) => {
            gauge.fault = Some(format!("API 料金の記録を読めませんでした: {why}"));
            return;
        }
    };
    let file = at.0.with_file_name(gauge::PRICES_FILE);
    let prices = match (rows.iter().any(gauge::counted), how) {
        (false, _) => None,
        (true, How::Now) => {
            let kept = gauge::fresh_prices(&file);
            gauge.loading = kept.is_none();
            kept
        }
        (true, _) => match gauge::read_prices(&file, &get) {
            Ok(prices) => Some(prices),
            Err(why) => {
                gauge.fault = Some(why);
                return;
            }
        },
    };
    gauge.bill = gauge::bill(&rows, prices.as_ref(), &gauge::today());
}

fn window(v: &Values, how: How) -> Result<Option<u64>, ()> {
    let model = v.get("model").map(|m| m.trim()).unwrap_or_default();
    let provider = provider(v);
    let listed = matches!(
        provider,
        Some(Provider::OpenCode | Provider::OpenCodeGo | Provider::Local)
    );
    if listed {
        let id = provider.map_or("", |p| p.as_str());
        let key = (format!("{id} {}", v["endpoint"]), model.to_owned());
        let kept = held(&WINDOWS).get(&key).copied();
        let found = match (kept, how) {
            (Some(found), How::Now | How::See) | (Some(found @ Some(_)), _) => found,
            (None, How::Now) => return Err(()),
            _ => {
                let found = services::window(v, model);
                held(&WINDOWS).insert(key, found);
                found
            }
        };
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(known_window(model, provider == Some(Provider::ChatGpt)))
}

pub(super) fn seen_window(v: &Values, model: &str) -> Option<u64> {
    let key = (
        format!("{} {}", provider(v)?.as_str(), v.get("endpoint")?),
        model.to_owned(),
    );
    held(&WINDOWS).get(&key).copied().flatten()
}

fn context(s: &Store, chat: &str, window: Option<u64>) -> super::Result<Option<ContextSize>> {
    let Some(saved) = s.setting(&super::key(chat))? else {
        return Ok(None);
    };
    let saved: Value = serde_json::from_str(&saved)?;
    let parts = saved["ctxp"].as_array().into_iter().flatten();
    let parts: Vec<u64> = parts.filter_map(Value::as_u64).collect();
    let used = saved["ctx"].as_u64();
    Ok(used.map(|used| ContextSize::new(used, window, &parts)))
}

pub(in crate::native) fn drawn(
    s: &Store,
    chat: &str,
    how: How,
    v: &Values,
) -> super::Result<Value> {
    let mut v = v.clone();
    for key in ["endpoint", "token", "model"] {
        v.entry(key.to_owned()).or_default();
    }
    let runs = agent::is_agent(&v);
    let provider = provider(&v);
    let mut gauge = Gauge::of(provider.unwrap_or(Provider::Local));
    gauge.keyed = runs || !v["token"].trim().is_empty();
    if context(s, chat, None)?.is_some() {
        let window = window(&v, how);
        gauge.context = context(s, chat, window.unwrap_or_default())?;
        gauge.loading = window.is_err();
    }
    let billing = match provider {
        Some(provider) if gauge.keyed => gauge::billing(provider),
        _ => Billing::Free,
    };
    match billing {
        Billing::Plan(plan) => {
            let seen = plan_seen(s, &v, plan, how);
            let due = seen.due().filter(|_| seen.at.is_some());
            gauge.again =
                due.map(|due| due.saturating_duration_since(Instant::now()).as_secs() + 1);
            gauge.loading |= seen.at.is_none();
            (gauge.meter, gauge.fault, gauge.note) = (seen.meter, seen.fault, seen.note);
        }
        Billing::Api(service) => bill(s, service, how, &mut gauge),
        Billing::Free => {}
    }
    if runs {
        gauge.shell = work::shell_name(s)?;
    }
    Ok(json!({"usage": gauge.drawn()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::chat::{open, respond};
    use crate::pc::desk::{alone, Far};
    use malakt_link::Keys;

    fn values(rows: &[(&str, &str)]) -> Values {
        let rows = rows.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned()));
        rows.collect()
    }

    #[test]
    fn a_reply_leaves_the_size_of_the_context_and_its_cost() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("q7xk2m")).unwrap();
        let bot = s.create_ai_bot("t6wy8k", "吾輩は猫である。").unwrap().id;
        let chat = open(&s, &bot, None, None, None).unwrap();
        let id = chat["id"].as_str().unwrap().to_owned();
        let v = values(&[
            ("provider", "claude"),
            ("endpoint", services::CLAUDE),
            ("token", "h3nd8wzr"),
            ("model", "claude-opus-5-1"),
            ("message", "名前はまだ無い。"),
            ("include", "true"),
            ("tools", "true"),
        ]);
        let ask = |s: &Store, how: How| drawn(s, &id, how, &v).unwrap()["usage"].take();
        assert_eq!(ask(&s, How::Now)["context"], Value::Null);
        assert_eq!(ask(&s, How::Now)["face"]["text"], "$0.00");
        let tokens = Tokens {
            input: 30_000,
            output: 10_000,
            ..Tokens::default()
        };
        respond(&mut s, chat, v.clone(), |v, payload| {
            spent(None, v, payload, Some(tokens));
            Ok("fj48a6".into())
        })
        .unwrap();
        record(&s);
        let shelf = json!({"anthropic": {"claude-opus-5-1": {"input": 5.0, "output": 25.0}}});
        std::fs::write(dir.path().join(gauge::PRICES_FILE), shelf.to_string()).unwrap();
        let told = ask(&s, How::Now);
        assert_eq!(told["context"]["text"], "40K / 1M 4%");
        let parts = told["context"]["parts"].as_array().unwrap();
        let labels: Vec<&Value> = parts.iter().map(|part| &part["label"]).collect();
        assert_eq!(
            labels,
            ["システムプロンプト", "ツール定義", "アプリの補足", "会話"]
        );
        assert_eq!(told["head"]["sub"], "API 料金");
        assert_eq!(told["face"]["text"], "$0.40");
        assert_eq!(told["loading"], false);
    }

    #[test]
    fn a_plan_run_on_the_pc_shows_the_same_meter_as_the_pc() {
        let _one = alone();
        let far = Far::start("p7a2b4");
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("x6r82k")).unwrap();
        s.set_setting("mobile.pcs", Some(&json!([far.row()]).to_string()))
            .unwrap();
        let secret = Keys::generate().unwrap().text();
        let v = values(&[
            ("provider", "acp-agy"),
            ("endpoint", agent::PC),
            ("pcSecret", &secret),
            ("model", "default"),
        ]);
        let ask = |how: How| drawn(&s, "", how, &v).unwrap()["usage"].take();
        let first = ask(How::Now);
        assert_eq!(first["loading"], true);
        assert_eq!(first["label"], "使用量");
        assert!(far.ran().is_empty());
        let told = ask(How::See);
        assert_eq!(told["face"]["text"], "残り 60%");
        assert_eq!(told["head"]["name"], "q7xk2mvp");
        assert_eq!(told["shell"], far.row()["name"]);
        assert_eq!(far.ran()[0]["usage"], "antigravity");
        ask(How::Open);
        assert_eq!(far.ran().len(), 1);
        assert_eq!(ask(How::Now)["again"], Value::Null);
        spent(None, &v, &json!({"messages": []}), None);
        assert!(ask(How::Now)["again"].as_u64().unwrap() > 50);
        ask(How::Retry);
        assert_eq!(far.ran().len(), 2);
        *far.front.fails.lock().unwrap() = Some("名前はまだ無い。".into());
        let told = ask(How::Retry);
        assert_eq!(told["fault"], "名前はまだ無い。");
        assert_eq!(told["face"]["text"], "残り 60%");
        crate::pc::close(&far.id);
    }

    #[test]
    fn a_service_without_a_key_shows_only_the_context() {
        let mut s = Store::open_in_memory().unwrap();
        let v = values(&[("provider", "claude"), ("model", "claude-opus-5-1")]);
        assert_eq!(drawn(&s, "", How::Now, &v).unwrap()["usage"], Value::Null);
        s.set_setting(
            &crate::native::chat::key("q7xk2m"),
            Some(&json!({"ctx": 1200, "ctxp": [1]}).to_string()),
        )
        .unwrap();
        let told = drawn(&s, "q7xk2m", How::Now, &v).unwrap()["usage"].take();
        assert_eq!(told["face"]["text"], "1.2K / 1M 1%");
        assert_eq!(told.get("head"), None);
    }

    #[test]
    fn each_key_of_a_plan_has_its_own_meter() {
        let s = Store::open_in_memory().unwrap();
        let of = |token: &str| seat(&s, &values(&[("token", token)]), Plan::Go);
        assert!(of("h3nd8wzr") != of("n4rj9w"));
        assert!(of("h3nd8wzr") == of(" h3nd8wzr "));
    }
}
