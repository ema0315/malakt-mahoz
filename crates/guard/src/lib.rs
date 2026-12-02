use std::collections::HashMap;
use std::time::{Duration, Instant};

#[cfg(windows)]
mod windows;

pub type Hwnd = isize;

pub const STUCK: Duration = Duration::from_secs(3);
pub const RETRY: Duration = Duration::from_millis(700);
pub const GIVE_UP: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.left <= x && x < self.right && self.top <= y && y < self.bottom
    }

    pub fn moved(&self, dx: i32, dy: i32) -> Rect {
        Rect {
            left: self.left + dx,
            top: self.top + dy,
            right: self.right + dx,
            bottom: self.bottom + dy,
        }
    }
}

pub fn start() {
    #[cfg(windows)]
    windows::start();
}

pub fn close_button(hwnd: Hwnd, rect: Rect) {
    #[cfg(windows)]
    windows::close_button(hwnd, rect);
    #[cfg(not(windows))]
    let _ = (hwnd, rect);
}

pub fn smooth_move(hwnd: Hwnd) {
    #[cfg(windows)]
    windows::smooth_move(hwnd);
    #[cfg(not(windows))]
    let _ = hwnd;
}

pub const CAPTION: isize = 0x00C0_0000;

pub fn captioned(style: isize) -> Option<isize> {
    (style & CAPTION != CAPTION).then_some(style | CAPTION)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Moving {
    dragging: bool,
    held: bool,
}

impl Moving {
    pub fn begin(&mut self) {
        *self = Moving {
            dragging: true,
            held: false,
        };
    }

    pub fn moved(&mut self) -> bool {
        self.held |= self.dragging;
        self.dragging
    }

    pub fn end(&mut self) -> bool {
        std::mem::take(self).held
    }
}

#[derive(Default)]
pub struct Stuck {
    since: HashMap<Hwnd, Instant>,
}

impl Stuck {
    pub fn tick(&mut self, now: Instant, blocked: &[Hwnd]) -> Vec<Hwnd> {
        self.since.retain(|hwnd, _| blocked.contains(hwnd));
        let mut stuck = Vec::new();
        for hwnd in blocked {
            let since = *self.since.entry(*hwnd).or_insert(now);
            if now.duration_since(since) >= STUCK {
                stuck.push(*hwnd);
            }
        }
        for hwnd in &stuck {
            self.since.remove(hwnd);
        }
        stuck
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Close(Hwnd),
    Exit,
}

struct Asked {
    hwnd: Hwnd,
    at: Instant,
    closed: bool,
}

#[derive(Default)]
pub struct Clicks {
    pressed: Option<Hwnd>,
    asked: Vec<Asked>,
}

impl Clicks {
    pub fn press(&mut self, on: Option<Hwnd>) {
        self.pressed = on;
    }

    pub fn release(&mut self, now: Instant, on: Option<Hwnd>, enabled: bool) -> Option<Step> {
        let pressed = self.pressed.take()?;
        if on != Some(pressed) {
            return None;
        }
        self.asked.retain(|a| a.hwnd != pressed);
        self.asked.push(Asked {
            hwnd: pressed,
            at: now,
            closed: !enabled,
        });
        (!enabled).then_some(Step::Close(pressed))
    }

    pub fn tick(&mut self, now: Instant, open: impl Fn(Hwnd) -> bool) -> Vec<Step> {
        self.asked.retain(|a| open(a.hwnd));
        let mut steps = Vec::new();
        for asked in &mut self.asked {
            let waited = now.duration_since(asked.at);
            if waited >= GIVE_UP {
                steps.push(Step::Exit);
            } else if !asked.closed && waited >= RETRY {
                asked.closed = true;
                steps.push(Step::Close(asked.hwnd));
            }
        }
        steps
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn moves_are_held_while_dragging_and_told_once_at_the_end() {
        let mut moving = super::Moving::default();
        assert!(!moving.moved());
        assert!(!moving.end());
        moving.begin();
        assert!(moving.moved());
        assert!(moving.moved());
        assert!(moving.end());
        assert!(!moving.moved());
        moving.begin();
        assert!(!moving.end());
    }

    use super::*;

    #[test]
    fn window_without_a_caption_gets_one_so_the_system_can_move_it_while_it_hangs() {
        let borderless = 0x0008_0000 | 0x0004_0000;
        assert_eq!(captioned(borderless), Some(borderless | CAPTION));
        assert_eq!(captioned(borderless | CAPTION), None);
    }

    #[test]
    fn blocked_window_is_enabled_again_after_the_wait() {
        let start = Instant::now();
        let mut stuck = Stuck::default();
        assert!(stuck.tick(start, &[1]).is_empty());
        assert!(stuck.tick(start + STUCK / 2, &[1]).is_empty());
        assert_eq!(stuck.tick(start + STUCK, &[1]), vec![1]);
        assert!(stuck.tick(start + STUCK, &[1]).is_empty());
    }

    #[test]
    fn window_with_a_dialog_on_it_is_left_alone() {
        let start = Instant::now();
        let mut stuck = Stuck::default();
        assert!(stuck.tick(start, &[1]).is_empty());
        assert!(stuck.tick(start + STUCK / 2, &[]).is_empty());
        assert!(stuck.tick(start + STUCK, &[1]).is_empty());
        assert_eq!(stuck.tick(start + STUCK * 2, &[1]), vec![1]);
    }

    #[test]
    fn close_on_a_blocked_window_closes_at_once() {
        let now = Instant::now();
        let mut clicks = Clicks::default();
        clicks.press(Some(7));
        assert_eq!(clicks.release(now, Some(7), false), Some(Step::Close(7)));
        assert!(clicks.tick(now + RETRY, |_| true).is_empty());
        assert_eq!(clicks.tick(now + GIVE_UP, |_| true), vec![Step::Exit]);
    }

    #[test]
    fn close_on_a_working_window_is_left_to_the_app() {
        let now = Instant::now();
        let mut clicks = Clicks::default();
        clicks.press(Some(7));
        assert_eq!(clicks.release(now, Some(7), true), None);
        assert!(clicks.tick(now + RETRY, |_| false).is_empty());
        assert!(clicks.tick(now + GIVE_UP, |_| true).is_empty());
    }

    #[test]
    fn close_that_did_not_close_is_asked_again_then_the_app_exits() {
        let now = Instant::now();
        let mut clicks = Clicks::default();
        clicks.press(Some(7));
        assert_eq!(clicks.release(now, Some(7), true), None);
        assert!(clicks.tick(now + RETRY / 2, |_| true).is_empty());
        assert_eq!(clicks.tick(now + RETRY, |_| true), vec![Step::Close(7)]);
        assert!(clicks.tick(now + RETRY * 2, |_| true).is_empty());
        assert_eq!(clicks.tick(now + GIVE_UP, |_| true), vec![Step::Exit]);
    }

    #[test]
    fn press_and_release_in_different_places_is_not_a_close() {
        let now = Instant::now();
        let mut clicks = Clicks::default();
        clicks.press(Some(7));
        assert_eq!(clicks.release(now, None, false), None);
        clicks.press(None);
        assert_eq!(clicks.release(now, Some(7), false), None);
        clicks.press(Some(7));
        assert_eq!(clicks.release(now, Some(8), false), None);
        assert!(clicks.tick(now + GIVE_UP, |_| true).is_empty());
    }

    #[test]
    fn rect_contains_its_left_top_edge_only() {
        let rect = Rect {
            left: 10,
            top: 0,
            right: 20,
            bottom: 8,
        };
        assert!(rect.contains(10, 0));
        assert!(!rect.contains(20, 0));
        assert!(!rect.contains(10, 8));
        assert!(rect.moved(5, 5).contains(24, 12));
    }
}
