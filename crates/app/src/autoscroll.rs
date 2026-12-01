//! ホイールクリック（中クリック）の自動スクロール。
//!
//! スクロールできる所でホイールを押すと、押した所に印が出て、マウスを動かした向きと距離に合わせて
//! 続けてスクロールする（Windows のブラウザと同じ）。もう一度クリックするか、Esc か、ホイールを回すと終わる。
//! ホイールを押したまま動かしたときは、離すと終わる。
//!
//! - どのウィンドウも、根元に [`layer`] を 1 つ置く（`db::input_watcher` と同じ所）。
//! - スクロールは、押した所にホイールのスクロール（`ScrollEvent`）を毎コマ送って動かす。ホイールで動く所
//!   （一覧、詳細、チャット、設定、メニュー、ターミナルのさかのぼり）は、どこも同じように動く。
//!   置き場所ごとの作り分けはしない。
//! - リンクやタブのホイールクリック（開く・閉じる）は、離したときに受け止める（`stop_propagation`）。
//!   だれも受け止めなかったときだけ始める。ホイールを押したまま動かして始めたときは、離したことを
//!   リンクやタブに渡さない（開いたり閉じたりしない）。
//! - 動いている間だけ次のコマを頼む。止まる範囲（印の近く）にマウスがある間は、何も描き直さない。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

/// 印の近くの、動かない範囲（印の中心からの距離）。
const DEAD_ZONE: f32 = 12. * crate::UI_SCALE;

/// 押したまま、これより動かしたら「押している間だけ」のスクロールにする。
const DRAG: f32 = 6. * crate::UI_SCALE;

/// 1 コマで進める時間の上限。コマが遅れても、一度に大きく飛ばない。
const MAX_STEP: Duration = Duration::from_millis(50);

/// 最初のコマで進める時間（60 コマ/秒の 1 コマ）。
const FIRST_STEP: f32 = 1. / 60.;

/// 印から縦に `offset` だけ離れたときの速さ（ピクセル/秒）。下が正で、下へスクロールする。
/// 動かない範囲を出た所から、離れるほど速くなる。
pub fn speed(offset: f32) -> f32 {
    let beyond = offset.abs() - DEAD_ZONE;
    if beyond <= 0. {
        return 0.;
    }
    offset.signum() * (beyond * 6. + beyond * beyond * 0.05)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    /// ホイールを押した。離すか動かすまでは始めない（リンクやタブが受け止めるかもしれない）。
    Pressed(Point<Pixels>),
    /// ホイールを押したまま動かしている。離すと終わる。
    Held(Point<Pixels>),
    /// ホイールをクリックした。次のクリックか Esc で終わる。
    Toggled(Point<Pixels>),
}

impl Phase {
    /// 動いている間の、印の場所。
    fn anchor(self) -> Option<Point<Pixels>> {
        match self {
            Phase::Held(at) | Phase::Toggled(at) => Some(at),
            Phase::Idle | Phase::Pressed(_) => None,
        }
    }
}

/// ウィンドウ 1 つの自動スクロール。
#[derive(Default)]
pub struct AutoScroll {
    phase: Phase,
    /// 今のマウスの場所。
    cursor: Point<Pixels>,
    /// ホイールを離したのを、まだだれも受け止めていない。
    releasing: bool,
    /// 自動スクロールを終わらせたクリックの、離す方も受け止める。
    swallow_up: Option<MouseButton>,
    /// 自分で送っているスクロールの途中。ホイールを回したのと見分ける。
    injecting: bool,
    /// 次のコマを頼んでいる。
    ticking: bool,
    /// 前のコマの時刻。
    last: Option<Instant>,
    /// 今の向き（-1 は上、0 は止まる、1 は下）。印とマウスカーソルの形に使う。
    dir: i8,
}

impl AutoScroll {
    fn active(&self) -> bool {
        self.phase.anchor().is_some()
    }

    fn velocity(&self) -> f32 {
        match self.phase.anchor() {
            Some(at) => speed(f32::from(self.cursor.y - at.y)),
            None => 0.,
        }
    }

    fn direction(&self) -> i8 {
        let v = self.velocity();
        if v > 0. {
            1
        } else if v < 0. {
            -1
        } else {
            0
        }
    }
}

