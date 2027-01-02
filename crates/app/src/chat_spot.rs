use std::time::Duration;

use gpui_kit::{Pixels, Task};
use serde_json::{json, Value};

pub const REST: Duration = Duration::from_millis(800);
pub const NEAR_BOTTOM: f32 = 4.;
pub const SETTLED_FRAMES: u32 = 6;
pub const LONGEST_RESTORE: u32 = 240;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    Bottom,
    Row { row: usize, below: f32, top: f32 },
}

pub fn key(chat: &str) -> String {
    format!("ai.scroll.{chat}")
}

impl Spot {
    pub fn read(text: Option<&str>) -> Spot {
        let Some(value) = text.and_then(|t| serde_json::from_str::<Value>(t).ok()) else {
            return Spot::Bottom;
        };
        match (
            value["row"].as_u64(),
            value["below"].as_f64(),
            value["top"].as_f64(),
        ) {
            (Some(row), Some(below), Some(top)) => Spot::Row {
                row: row as usize,
                below: below as f32,
                top: top as f32,
            },
            _ => Spot::Bottom,
        }
    }

    pub fn json(&self) -> String {
        match self {
            Spot::Bottom => json!({"bottom": true}),
            Spot::Row { row, below, top } => json!({"row": row, "below": below, "top": top}),
        }
        .to_string()
    }
}

pub fn at_bottom(offset: Pixels, max: Pixels) -> bool {
    f32::from(offset + max) <= NEAR_BOTTOM
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Restore {
    pub row: usize,
    pub below: f32,
    set: Option<f32>,
    frames: u32,
    still: u32,
}

impl Restore {
    pub fn new(row: usize, below: f32) -> Self {
        Self {
            row,
            below,
            set: None,
            frames: 0,
            still: 0,
        }
    }

    pub fn clamped(&mut self, now: f32, max: f32) {
        if self
            .set
            .is_some_and(|set| set < -max - 1. && (now + max).abs() <= 1.)
        {
            self.set = Some(now);
        }
    }

    pub fn step(&mut self, now: f32, found: Option<f32>) -> (Option<f32>, bool) {
        if self.set.is_some_and(|set| (now - set).abs() > 1.) {
            return (None, false);
        }
        self.frames += 1;
        let target = found.filter(|y| self.frames > 1 && (y - now).abs() > 0.5);
        match target {
            Some(_) => self.still = 0,
            None => self.still += 1,
        }
        self.set = Some(target.unwrap_or(now));
        let going = self.still < SETTLED_FRAMES && self.frames < LONGEST_RESTORE;
        (target, going)
    }
}

#[derive(Default)]
pub struct Held {
    pub chat: String,
    pub saved: Option<Spot>,
    pub restoring: Option<Restore>,
    pub seen: Option<Pixels>,
    pub moves: u64,
    pub waiting: Option<Task<()>>,
}

impl Held {
    pub fn changed(&self, now: Spot) -> bool {
        match (self.saved.unwrap_or(Spot::Bottom), now) {
            (Spot::Bottom, Spot::Bottom) => false,
            (
                Spot::Row { row, below, .. },
                Spot::Row {
                    row: r, below: b, ..
                },
            ) => row != r || (below - b).abs() >= 1.,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{at_bottom, key, Held, Restore, Spot, SETTLED_FRAMES};
    use gpui_kit::px;

    #[test]
    fn a_spot_reads_back_what_it_wrote() {
        let row = Spot::Row {
            row: 12,
            below: 30.5,
            top: 840.,
        };
        assert_eq!(Spot::read(Some(&row.json())), row);
        assert_eq!(Spot::read(Some(&Spot::Bottom.json())), Spot::Bottom);
        assert_eq!(Spot::read(None), Spot::Bottom);
    }

    #[test]
    fn each_chat_has_its_own_key() {
        assert_eq!(key("q7xk2mvp"), "ai.scroll.q7xk2mvp");
        assert_ne!(key("q7xk2mvp"), key("z9r4w1nb"));
    }

    #[test]
    fn the_bottom_is_within_a_few_pixels() {
        assert!(at_bottom(px(-300.), px(300.)));
        assert!(at_bottom(px(-297.), px(300.)));
        assert!(!at_bottom(px(-200.), px(300.)));
        assert!(at_bottom(px(0.), px(0.)));
    }

    #[test]
    fn nothing_saved_is_the_bottom() {
        let mut held = Held::default();
        assert!(!held.changed(Spot::Bottom));
        let row = Spot::Row {
            row: 3,
            below: 0.,
            top: 120.,
        };
        assert!(held.changed(row));
        held.saved = Some(row);
        assert!(!held.changed(row));
        assert!(!held.changed(Spot::Row {
            row: 3,
            below: 0.4,
            top: 160.,
        }));
        assert!(held.changed(Spot::Row {
            row: 3,
            below: 8.,
            top: 128.,
        }));
        assert!(held.changed(Spot::Bottom));
    }

    #[test]
    fn a_restore_follows_the_rows_until_they_settle() {
        let mut restore = Restore::new(4, 10.);
        assert_eq!(restore.step(-300., Some(-900.)), (None, true));
        assert_eq!(restore.step(-300., Some(-320.)), (Some(-320.), true));
        assert_eq!(restore.step(-320., Some(-348.)), (Some(-348.), true));
        for _ in 1..SETTLED_FRAMES {
            assert_eq!(restore.step(-348., Some(-348.)), (None, true));
        }
        assert_eq!(restore.step(-348., Some(-348.)), (None, false));
    }

    #[test]
    fn a_restore_stops_when_the_chat_is_scrolled() {
        let mut restore = Restore::new(4, 10.);
        assert_eq!(restore.step(-300., None), (None, true));
        assert_eq!(restore.step(-200., Some(-320.)), (None, false));
    }
}
