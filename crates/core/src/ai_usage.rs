use rusqlite::params;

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

#[derive(Debug, Clone, PartialEq, Default)]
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

impl Store {
    pub fn add_ai_usage(&self, day: &str, service: &str, model: &str, spent: &Spent) -> Result<()> {
        let unpriced = |n: u64| {
            if spent.reported.is_some() {
                0
            } else {
                signed(n)
            }
        };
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
                unpriced(spent.input),
                unpriced(spent.output),
                unpriced(spent.cache_read),
                unpriced(spent.cache_write),
                spent.reported.unwrap_or(0.),
            ])?;
        Ok(())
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
}
