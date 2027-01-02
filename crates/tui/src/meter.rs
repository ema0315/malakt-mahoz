use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use malakt_ai::gauge::{self, Billing, Gauge};
use malakt_ai::usage;
use malakt_core::Store;
use serde_json::{json, Value};

use crate::seat::Seat;

#[derive(Default)]
struct Shown {
    of: String,
    label: Option<String>,
    due: Option<Instant>,
}

#[derive(Default)]
pub struct Meters {
    chats: HashMap<String, Shown>,
    asked: HashMap<u64, String>,
    open: bool,
}

impl Meters {
    pub fn wants(&mut self, chat: &str, seat: &Seat, busy: bool, now: Instant) -> bool {
        let of = format!("{} {} {busy}", seat.provider.as_str(), seat.model);
        let shown = self.chats.entry(chat.to_owned()).or_default();
        let changed = shown.of != of;
        let due = shown.due.is_some_and(|due| now >= due);
        if changed || due {
            shown.of = of;
            shown.due = None;
        }
        !busy && (changed || due)
    }

    pub fn follow(&mut self, open: bool) {
        if std::mem::replace(&mut self.open, open) != open {
            self.chats.values_mut().for_each(|shown| shown.of.clear());
        }
    }

    pub fn asked(&mut self, id: u64, chat: &str) {
        self.asked.insert(id, chat.to_owned());
    }

    pub fn app_changed(&mut self) {
        for shown in self.chats.values_mut() {
            shown.of.clear();
        }
    }

    pub fn app_gone(&mut self) {
        self.asked.clear();
    }

    pub fn told(&mut self, told: &Value, now: Instant) -> bool {
        let id = told["id"].as_u64();
        let Some(chat) = id.and_then(|id| self.asked.remove(&id)) else {
            return false;
        };
        let drawn = &told["ok"]["usage"];
        if let Some(shown) = self.chats.get_mut(&chat) {
            shown.label = drawn["label"].as_str().map(str::to_owned);
            let again = drawn["again"].as_u64();
            shown.due = again.map(|secs| now + Duration::from_secs(secs));
        }
        true
    }

    pub fn keep(&mut self, chat: &str, label: Option<String>) {
        self.chats.entry(chat.to_owned()).or_default().label = label;
    }

    pub fn label(&self, chat: &str) -> Option<&str> {
        self.chats.get(chat)?.label.as_deref()
    }
}

pub fn ask(chat: &str, bot: &str) -> Value {
    json!({"do": "mind", "chat": chat, "bot": bot, "usage": "see"})
}

pub fn recorded(store: &Store, db: &Path, seat: &Seat) -> Option<String> {
    let Billing::Api(service) = gauge::billing(seat.provider, &seat.model) else {
        return None;
    };
    let rows = usage::recorded(store, service).ok()?;
    let prices = db.with_file_name("ai-files").join(gauge::PRICES_FILE);
    let prices = gauge::read_prices(&prices, &|_, _| Err(String::new())).ok();
    let mut drawn = Gauge::of(seat.provider);
    drawn.model.clone_from(&seat.model);
    drawn.bill = Some(gauge::bill(&rows, prices.as_ref(), &gauge::today())?);
    drawn.drawn()["label"].as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_ai::usage::Tokens;
    use malakt_ai::{Effort, Provider};

    fn seat(model: &str) -> Seat {
        Seat {
            provider: Provider::OpenCode,
            model: model.into(),
            effort: Effort::Default,
            shell: None,
        }
    }

    #[test]
    fn usage_is_read_at_first_after_a_reply_and_after_a_change_of_model() {
        let (mut meters, now) = (Meters::default(), Instant::now());
        assert!(meters.wants("c4", &seat("k3"), false, now));
        assert!(!meters.wants("c4", &seat("k3"), false, now));
        assert!(!meters.wants("c4", &seat("k3"), true, now));
        assert!(meters.wants("c4", &seat("k3"), false, now));
        assert!(meters.wants("c4", &seat("m8"), false, now));
    }

    #[test]
    fn the_answer_of_the_app_is_shown_and_asked_again_when_it_says() {
        let (mut meters, now) = (Meters::default(), Instant::now());
        meters.wants("c4", &seat("k3"), false, now);
        meters.asked(7, "c4");
        let told = json!({"id": 7, "ok": {"usage": {"label": "q7xk", "again": 2}}});
        assert!(meters.told(&told, now));
        assert!(!meters.told(&told, now));
        assert_eq!(meters.label("c4"), Some("q7xk"));
        let at = |secs| now + Duration::from_secs(secs);
        assert!(!meters.wants("c4", &seat("k3"), false, at(1)));
        assert!(meters.wants("c4", &seat("k3"), false, at(2)));
    }

    #[test]
    fn a_question_left_by_a_closed_app_does_not_take_a_later_answer() {
        let (mut meters, now) = (Meters::default(), Instant::now());
        meters.asked(7, "c4");
        meters.app_gone();
        assert!(!meters.told(&json!({"id": 7, "error": "q7xk"}), now));
    }

    #[test]
    fn usage_is_read_again_when_the_app_opens_or_closes() {
        let (mut meters, now) = (Meters::default(), Instant::now());
        assert!(meters.wants("c4", &seat("k3"), false, now));
        for open in [true, false] {
            meters.follow(open);
            assert!(meters.wants("c4", &seat("k3"), false, now));
            meters.follow(open);
            assert!(!meters.wants("c4", &seat("k3"), false, now));
        }
    }

    #[test]
    fn the_cost_of_an_api_is_counted_from_the_record() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("q7.sqlite3");
        let store = Store::open(&db).unwrap();
        let tokens = Tokens {
            cost: Some(0.5),
            ..Tokens::default()
        };
        usage::record(&store, "opencode", "k3", &tokens).unwrap();
        let label = recorded(&store, &db, &seat("k3"));
        assert!(label.is_some_and(|label| label.contains("$0.50")));
    }
}