/// ウィンドウの根元に置く、自動スクロールの見張りと印。ウィンドウの根元の view の子の、
/// なるべく前に置く（ほかの部品が受け止めたホイールクリックを、後から見分けるため）。
pub fn layer(window: &mut Window, cx: &mut App) -> impl IntoElement {
    let state = window.use_keyed_state("autoscroll", cx, |_, _| AutoScroll::default());
    register(&state, window, cx);
    let (anchor, dir) = {
        let s = state.read(cx);
        (s.phase.anchor(), s.dir)
    };
    div()
        .absolute()
        .inset_0()
        .debug_selector(|| "autoscroll".into())
        .child(
            canvas(|_, _, _| (), {
                let state = state.clone();
                move |_, _, window, cx| listen(&state, window, cx)
            })
            .size_full(),
        )
        .children(anchor.map(|at| {
            let half = mark_size(window) / 2.;
            deferred(
                anchored()
                    .position(at - point(half, half))
                    .snap_to_window()
                    .child(mark(dir, window, cx)),
            )
            .with_priority(10)
        }))
}

fn mark_size(window: &Window) -> Pixels {
    window.rem_size() * 1.75
}

/// 押した所に出す印。上と下の矢印のうち、今スクロールしている向きを濃くする。
fn mark(dir: i8, window: &Window, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let arrow = |name: &str, on: bool| {
        svg()
            .path(crate::state::icon_path(name))
            .size_3()
            .text_color(if on {
                theme.foreground
            } else {
                theme.muted_foreground
            })
    };
    div()
        .debug_selector(|| "autoscroll-mark".into())
        .size(mark_size(window))
        .rounded_full()
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .shadow_md()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(arrow("chevron-up", dir < 0))
        .child(div().size_1().rounded_full().bg(theme.muted_foreground))
        .child(arrow("chevron-down", dir > 0))
}

fn cursor_style(dir: i8) -> CursorStyle {
    match dir {
        d if d < 0 => CursorStyle::ResizeUp,
        d if d > 0 => CursorStyle::ResizeDown,
        _ => CursorStyle::ResizeUpDown,
    }
}

fn listen(state: &Entity<AutoScroll>, window: &mut Window, cx: &mut App) {
    let s = state.read(cx);
    if s.active() {
        window.set_window_cursor_style(cursor_style(s.dir));
        // ほかのウィンドウに移ったら終わる
        if !window.is_window_active() {
            let state = state.clone();
            window.defer(cx, move |window, cx| end(&state, window, cx));
        }
    }
    window.on_mouse_event({
        let state = state.clone();
        move |event: &MouseDownEvent, phase, window, cx| {
            mouse_down(&state, event, phase, window, cx)
        }
    });
    window.on_mouse_event({
        let state = state.clone();
        move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                mouse_move(&state, event, window, cx)
            }
        }
    });
    window.on_mouse_event({
        let state = state.clone();
        move |event: &MouseUpEvent, phase, window, cx| mouse_up(&state, event, phase, window, cx)
    });
    window.on_mouse_event({
        let state = state.clone();
        move |_: &ScrollEvent, phase, window, cx| {
            // ホイールを回したら終わる（回した分は、そのままスクロールする）
            let s = state.read(cx);
            if phase == DispatchPhase::Capture && s.active() && !s.injecting {
                end(&state, window, cx);
            }
        }
    });
}

/// ウィンドウごとの自動スクロール。キーは、どの部品にフォーカスがあっても届く所（[`init`]）で見る。
#[derive(Default)]
struct Windows(HashMap<WindowId, WeakEntity<AutoScroll>>);

impl Global for Windows {}

/// キーで終わらせる見張りを始める。起動時に 1 回呼ぶ。
pub fn init(cx: &mut App) {
    cx.set_global(Windows::default());
    cx.intercept_keystrokes(|event, window, cx| {
        let id = window.window_handle().window_id();
        let Some(state) = cx
            .try_global::<Windows>()
            .and_then(|all| all.0.get(&id))
            .and_then(WeakEntity::upgrade)
        else {
            return;
        };
        if state.read(cx).active() {
            end(&state, window, cx);
            // Esc は終わらせるだけ。ほかのキーは、終わらせてからそのまま渡す
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
            }
        }
    })
    .detach();
}

