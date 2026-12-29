use std::time::{Duration, Instant};

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable, Size};
use gpui_kit::*;

use crate::ai_view::appear;
use crate::remote::feed::Signal;
use crate::render::app_icon;

const TURN: Duration = Duration::from_millis(800);
const CHECK: Duration = Duration::from_secs(3);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Mark {
    #[default]
    Rest,
    Turning {
        since: Instant,
    },
    Settling {
        since: Instant,
        until: Instant,
    },
    Checked {
        until: Instant,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Face {
    Arrows,
    Turning,
    Check,
    Off,
}

fn turns_end(since: Instant, now: Instant) -> Instant {
    let turns = (now - since).as_nanos().div_ceil(TURN.as_nanos()).max(1);
    since + TURN * turns as u32
}

impl Mark {
    fn step(self, signal: Signal, failed: bool, still: bool, now: Instant) -> Self {
        if signal == Signal::Updating {
            return match self {
                Mark::Turning { since } | Mark::Settling { since, .. } => Mark::Turning { since },
                _ => Mark::Turning { since: now },
            };
        }
        if failed || signal == Signal::Offline {
            return Mark::Rest;
        }
        let checked = Mark::Checked { until: now + CHECK };
        match self {
            Mark::Turning { .. } if still => checked,
            Mark::Turning { since } => Mark::Settling {
                since,
                until: turns_end(since, now),
            },
            Mark::Settling { until, .. } if now >= until => checked,
            Mark::Checked { until } if now >= until => Mark::Rest,
            other => other,
        }
    }

    fn face(self, signal: Signal) -> Face {
        match self {
            Mark::Turning { .. } | Mark::Settling { .. } => Face::Turning,
            Mark::Checked { .. } => Face::Check,
            Mark::Rest if signal == Signal::Offline => Face::Off,
            Mark::Rest if signal == Signal::Synced => Face::Check,
            Mark::Rest => Face::Arrows,
        }
    }

    fn wake(self, now: Instant) -> Option<Duration> {
        match self {
            Mark::Settling { until, .. } | Mark::Checked { until } => {
                Some(until.saturating_duration_since(now))
            }
            Mark::Rest | Mark::Turning { .. } => None,
        }
    }
}

#[derive(Default)]
struct Held {
    mark: Mark,
    wake: Option<Task<()>>,
}

#[derive(IntoElement)]
pub(crate) struct SyncMark {
    id: ElementId,
    signal: Signal,
    failed: bool,
    size: Size,
    color: Option<Hsla>,
}

impl SyncMark {
    pub(crate) fn new(id: impl Into<ElementId>, signal: Signal) -> Self {
        SyncMark {
            id: id.into(),
            signal,
            failed: false,
            size: Size::Small,
            color: None,
        }
    }

    pub(crate) fn failed(mut self, failed: bool) -> Self {
        self.failed = failed;
        self
    }

    pub(crate) fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    pub(crate) fn color(mut self, color: Option<Hsla>) -> Self {
        self.color = color;
        self
    }

    pub(crate) fn over(self, button: impl IntoElement) -> Div {
        div().relative().flex_none().child(button).child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(self),
        )
    }
}

impl RenderOnce for SyncMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let held = window.use_keyed_state(self.id, cx, |_, _| Held::default());
        let now = cx.background_executor().now();
        let still = cx.reduce_motion();
        let face = held.update(cx, |held, cx| {
            held.mark = held.mark.step(self.signal, self.failed, still, now);
            held.wake = held.mark.wake(now).map(|wait| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
            });
            held.mark.face(self.signal)
        });
        let size = self.size;
        let color = self.color;
        let icon = |name: &str| {
            let icon: Icon = app_icon(name).with_size(size);
            match color {
                Some(color) => icon.text_color(color),
                None => icon,
            }
        };
        let (name, shown) = match face {
            Face::Arrows => ("sync-face-arrows", icon("refresh-cw").into_any_element()),
            Face::Off => ("sync-face-off", icon("refresh-cw-off").into_any_element()),
            Face::Turning => {
                let spinner = Spinner::new().icon(app_icon("refresh-cw")).with_size(size);
                let spinner = match color {
                    Some(color) => spinner.color(color).into_any_element(),
                    None => spinner.into_any_element(),
                };
                ("sync-face-turning", spinner)
            }
            Face::Check => (
                "sync-face-check",
                icon("check")
                    .with_animation("sync-check", appear(), |icon, t| {
                        let scale = 0.6 + 0.4 * t;
                        icon.transform(Transformation::scale(gpui_kit::size(scale, scale)))
                            .opacity(t)
                    })
                    .into_any_element(),
            ),
        };
        div()
            .id(name)
            .flex()
            .flex_none()
            .child(shown)
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::{Face, Mark, CHECK, TURN};
    use crate::remote::feed::Signal;
    use std::time::{Duration, Instant};

    const MS: Duration = Duration::from_millis(1);

    fn finished_after(run: Duration) -> (Mark, Instant) {
        let at = Instant::now();
        let mark = Mark::Rest.step(Signal::Updating, false, false, at);
        (mark.step(Signal::Online, false, false, at + run), at)
    }

    #[test]
    fn a_finished_sync_ends_its_turn_before_the_check() {
        let (mark, at) = finished_after(TURN + MS);
        assert_eq!(mark.face(Signal::Online), Face::Turning);
        let before = mark.step(Signal::Online, false, false, at + TURN * 2 - MS);
        assert_eq!(before.face(Signal::Online), Face::Turning);
        let after = before.step(Signal::Online, false, false, at + TURN * 2);
        assert_eq!(after.face(Signal::Online), Face::Check);
    }

    #[test]
    fn a_sync_that_takes_no_time_still_turns_once() {
        let (mark, at) = finished_after(Duration::ZERO);
        assert_eq!(mark.wake(at), Some(TURN));
    }

    #[test]
    fn the_check_stays_for_three_seconds() {
        let (mark, at) = finished_after(TURN);
        let mark = mark.step(Signal::Online, false, false, at + TURN);
        let until = at + TURN + CHECK;
        let before = mark.step(Signal::Online, false, false, until - MS);
        assert_eq!(before.face(Signal::Online), Face::Check);
        let after = before.step(Signal::Online, false, false, until);
        assert_eq!(after.face(Signal::Online), Face::Arrows);
    }

    #[test]
    fn a_failed_or_offline_sync_gets_no_check() {
        let at = Instant::now();
        let turning = Mark::Rest.step(Signal::Updating, false, false, at);
        let failed = turning.step(Signal::Online, true, false, at + MS);
        assert_eq!(failed.face(Signal::Online), Face::Arrows);
        let offline = turning.step(Signal::Offline, false, false, at + MS);
        assert_eq!(offline.face(Signal::Offline), Face::Off);
    }

    #[test]
    fn reduced_motion_shows_the_check_at_once() {
        let at = Instant::now();
        let turning = Mark::Rest.step(Signal::Updating, false, true, at);
        let done = turning.step(Signal::Online, false, true, at + MS);
        assert_eq!(done.face(Signal::Online), Face::Check);
    }

    #[test]
    fn nothing_wakes_the_window_at_rest() {
        let at = Instant::now();
        let rest = Mark::Rest.step(Signal::Online, false, false, at);
        assert_eq!(rest.wake(at), None);
    }
}
