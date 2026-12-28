use std::time::{Duration, Instant};

pub const IDLE: Duration = Duration::from_secs(60 * 60);
pub const MOST: usize = 4;

pub struct Pool<T> {
    held: Vec<Held<T>>,
}

struct Held<T> {
    chat: String,
    since: Instant,
    value: T,
}

impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self { held: Vec::new() }
    }
}

impl<T> Pool<T> {
    pub fn take(&mut self, chat: &str, now: Instant, fits: impl Fn(&T) -> bool) -> Option<T> {
        self.sweep(now);
        let at = self
            .held
            .iter()
            .rposition(|held| held.chat == chat && fits(&held.value))?;
        Some(self.held.remove(at).value)
    }

    pub fn put(&mut self, chat: &str, now: Instant, value: T) {
        self.sweep(now);
        self.held.push(Held {
            chat: chat.to_owned(),
            since: now,
            value,
        });
        let over = self.held.len().saturating_sub(MOST);
        self.held.drain(..over);
    }

    pub fn sweep(&mut self, now: Instant) {
        self.held
            .retain(|held| now.saturating_duration_since(held.since) < IDLE);
    }

    pub fn keep_only(&mut self, chat: &str, fits: impl Fn(&T) -> bool) {
        self.held
            .retain(|held| held.chat != chat || fits(&held.value));
    }

    pub fn close(&mut self, chat: &str) {
        self.keep_only(chat, |_| false);
    }

    pub fn clear(&mut self) {
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(pool: &mut Pool<u64>, chat: &str, now: Instant) -> Vec<u64> {
        std::iter::from_fn(|| pool.take(chat, now, |_| true)).collect()
    }

    #[test]
    fn each_chat_takes_back_the_one_that_fits() {
        let (mut pool, now) = (Pool::default(), Instant::now());
        pool.put("q7xk2mvp", now, 1);
        pool.put("q7xk2mvp", now, 2);
        pool.put("zr4n8wdc", now, 3);
        assert_eq!(pool.take("q7xk2mvp", now, |one| *one == 1), Some(1));
        assert_eq!(pool.take("q7xk2mvp", now, |one| *one == 3), None);
        assert_eq!(all(&mut pool, "q7xk2mvp", now), [2]);
        assert_eq!(all(&mut pool, "zr4n8wdc", now), [3]);
    }

    #[test]
    fn the_oldest_leaves_when_there_are_too_many() {
        let (mut pool, now) = (Pool::default(), Instant::now());
        for one in 0..=MOST as u64 {
            pool.put("q7xk2mvp", now, one);
        }
        assert_eq!(all(&mut pool, "q7xk2mvp", now), [4, 3, 2, 1]);
    }

    #[test]
    fn one_left_idle_for_an_hour_is_dropped() {
        let (mut pool, now) = (Pool::default(), Instant::now());
        pool.put("q7xk2mvp", now, 1);
        let before = now + IDLE - Duration::from_secs(1);
        assert_eq!(pool.take("q7xk2mvp", before, |_| true), Some(1));
        pool.put("q7xk2mvp", now, 1);
        assert_eq!(pool.take("q7xk2mvp", now + IDLE, |_| true), None);
    }

    #[test]
    fn closing_a_chat_leaves_the_others() {
        let (mut pool, now) = (Pool::default(), Instant::now());
        pool.put("q7xk2mvp", now, 1);
        pool.put("zr4n8wdc", now, 2);
        pool.close("q7xk2mvp");
        assert_eq!(all(&mut pool, "q7xk2mvp", now), [0; 0]);
        assert_eq!(all(&mut pool, "zr4n8wdc", now), [2]);
    }
}
