//! ウィンドウの見張り。アプリの画面を描くスレッドとは別のスレッドで動く。
//!
//! Windows は、ファイルを選ぶ画面や本人確認の画面を開いている間、その持ち主のウィンドウを
//! 押せない状態にする（スクロールだけが届く）。その画面が開かないまま止まると、ウィンドウは
//! 押せないまま残り、× も届かない。そこで次の 2 つを、OS に直接たずねて行う。
//!
//! - 押せない状態のウィンドウに、その上に出ている画面が 1 枚もないまま [`STUCK`] が過ぎたら、押せる状態に戻す
//! - × を押して離したら、ウィンドウが押せない状態でも閉じる。押せる状態で [`RETRY`] たっても
//!   開いたままなら、もう一度閉じる。[`GIVE_UP`] たっても開いたままなら、アプリを終了する
//!
//! もう 1 つ、ウィンドウを動かしている間の描き直しを止める（[`smooth_move`]）。gpui は位置が
//! 変わるたびに画面をすべて作り直すので、中身の多いウィンドウは、動かすと引っ掛かる。
//!
//! macOS と Linux では、OS がウィンドウのボタンと移動を受け取るので、何もしない。

use std::collections::HashMap;
use std::time::{Duration, Instant};

#[cfg(windows)]
mod windows;

/// OS のウィンドウの番号（HWND）。
pub type Hwnd = isize;

/// 上に画面のない押せないウィンドウを、押せる状態に戻すまでの時間。
/// ファイルを選ぶ画面は、初めて開くときに 1 秒ほどかかることがある。
pub const STUCK: Duration = Duration::from_secs(3);
/// × を押したのに開いたままのウィンドウを、もう一度閉じるまでの時間。
pub const RETRY: Duration = Duration::from_millis(700);
/// × を押したのに開いたままのとき、アプリを終了するまでの時間。
pub const GIVE_UP: Duration = Duration::from_secs(5);

/// ウィンドウの中の四角。左上が原点の、画面のピクセル。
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

/// 見張りを始める。何度呼んでも、動くのは 1 つ。
pub fn start() {
    #[cfg(windows)]
    windows::start();
}

/// ウィンドウの × の場所を知らせる。描くたびに呼ぶ。
pub fn close_button(hwnd: Hwnd, rect: Rect) {
    #[cfg(windows)]
    windows::close_button(hwnd, rect);
    #[cfg(not(windows))]
    let _ = (hwnd, rect);
}

/// ウィンドウを動かしている間、位置の知らせを gpui に渡さず、動かし終わったときに 1 度だけ渡す。
/// ウィンドウを作ったスレッドで呼ぶ。同じウィンドウに何度呼んでもよい。
pub fn smooth_move(hwnd: Hwnd) {
    #[cfg(windows)]
    windows::smooth_move(hwnd);
    #[cfg(not(windows))]
    let _ = hwnd;
}

/// ウィンドウを動かしている間の、位置の知らせの扱い。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Moving {
    /// 動かしている、または大きさを変えている間。
    dragging: bool,
    /// 渡さなかった位置の知らせがある。
    held: bool,
}

impl Moving {
    /// 動かし始めた（大きさを変え始めたときも同じ）。
    pub fn begin(&mut self) {
        *self = Moving {
            dragging: true,
            held: false,
        };
    }

    /// 位置が変わった。`true` なら、この知らせは渡さない。
    pub fn moved(&mut self) -> bool {
        self.held |= self.dragging;
        self.dragging
    }

    /// 動かし終わった。`true` なら、今の位置を 1 度知らせる。
    pub fn end(&mut self) -> bool {
        std::mem::take(self).held
    }
}

/// 押せないまま残ったウィンドウを見つける。
#[derive(Default)]
pub struct Stuck {
    since: HashMap<Hwnd, Instant>,
}

impl Stuck {
    /// `blocked` は、押せない状態で、上に画面が 1 枚も出ていないウィンドウ。
    /// その状態が [`STUCK`] 続いたウィンドウを返す。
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

/// 見張りがすること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// ウィンドウに、閉じるよう頼む。
    Close(Hwnd),
    /// アプリを終了する。
    Exit,
}

struct Asked {
    hwnd: Hwnd,
    at: Instant,
    closed: bool,
}

/// × を押して離したことを見て、ウィンドウが閉じるまで追う。
#[derive(Default)]
pub struct Clicks {
    pressed: Option<Hwnd>,
    asked: Vec<Asked>,
}

impl Clicks {
    /// マウスのボタンを押した。`on` は、その場所に × があるウィンドウ。
    pub fn press(&mut self, on: Option<Hwnd>) {
        self.pressed = on;
    }

    /// マウスのボタンを離した。同じウィンドウの × の上で離したら、閉じるまで追う。
    /// `enabled` は、そのウィンドウが押せる状態か。押せない状態のウィンドウには × が届かないので、すぐに閉じる。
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

    /// `open` は、そのウィンドウがまだ開いているか。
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
        // 動かしていないときの位置の変化（最大化、コードからの移動）は、そのまま渡す
        assert!(!moving.moved());
        assert!(!moving.end());
        moving.begin();
        assert!(moving.moved());
        assert!(moving.moved());
        assert!(moving.end());
        assert!(!moving.moved());
        // つまんだだけで動かさなかったら、何も知らせない
        moving.begin();
        assert!(!moving.end());
    }

    use super::*;

    #[test]
    fn blocked_window_is_enabled_again_after_the_wait() {
        let start = Instant::now();
        let mut stuck = Stuck::default();
        assert!(stuck.tick(start, &[1]).is_empty());
        assert!(stuck.tick(start + STUCK / 2, &[1]).is_empty());
        assert_eq!(stuck.tick(start + STUCK, &[1]), vec![1]);
        // 戻したあとは、また最初から数える
        assert!(stuck.tick(start + STUCK, &[1]).is_empty());
    }

    #[test]
    fn window_with_a_dialog_on_it_is_left_alone() {
        let start = Instant::now();
        let mut stuck = Stuck::default();
        assert!(stuck.tick(start, &[1]).is_empty());
        // 画面が出たので、押せない状態は正しい
        assert!(stuck.tick(start + STUCK / 2, &[]).is_empty());
        // 画面を閉じたあとの押せない状態は、そこから数える
        assert!(stuck.tick(start + STUCK, &[1]).is_empty());
        assert_eq!(stuck.tick(start + STUCK * 2, &[1]), vec![1]);
    }

    #[test]
    fn close_on_a_blocked_window_closes_at_once() {
        let now = Instant::now();
        let mut clicks = Clicks::default();
        clicks.press(Some(7));
        assert_eq!(clicks.release(now, Some(7), false), Some(Step::Close(7)));
        // もう頼んだので、頼み直さない
        assert!(clicks.tick(now + RETRY, |_| true).is_empty());
        assert_eq!(clicks.tick(now + GIVE_UP, |_| true), vec![Step::Exit]);
    }

    #[test]
    fn close_on_a_working_window_is_left_to_the_app() {
        let now = Instant::now();
        let mut clicks = Clicks::default();
        clicks.press(Some(7));
        assert_eq!(clicks.release(now, Some(7), true), None);
        // アプリが閉じたら、何もしない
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
        // × の上で押して、外で離した
        clicks.press(Some(7));
        assert_eq!(clicks.release(now, None, false), None);
        // 外で押して、× の上で離した
        clicks.press(None);
        assert_eq!(clicks.release(now, Some(7), false), None);
        // 別のウィンドウの × の上で離した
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
