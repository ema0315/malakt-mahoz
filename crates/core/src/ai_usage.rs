use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::store::Store;
use crate::Result;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Spent {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub reported: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct UsageRow {
    pub day: String,
    pub service: String,
    pub model: String,
    pub requests: u64,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub reported: f64,
}

fn signed(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn paid_key(chat: &str) -> String {
    format!("ai.paid.{chat}")
}

impl Store {
    pub fn add_ai_usage(&self, day: &str, service: &str, model: &str, spent: &Spent) -> Result<()> {
        self.add_ai_usage_in(None, day, service, model, spent)
    }

    pub fn add_ai_usage_in(
        &self,
        chat: Option<&str>,
        day: &str,
        service: &str,
        model: &str,
        spent: &Spent,
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let unpriced = |n: u64| if spent.reported.is_some() { 0 } else { n };
        self.conn
            .prepare_cached(
                "INSERT INTO ai_usage(day, service, model, requests, input, output, cache_read, cache_write, reported) \
                 VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6, ?7, ?8) \
                 ON CONFLICT(day, service, model) DO UPDATE SET \
                 requests = requests + 1, input = input + ?4, output = output + ?5, \
                 cache_read = cache_read + ?6, cache_write = cache_write + ?7, reported = reported + ?8",
            )?
            .execute(params![
                day,
                service,
                model,
                signed(unpriced(spent.input)),
                signed(unpriced(spent.output)),
                signed(unpriced(spent.cache_read)),
                signed(unpriced(spent.cache_write)),
                spent.reported.unwrap_or(0.),
            ])?;
        if let Some(chat) = chat {
            let mut rows = self.chat_ai_usage(chat)?;
            let found = rows
                .iter()
                .position(|row| row.service == service && row.model == model);
            let ix = found.unwrap_or_else(|| {
                rows.push(UsageRow {
                    service: service.to_owned(),
                    model: model.to_owned(),
                    ..UsageRow::default()
                });
                rows.len() - 1
            });
            let row = &mut rows[ix];
            row.requests += 1;
            row.input += unpriced(spent.input);
            row.output += unpriced(spent.output);
            row.cache_read += unpriced(spent.cache_read);
            row.cache_write += unpriced(spent.cache_write);
            row.reported += spent.reported.unwrap_or(0.);
            self.conn
                .prepare_cached(
                    "INSERT INTO settings(key, value) VALUES (?1, ?2) \
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                )?
                .execute(params![paid_key(chat), serde_json::to_string(&rows)?])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn chat_ai_usage(&self, chat: &str) -> Result<Vec<UsageRow>> {
        match self.setting(&paid_key(chat))? {
            Some(saved) => Ok(serde_json::from_str(&saved)?),
            None => Ok(Vec::new()),
        }
    }

    pub fn ai_usage_since(&self, service: &str, day: &str) -> Result<Vec<UsageRow>> {
        let mut statement = self.conn.prepare_cached(
            "SELECT day, service, model, requests, input, output, cache_read, cache_write, reported \
             FROM ai_usage WHERE service = ?1 AND day >= ?2 ORDER BY day, model",
        )?;
        let rows = statement.query_map(params![service, day], |row| {
            let n = |i: usize| row.get::<_, i64>(i).map(|v| u64::try_from(v).unwrap_or(0));
            Ok(UsageRow {
                day: row.get(0)?,
                service: row.get(1)?,
                model: row.get(2)?,
                requests: n(3)?,
                input: n(4)?,
                output: n(5)?,
                cache_read: n(6)?,
                cache_write: n(7)?,
                reported: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_adds_up_per_day_service_and_model_and_reads_back() {
        let path = tempfile::tempdir().unwrap();
        let file = path.path().join("q7xk2mvp.sqlite3");
        {
            let store = Store::open(&file).unwrap();
            let used = Spent {
                input: 10,
                output: 20,
                cache_read: 30,
                cache_write: 40,
                reported: None,
            };
            store
                .add_ai_usage("2026-12-08", "anthropic", "r4tn", &used)
                .unwrap();
            store
                .add_ai_usage("2026-12-09", "anthropic", "r4tn", &used)
                .unwrap();
            store
                .add_ai_usage("2026-12-09", "anthropic", "r4tn", &used)
                .unwrap();
            store
                .add_ai_usage(
                    "2026-12-09",
                    "anthropic",
                    "x5gt",
                    &Spent {
                        reported: Some(0.25),
                        ..used
                    },
                )
                .unwrap();
            store
                .add_ai_usage("2026-12-09", "openrouter", "r4tn", &used)
                .unwrap();
        }
        let store = Store::open(&file).unwrap();
        let rows = store.ai_usage_since("anthropic", "2026-12-09").unwrap();
        assert_eq!(
            rows,
            vec![
                UsageRow {
                    day: "2026-12-09".into(),
                    service: "anthropic".into(),
                    model: "r4tn".into(),
                    requests: 2,
                    input: 20,
                    output: 40,
                    cache_read: 60,
                    cache_write: 80,
                    reported: 0.,
                },
                UsageRow {
                    day: "2026-12-09".into(),
                    service: "anthropic".into(),
                    model: "x5gt".into(),
                    requests: 1,
                    reported: 0.25,
                    ..UsageRow::default()
                },
            ]
        );
        assert_eq!(
            store
                .ai_usage_since("anthropic", "2026-12-01")
                .unwrap()
                .len(),
            3
        );
        assert!(store
            .ai_usage_since("groq", "2026-12-01")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn usage_of_a_chat_adds_up_apart_from_the_other_chats() {
        let store = Store::open_in_memory().unwrap();
        let used = Spent {
            input: 7,
            ..Spent::default()
        };
        for chat in [Some("q7xk2mvp"), Some("q7xk2mvp"), Some("r4tn"), None] {
            store
                .add_ai_usage_in(chat, "2026-12-09", "anthropic", "h3nd", &used)
                .unwrap();
        }
        let kept = store.chat_ai_usage("q7xk2mvp").unwrap();
        assert_eq!((kept.len(), kept[0].requests, kept[0].input), (1, 2, 14));
        let all = store.ai_usage_since("anthropic", "2026-12-09").unwrap();
        assert_eq!(all[0].requests, 4);
    }
}