/// このウィンドウの自動スクロールを、キーの見張りに教える。
fn register(state: &Entity<AutoScroll>, window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let known = cx
        .try_global::<Windows>()
        .and_then(|all| all.0.get(&id))
        .is_some_and(|weak| weak.entity_id() == state.entity_id());
    if !known && cx.has_global::<Windows>() {
        let all = &mut cx.global_mut::<Windows>().0;
        // 閉じたウィンドウの分は捨てる
        all.retain(|_, weak| weak.upgrade().is_some());
        all.insert(id, state.downgrade());
    }
}

fn mouse_down(
    state: &Entity<AutoScroll>,
    event: &MouseDownEvent,
    phase: DispatchPhase,
    window: &mut Window,
    cx: &mut App,
) {
    let now = state.read(cx).phase;
    match phase {
        DispatchPhase::Capture => match now {
            // 動いている間のクリックは、終わらせるだけ。下の部品には渡さない
            Phase::Held(_) | Phase::Toggled(_) => {
                end(state, window, cx);
                state.update(cx, |s, _| s.swallow_up = Some(event.button));
                window.prevent_default();
                cx.stop_propagation();
            }
            Phase::Pressed(_) if event.button != MouseButton::Middle => {
                state.update(cx, |s, _| s.phase = Phase::Idle);
            }
            _ => {}
        },
        // だれも受け止めなかったホイールの押し下げ
        DispatchPhase::Bubble => {
            if event.button == MouseButton::Middle && now == Phase::Idle {
                state.update(cx, |s, _| {
                    s.phase = Phase::Pressed(event.position);
                    s.cursor = event.position;
                    s.releasing = false;
                });
            }
        }
    }
}

fn mouse_move(
    state: &Entity<AutoScroll>,
    event: &MouseMoveEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let held = event.pressed_button == Some(MouseButton::Middle);
    let (start, redraw) = state.update(cx, |s, _| {
        s.cursor = event.position;
        match s.phase {
            Phase::Pressed(_) if !held => {
                // ウィンドウの外で離した
                s.phase = Phase::Idle;
                (false, false)
            }
            Phase::Pressed(at) => {
                if (event.position - at).magnitude() > f64::from(DRAG) {
                    s.phase = Phase::Held(at);
                    s.dir = s.direction();
                    (true, true)
                } else {
                    (false, false)
                }
            }
            Phase::Held(_) | Phase::Toggled(_) => {
                let dir = s.direction();
                let turned = dir != s.dir;
                s.dir = dir;
                (dir != 0, turned)
            }
            Phase::Idle => (false, false),
        }
    });
    // 押したまま動かしていたのに、ボタンを離していた（ウィンドウの外で離した）
    if matches!(state.read(cx).phase, Phase::Held(_)) && !held {
        end(state, window, cx);
        return;
    }
    if redraw {
        window.refresh();
    }
    if start {
        run(state, window, cx);
    }
}

fn mouse_up(
    state: &Entity<AutoScroll>,
    event: &MouseUpEvent,
    phase: DispatchPhase,
    window: &mut Window,
    cx: &mut App,
) {
    match phase {
        DispatchPhase::Capture => {
            let s = state.read(cx);
            if s.swallow_up == Some(event.button) {
                state.update(cx, |s, _| s.swallow_up = None);
                cx.stop_propagation();
                return;
            }
            match s.phase {
                // 押したまま動かして始めたときは、離すと終わる。リンクやタブには渡さない
                Phase::Held(_) if event.button == MouseButton::Middle => {
                    end(state, window, cx);
                    cx.stop_propagation();
                }
                Phase::Pressed(_) if event.button == MouseButton::Middle => {
                    state.update(cx, |s, _| s.releasing = true);
                    // リンクやタブが受け止めたら、根元まで届かない。届かなかったら始めない
                    let state = state.clone();
                    window.defer(cx, move |_, cx| {
                        state.update(cx, |s, _| {
                            if std::mem::take(&mut s.releasing) {
                                s.phase = Phase::Idle;
                            }
                        })
                    });
                }
                _ => {}
            }
        }
        DispatchPhase::Bubble => {
            let started = state.update(cx, |s, _| match s.phase {
                Phase::Pressed(at) if s.releasing && event.button == MouseButton::Middle => {
                    s.releasing = false;
                    s.phase = Phase::Toggled(at);
                    s.cursor = event.position;
                    s.dir = s.direction();
                    true
                }
                _ => false,
            });
            if started {
                window.refresh();
                if state.read(cx).dir != 0 {
                    run(state, window, cx);
                }
            }
        }
    }
}

