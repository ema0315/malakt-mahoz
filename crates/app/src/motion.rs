use std::time::{Duration, Instant};

pub const LONGEST_STEP: Duration = Duration::from_millis(34);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    last: Instant,
    elapsed: Duration,
}

impl Shown {
    pub fn start(now: Instant) -> Self {
        Self {
            last: now,
            elapsed: Duration::ZERO,
        }
    }

    pub fn tick(&mut self, now: Instant) {
        let step = now.saturating_duration_since(self.last).min(LONGEST_STEP);
        self.elapsed += step;
        self.last = now;
    }

    pub fn elapsed(&self) -> Duration {
        self.elapsed
    }

    pub fn progress(&self, length: Duration) -> f32 {
        (self.elapsed.as_secs_f32() / length.as_secs_f32()).min(1.)
    }
}

#[cfg(test)]
mod tests {
    use super::{Shown, LONGEST_STEP};
    use std::time::{Duration, Instant};

    const OPEN: Duration = Duration::from_millis(200);

    #[test]
    fn the_first_drawn_frame_is_the_start_of_the_motion() {
        let at = Instant::now();
        let shown = Shown::start(at);
        assert_eq!(shown.elapsed(), Duration::ZERO);
        assert_eq!(shown.progress(OPEN), 0.);
    }

    #[test]
    fn quick_frames_follow_the_clock() {
        let at = Instant::now();
        let mut shown = Shown::start(at);
        for frame in 1..=6 {
            shown.tick(at + Duration::from_millis(16 * frame));
        }
        assert_eq!(shown.elapsed(), Duration::from_millis(96));
        assert!((shown.progress(OPEN) - 0.48).abs() < 1e-6);
    }

    #[test]
    fn a_slow_frame_moves_the_motion_by_one_step_only() {
        let at = Instant::now();
        let mut shown = Shown::start(at);
        shown.tick(at + Duration::from_millis(150));
        assert_eq!(shown.elapsed(), LONGEST_STEP);
        shown.tick(at + Duration::from_millis(300));
        assert_eq!(shown.elapsed(), LONGEST_STEP * 2);
        assert!(shown.progress(OPEN) < 1.);
    }

    #[test]
    fn progress_stops_at_the_end() {
        let at = Instant::now();
        let mut shown = Shown::start(at);
        for frame in 1..=20 {
            shown.tick(at + Duration::from_millis(16 * frame));
        }
        assert_eq!(shown.progress(OPEN), 1.);
    }
}