/// 自動スクロールを終わらせる。
fn end(state: &Entity<AutoScroll>, window: &mut Window, cx: &mut App) {
    let was = state.update(cx, |s, _| {
        let was = s.active();
        s.phase = Phase::Idle;
        s.dir = 0;
        s.last = None;
        s.releasing = false;
        was
    });
    if was {
        window.refresh();
    }
}

/// 次のコマから動かし始める。もう動いていれば何もしない。
fn run(state: &Entity<AutoScroll>, window: &mut Window, cx: &mut App) {
    let begin = state.update(cx, |s, _| {
        let begin = !s.ticking;
        if begin {
            s.ticking = true;
            s.last = None;
        }
        begin
    });
    if begin {
        let state = state.clone();
        window.on_next_frame(move |window, cx| tick(&state, window, cx));
    }
}

/// 1 コマ分スクロールする。止まる範囲に入ったか、終わったら、次のコマを頼まない。
fn tick(state: &Entity<AutoScroll>, window: &mut Window, cx: &mut App) {
    let now = cx.background_executor().now();
    let s = state.read(cx);
    let (Some(anchor), velocity, cursor, last, held) = (
        s.phase.anchor(),
        s.velocity(),
        s.cursor,
        s.last,
        matches!(s.phase, Phase::Held(_)),
    ) else {
        state.update(cx, |s, _| s.ticking = false);
        return;
    };
    if !window.is_window_active() {
        state.update(cx, |s, _| s.ticking = false);
        end(state, window, cx);
        return;
    }
    if velocity == 0. {
        state.update(cx, |s, _| {
            s.ticking = false;
            s.last = None;
        });
        return;
    }
    let step = last
        .map(|last| {
            now.saturating_duration_since(last)
                .min(MAX_STEP)
                .as_secs_f32()
        })
        .unwrap_or(FIRST_STEP);
    state.update(cx, |s, _| {
        s.last = Some(now);
        s.injecting = true;
    });
    // キーを押していても、ただのスクロールとして送る（Ctrl+ホイールの拡大などにしない）
    let modifiers = Modifiers::default();
    // ホイールで上へ回すと正の値。下へスクロールするときは負の値を送る
    window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent {
            position: anchor,
            delta: ScrollDelta::Pixels(point(px(0.), px(-velocity * step))),
            modifiers,
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        }),
        cx,
    );
    // スクロールを送るとウィンドウはマウスが印の所にあると思うので、今の場所に戻す
    // （ホバーの色が、印の下と今の場所の間で行き来しないように）
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: cursor,
            pressed_button: held.then_some(MouseButton::Middle),
            modifiers: window.modifiers(),
        }),
        cx,
    );
    state.update(cx, |s, _| s.injecting = false);
    let state = state.clone();
    window.on_next_frame(move |window, cx| tick(&state, window, cx));
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui_kit::{
        div, point, px, Context, Entity, InteractiveElement, IntoElement, Modifiers, MouseButton,
        MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render,
        ScrollDelta, ScrollEvent, ScrollHandle, StatefulInteractiveElement, Styled, TestAppContext,
        VisualTestContext, Window,
    };

    use super::{layer, speed, DEAD_ZONE};

    /// スクロールする一覧と、ホイールクリックで閉じるタブ（受け止める）と、ホイールクリックに
    /// 何もしない行を置いた画面。
    struct Screen {
        handle: ScrollHandle,
        closed: Rc<Cell<usize>>,
        /// 画像のプレビューのように、ホイールで拡大する所に届いたスクロール。
        zoomed: Rc<Cell<usize>>,
    }

    impl Render for Screen {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let closed = self.closed.clone();
            let zoomed = self.zoomed.clone();
            div()
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .child(layer(window, cx))
                .child(div().id("tab").h(px(20.)).w_full().flex_none().on_mouse_up(
                    MouseButton::Middle,
                    move |_, _, cx| {
                        cx.stop_propagation();
                        closed.set(closed.get() + 1);
                    },
                ))
                .child(
                    div()
                        .id("picture")
                        .h(px(40.))
                        .w_full()
                        .flex_none()
                        .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                        .on_scroll(move |_, _, _| zoomed.set(zoomed.get() + 1)),
                )
                .child(
                    div()
                        .id("list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.handle)
                        .children((0..200).map(|ix| div().h(px(20.)).child(format!("row {ix}")))),
                )
        }
    }

    const TAB: Point<Pixels> = point(px(50.), px(10.));
    const PICTURE: Point<Pixels> = point(px(50.), px(40.));
    const LIST: Point<Pixels> = point(px(50.), px(150.));

    fn open(cx: &mut TestAppContext) -> (Entity<Screen>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            super::init(cx);
        });
        let (view, cx) = cx.add_window_view(|_, _| Screen {
            handle: ScrollHandle::new(),
            closed: Rc::new(Cell::new(0)),
            zoomed: Rc::new(Cell::new(0)),
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (view, cx)
    }

    fn down(cx: &mut VisualTestContext, at: Point<Pixels>, button: MouseButton) {
        cx.simulate_event(MouseDownEvent {
            button,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
    }

    fn up(cx: &mut VisualTestContext, at: Point<Pixels>, button: MouseButton) {
        cx.simulate_event(MouseUpEvent {
            button,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
        });
    }

    fn move_to(cx: &mut VisualTestContext, at: Point<Pixels>, pressed: Option<MouseButton>) {
        cx.simulate_event(MouseMoveEvent {
            position: at,
            pressed_button: pressed,
            modifiers: Modifiers::default(),
        });
    }

    /// 次のコマを `count` 回描く。1 コマは 16ms。
    fn frames(cx: &mut VisualTestContext, count: usize) -> usize {
        let mut ran = 0;
        for _ in 0..count {
            cx.executor().advance_clock(Duration::from_millis(16));
            ran += cx.update(|window, cx| {
                let ran = window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
                ran
            });
        }
        ran
    }

    fn offset(view: &Entity<Screen>, cx: &mut VisualTestContext) -> Pixels {
        view.read_with(cx, |s, _| s.handle.offset().y)
    }

    fn active(cx: &mut VisualTestContext) -> bool {
        cx.debug_bounds("autoscroll-mark").is_some()
    }

    /// ホイールをクリックすると印が出て、下へ動かすと下へスクロールし続ける。もう一度クリックで終わる。
    #[gpui_kit::test]
    fn a_wheel_click_scrolls_toward_the_mouse(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        down(cx, LIST, MouseButton::Middle);
        up(cx, LIST, MouseButton::Middle);
        frames(cx, 1);
        assert!(active(cx));
        // 印の近くでは動かない（次のコマも頼まない）
        move_to(cx, LIST + point(px(0.), px(5.)), None);
        assert_eq!(frames(cx, 3), 0);
        assert_eq!(offset(&view, cx), px(0.));
        // 下へ離すと、下へ続けてスクロールする
        move_to(cx, LIST + point(px(0.), px(80.)), None);
        frames(cx, 10);
        let first = offset(&view, cx);
        assert!(first < px(0.), "{first:?}");
        frames(cx, 10);
        assert!(offset(&view, cx) < first);
        // 上へ動かすと、上へ戻る
        move_to(cx, LIST - point(px(0.), px(80.)), None);
        let low = offset(&view, cx);
        frames(cx, 5);
        assert!(offset(&view, cx) > low);
        // クリックで終わる。そのクリックは下の部品に渡さない
        down(cx, LIST, MouseButton::Left);
        up(cx, LIST, MouseButton::Left);
        frames(cx, 1);
        assert!(!active(cx));
        let stopped = offset(&view, cx);
        assert_eq!(frames(cx, 5), 0);
        assert_eq!(offset(&view, cx), stopped);
    }

    /// Esc で終わる。
    #[gpui_kit::test]
    fn escape_ends_the_scroll(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        down(cx, LIST, MouseButton::Middle);
        up(cx, LIST, MouseButton::Middle);
        move_to(cx, LIST + point(px(0.), px(80.)), None);
        frames(cx, 3);
        assert!(active(cx));
        cx.simulate_keystrokes("escape");
        frames(cx, 1);
        assert!(!active(cx));
        let stopped = offset(&view, cx);
        frames(cx, 5);
        assert_eq!(offset(&view, cx), stopped);
    }

    /// 押したまま動かすと、押している間だけスクロールする。離すと終わり、離したことは下の部品に渡さない。
    #[gpui_kit::test]
    fn holding_the_wheel_scrolls_until_release(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        down(cx, LIST, MouseButton::Middle);
        move_to(
            cx,
            LIST + point(px(0.), px(120.)),
            Some(MouseButton::Middle),
        );
        frames(cx, 5);
        assert!(active(cx));
        assert!(offset(&view, cx) < px(0.));
        // タブの上で離しても、タブは閉じない
        move_to(cx, TAB, Some(MouseButton::Middle));
        up(cx, TAB, MouseButton::Middle);
        frames(cx, 1);
        assert!(!active(cx));
        assert_eq!(view.read_with(cx, |s, _| s.closed.get()), 0);
    }

    /// タブのように、ホイールクリックを受け止める所では始めない。タブはそのまま閉じる。
    #[gpui_kit::test]
    fn a_wheel_click_on_a_tab_closes_it_without_scrolling(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        down(cx, TAB, MouseButton::Middle);
        up(cx, TAB, MouseButton::Middle);
        cx.run_until_parked();
        frames(cx, 1);
        assert!(!active(cx));
        assert_eq!(view.read_with(cx, |s, _| s.closed.get()), 1);
        move_to(cx, TAB + point(px(0.), px(120.)), None);
        assert_eq!(frames(cx, 3), 0);
        assert_eq!(offset(&view, cx), px(0.));
    }

    /// 画像のプレビューのように、押し下げを受け止める所では始めない（ホイールで拡大しない）。
    #[gpui_kit::test]
    fn a_wheel_click_on_a_zoom_surface_does_not_start(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        down(cx, PICTURE, MouseButton::Middle);
        up(cx, PICTURE, MouseButton::Middle);
        frames(cx, 1);
        assert!(!active(cx));
        move_to(cx, PICTURE + point(px(0.), px(120.)), None);
        assert_eq!(frames(cx, 3), 0);
        assert_eq!(view.read_with(cx, |s, _| s.zoomed.get()), 0);
    }

    /// ホイールを回すと終わる。回した分はそのままスクロールする。
    #[gpui_kit::test]
    fn the_wheel_ends_the_scroll(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);
        down(cx, LIST, MouseButton::Middle);
        up(cx, LIST, MouseButton::Middle);
        move_to(cx, LIST + point(px(0.), px(80.)), None);
        frames(cx, 2);
        cx.simulate_event(ScrollEvent {
            position: LIST,
            delta: ScrollDelta::Lines(point(0., -1.)),
            ..Default::default()
        });
        frames(cx, 1);
        assert!(!active(cx));
        assert_eq!(frames(cx, 3), 0);
    }

    /// どのウィンドウの根元にも置く。マウスの操作を見張る所（`db::input_watcher`）が、ウィンドウの根元。
    #[test]
    fn every_window_has_the_layer() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let mut missing = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            if name == "db.rs" || !name.ends_with(".rs") {
                continue;
            }
            let text = std::fs::read_to_string(format!("{dir}/{name}")).unwrap();
            let roots = text.matches("input_watcher()").count();
            let layers = text.matches("autoscroll::layer(").count();
            if roots != layers {
                missing.push(name);
            }
        }
        assert!(
            missing.is_empty(),
            "受するこれは人類普遍の原理でありこの憲: {missing:?}"
        );
    }

    #[test]
    fn speed_grows_with_the_distance() {
        assert_eq!(speed(0.), 0.);
        assert_eq!(speed(DEAD_ZONE), 0.);
        assert_eq!(speed(-DEAD_ZONE), 0.);
        assert!(speed(DEAD_ZONE + 10.) > 0.);
        assert!(speed(-DEAD_ZONE - 10.) < 0.);
        assert!(speed(DEAD_ZONE + 100.) > speed(DEAD_ZONE + 10.) * 5.);
        assert_eq!(speed(40.), -speed(-40.));
    }
}
