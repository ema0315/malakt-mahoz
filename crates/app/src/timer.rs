//! 単純なタイマー（カウントダウンとストップウォッチ）。最初の画面には出さず、「新しいウィンドウ」から
//! 別ウィンドウで開く。
//!
//! 状態はデータベース（[`malakt_core::timer`]）にあり、画面・AI bot・MCP のどこから動かしても
//! 同じものを見る。ここは、1 秒ごとに時刻を見ること、終わったらウィンドウの輪を光らせること
//! （通知はデータベースが作り、メインのウィンドウが OS とベルに出す）と、ウィンドウを受け持つ。
//! ウィンドウを閉じてもタイマーは止まらない。部品はポモドーロと同じもの（[`crate::clock`]）。

use std::time::Instant;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Placement, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::timer::{self, Mode, Op, Run, Timer};

use crate::clock::{self, px, BarHold, FLASH, TICK};
use crate::db;
use crate::faces::{self, Face, Owner, Reading};
use crate::feel::{self, Lit};
use crate::fonts::MonoFont;
use crate::press::button;
use crate::render::{app_icon, col, row};
use crate::scroll::Menus;

actions!(timer, [OpenTimer, ToggleTimer, CloseTimerEdit]);

/// キーの一覧に出す、タイマーのキー。
pub fn help() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Space", "開始 / 一時停止"),
        ("Esc", "時間の編集をキャンセル"),
    ]
}

/// 開いたときの大きさ。
const SIZE: Size<Pixels> = Size {
    width: px(320.),
    height: px(420.),
};
/// 位置と大きさ、開いていたかを覚える設定の名前。
const WINDOW_KEY: &str = "timer.window";
const OPEN_KEY: &str = "timer.open";
/// すぐ選べる長さ（秒）。
pub const PRESETS: [i64; 5] = [60, 180, 300, 600, 1800];
/// すぐ選べる長さの列の高さ。出していないときも空けておく。
const PRESETS_HEIGHT: Pixels = px(28.);
/// 「足す」ボタンで足す長さ（秒）。
const ADD_SECS: i64 = 60;

/// タイマーの、画面から見た状態。
pub struct TimerState {
    pub timer: Timer,
    /// 選んである表示テーマ。
    pub face: Face,
    /// 失敗したこと。ウィンドウに出す。
    pub error: Option<SharedString>,
    /// 光らせた、時刻が来て終わったカウントダウンの数。
    seen_ended: u64,
    /// 終わった時刻。ウィンドウはしばらく輪を光らせる。
    pub flashed: Option<Instant>,
    /// 開いているウィンドウ。
    window: Option<AnyWindowHandle>,
}

pub struct Shared(pub Entity<TimerState>);

impl Global for Shared {}

pub fn shared(cx: &App) -> Entity<TimerState> {
    cx.global::<Shared>().0.clone()
}

/// 準備する。データベース（[`db::init`]）のあとに 1 回呼ぶ。
pub fn init(cx: &mut App) {
    let db = db::shared(cx);
    let loaded = {
        let store = &db.read(cx).store;
        store
            .timer_state()
            .and_then(|timer| Ok((timer, store.face(Owner::Timer)?)))
    };
    let (timer, face, error) = match loaded {
        Ok((timer, face)) => (timer, face, None),
        Err(e) => (
            Timer::default(),
            Face::default(),
            Some(format!("タイマーを読めませんでした: {e}").into()),
        ),
    };
    let entity = cx.new(|cx| {
        // ほかのウィンドウ・AI・MCP がタイマーを動かしたら、読み直す
        cx.observe(&db, |this: &mut TimerState, _, cx| this.refresh(cx))
            .detach();
        TimerState {
            seen_ended: timer.ended,
            timer,
            face,
            error,
            flashed: None,
            window: None,
        }
    });
    cx.set_global(Shared(entity.clone()));
    entity.update(cx, |this, cx| this.refresh(cx));
    cx.bind_keys([
        KeyBinding::new("space", ToggleTimer, Some("TimerFace")),
        KeyBinding::new("escape", CloseTimerEdit, Some("TimerWindow")),
    ]);
    cx.on_action(|_: &OpenTimer, cx| {
        // メニューやキーから呼ぶときは、ウィンドウを更新している最中なので、終わってから開く
        cx.defer(|cx| {
            if let Err(e) = open(cx) {
                shared(cx).update(cx, |this, cx| {
                    this.fail(format!("タイマーのウィンドウを開けませんでした: {e}"), cx)
                });
            }
        })
    });
}

/// 時刻を見続ける。動いている間は 1 秒ごとに読み直し、画面を描き直す。起動したときに 1 回呼ぶ。
pub fn run(cx: &mut App) {
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(TICK).await;
        cx.update(|cx| {
            let this = shared(cx);
            if this.read(cx).timer.running() {
                this.update(cx, |this, cx| this.refresh(cx));
            }
        });
    })
    .detach();
}

/// 前に閉じたときに開いていれば、タイマーのウィンドウを開き直す。
pub fn reopen(cx: &mut App) {
    if clock::was_open(OPEN_KEY, cx) {
        if let Err(e) = open(cx) {
            shared(cx).update(cx, |this, cx| {
                this.fail(format!("タイマーのウィンドウを開けませんでした: {e}"), cx)
            });
        }
    }
}

impl TimerState {
    /// データベースのタイマーを読み直す。時刻が来たカウントダウンは止まり、通知ができる。
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let now = malakt_core::now_ms();
        let result = db::shared(cx).update(cx, |db, cx| {
            let ended = db.store.timer_state().map(|t| t.ended);
            let result = db
                .store
                .timer_now(now)
                .and_then(|timer| Ok((timer, db.store.face(Owner::Timer)?)));
            // 終わって通知ができたら、メインのウィンドウに OS とベルへ出させる
            if let (Ok(before), Ok((after, _))) = (&ended, &result) {
                if *before != after.ended {
                    cx.notify();
                }
            }
            result
        });
        match result {
            Ok((timer, face)) => {
                self.face = face;
                self.apply(timer, cx)
            }
            Err(e) => self.fail(format!("タイマーを読めませんでした: {e}"), cx),
        }
    }

    fn apply(&mut self, timer: Timer, cx: &mut Context<Self>) {
        if timer.ended > self.seen_ended {
            self.flashed = Some(Instant::now());
        }
        self.seen_ended = timer.ended;
        self.timer = timer;
        cx.notify();
    }

    /// タイマーを操作する。
    pub fn act(&mut self, op: Op, cx: &mut Context<Self>) {
        let now = malakt_core::now_ms();
        let result = db::shared(cx).update(cx, |db, cx| {
            let result = db.store.timer(op, now);
            cx.notify();
            result
        });
        match result {
            Ok(timer) => self.apply(timer, cx),
            Err(e) => self.fail(format!("タイマーを操作できませんでした: {e}"), cx),
        }
    }

    /// 始める・一時停止する。
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        let op = if self.timer.running() {
            Op::Pause
        } else {
            Op::Start
        };
        self.act(op, cx);
    }

    /// 表示テーマを選ぶ。保存できなければ、前の表示テーマのままにする。
    pub fn set_face(&mut self, face: Face, cx: &mut Context<Self>) {
        let result = db::shared(cx).update(cx, |db, cx| {
            let result = db.store.set_face(Owner::Timer, face);
            cx.notify();
            result
        });
        match result {
            Ok(()) => {
                self.face = face;
                cx.notify();
            }
            Err(e) => self.fail(
                format!(
                    "表示テーマを「{}」に変えられませんでした: {e}",
                    face.label()
                ),
                cx,
            ),
        }
    }

    pub fn fail(&mut self, text: String, cx: &mut Context<Self>) {
        self.error = Some(text.into());
        cx.notify();
    }
}

/// 開いているタイマーのウィンドウ。
pub fn window(cx: &App) -> Option<AnyWindowHandle> {
    shared(cx).read(cx).window
}

/// タイマーのウィンドウを開く。開いていれば手前に出す。
pub fn open(cx: &mut App) -> Result<AnyWindowHandle> {
    if let Some(handle) = shared(cx).read(cx).window {
        if handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
        {
            return Ok(handle);
        }
    }
    let options = clock::window_options("タイマー", WINDOW_KEY, SIZE, size(px(240.), px(300.)), cx);
    let (handle, _) = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| TimerView::new(window, cx))
    })?;
    shared(cx).update(cx, |this, _| this.window = Some(handle));
    crate::on_top::opened(handle, crate::on_top::Kind::Timer, None, cx);
    clock::mark_open(OPEN_KEY, cx)?;
    Ok(handle)
}

/// タイマーのウィンドウの中身。
pub struct TimerView {
    state: Entity<TimerState>,
    /// 前に見た表示テーマ。ジャケットに変えたときに、曲をすぐ読む。
    face_seen: Face,
    /// ウィンドウの中の大きさ。表示テーマは、これに合わせて大きく描く。
    area: Size<Pixels>,
    /// バーの空いているところを押している。動かし始めたらウィンドウを動かす。
    bar_pressed: bool,
    /// キー（Space）の入力先。
    focus: FocusHandle,
    /// 長さをその場で書き直している。
    pub editing: bool,
    input: Entity<InputState>,
    /// ウィンドウの位置と大きさ。閉じるときに覚える。
    bounds: Option<[f32; 4]>,
    _subscriptions: Vec<Subscription>,
}

impl TimerView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = shared(cx);
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("5:00"));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // ジャケットの表示テーマを選んでいる間だけ、再生中の曲を読み続ける
        let music = crate::now_playing::shared(cx);
        cx.spawn(async move |this, cx| loop {
            let alive = this.update(cx, |this: &mut Self, cx| {
                if this.state.read(cx).face == Face::Jacket {
                    crate::now_playing::shared(cx).update(cx, |m, cx| m.read(cx));
                }
            });
            if alive.is_err() {
                break;
            }
            cx.background_executor()
                .timer(crate::now_playing::EVERY)
                .await;
        })
        .detach();
        let subscriptions = vec![
            cx.observe(&state, |this, state, cx| {
                // ジャケットを選んだら、次の読み直しを待たずにすぐ読む
                let face = state.read(cx).face;
                if face == Face::Jacket && this.face_seen != face {
                    crate::now_playing::shared(cx).update(cx, |m, cx| m.read(cx));
                }
                this.face_seen = face;
                cx.notify()
            }),
            cx.observe(&music, |this, _, cx| {
                if this.state.read(cx).face == Face::Jacket {
                    cx.notify()
                }
            }),
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.commit(window, cx),
                    // ほかの場所を押したら保存する
                    InputEvent::Blur if this.editing => this.commit(window, cx),
                    _ => {}
                },
            ),
            cx.observe_window_bounds(window, |this, window, _| {
                this.bounds = Some(clock::bounds_of(window));
            }),
            // 閉じたら、位置と大きさを覚える。終了で閉じるときは、次の起動で開き直す
            cx.on_release(|this, cx| {
                let bounds = this.bounds;
                cx.defer(move |cx| {
                    shared(cx).update(cx, |this, _| this.window = None);
                    if let Err(e) = clock::remember_closed(WINDOW_KEY, OPEN_KEY, bounds, cx) {
                        shared(cx).update(cx, |this, cx| {
                            this.fail(
                                format!("タイマーのウィンドウの位置を保存できませんでした: {e}"),
                                cx,
                            )
                        });
                    }
                });
            }),
        ];
        let face_seen = state.read(cx).face;
        Self {
            state,
            face_seen,
            area: window.viewport_size(),
            bar_pressed: false,
            focus,
            editing: false,
            input,
            bounds: None,
            _subscriptions: subscriptions,
        }
    }

    fn act(&mut self, op: Op, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.act(op, cx));
    }

    /// 長さをその場で書き直し始める。
    pub fn start_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let length = self.state.read(cx).timer.length;
        let text = malakt_core::pomodoro::clock_label(length * 1000);
        self.editing = true;
        let input = self.input.clone();
        input.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    /// 書いた長さにする。読めなければエラーを出して、書いたまま残す。
    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editing {
            return;
        }
        let text = self.input.read(cx).value().to_string();
        match timer::parse_length(&text) {
            Some(secs) => {
                self.editing = false;
                window.focus(&self.focus, cx);
                if secs != self.state.read(cx).timer.length
                    || self.state.read(cx).timer.run() != Run::Ready
                {
                    self.act(Op::SetLength(secs), cx);
                }
            }
            None => {
                self.editing = false;
                window.focus(&self.focus, cx);
                self.state.update(cx, |s, cx| {
                    s.fail(format!("時間を読めませんでした: {}", text.trim()), cx)
                });
            }
        }
        cx.notify();
    }

    fn cancel_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn render_bar(&self, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let mode = self.state.read(cx).timer.mode;
        let modes = Mode::ALL.map(|m| {
            let (id, icon) = match m {
                Mode::Countdown => ("timer-countdown", "hourglass"),
                Mode::Stopwatch => ("timer-stopwatch", "timer"),
            };
            feel::gloss(
                button(id)
                    .icon(app_icon(icon))
                    .tooltip(m.label())
                    .tooltip_placement(Placement::Bottom)
                    .ghost()
                    .xsmall()
                    .selected(m == mode)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.cancel_editing(window, cx);
                        this.act(Op::SetMode(m), cx)
                    })),
            )
        });
        let mut right: Vec<AnyElement> = modes.into();
        right.push(faces::menu_button(
            "timer-face-menu",
            Owner::Timer,
            self.state.read(cx).face,
            |face, cx| shared(cx).update(cx, |s, cx| s.set_face(face, cx)),
        ));
        clock::bar(
            "timer-bar",
            clock::bar_icon("alarm-clock"),
            "タイマー".into(),
            right,
            window,
            cx,
        )
    }

    /// 輪と、今の様子、時間。カウントダウンが止まっている間は、時間を押すと書き直せる。
    fn render_face(&self, now: i64, reduce_motion: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let s = self.state.read(cx);
        let t = &s.timer;
        let color = if t.run() == Run::Done {
            theme.success
        } else {
            theme.primary
        };
        let flashing = s.flashed.is_some_and(|at| at.elapsed() < FLASH);
        let seen = s.seen_ended;
        let editable = t.mode == Mode::Countdown && !t.running();
        let status = match (t.mode, t.run()) {
            (_, Run::Paused) => "一時停止中".to_owned(),
            (_, Run::Done) => "終わりました".to_owned(),
            (Mode::Countdown, _) => timer::length_label(t.length),
            (Mode::Stopwatch, _) => Mode::Stopwatch.label().to_owned(),
        };
        let label = t.label(now);
        let dim = matches!(t.run(), Run::Paused);
        let face = s.face;
        let countdown = t.mode == Mode::Countdown;
        let secs = if countdown {
            (t.shown_ms(now) + 999) / 1000
        } else {
            t.shown_ms(now) / 1000
        };
        // 1 秒前に出していた時間（動いていないときは、今と同じ）
        let prev = match (t.running(), countdown) {
            (false, _) => label.clone(),
            (true, true) => malakt_core::pomodoro::clock_label((secs + 1) * 1000),
            (true, false) => timer::stopwatch_label((secs - 1).max(0) * 1000),
        };
        let reading = Reading {
            label: label.clone().into(),
            prev: prev.into(),
            secs,
            countdown,
            progress: t.progress(now),
            color,
            work: t.run() != Run::Done,
            dim,
            running: t.running(),
            area: self.area,
        };
        let style = faces::time_style(face, &reading);
        let time = if self.editing {
            // その場で書き直す。時間の欄と同じ場所に、入力欄を出す
            style
                .apply(div())
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down_out(cx.listener(|this, _, window, cx| this.commit(window, cx)))
                .child(
                    div().w(px(176.).min(self.area.width * 0.8)).child(
                        Input::new(&self.input)
                            .id("timer-input")
                            .aria_label("時間")
                            // `Input::h` は複数行の入力欄のもの。1 行の高さは最小の高さで広げる
                            .min_h(style.height.unwrap_or(px(52.)).min(px(52.)))
                            .text_size(style.font.min(px(40.)))
                            .line_height(style.line.min(px(44.)))
                            .text_center()
                            .bg(theme.background)
                            .border_color(theme.ring)
                            .px_2(),
                    ),
                )
                .into_any_element()
        } else {
            style
                .apply(div().id("timer-time"))
                .flex()
                .items_center()
                .justify_center()
                .rounded(feel::md())
                .when(style.mono, |d| d.mono_font(cx))
                .text_color(if dim {
                    theme.muted_foreground
                } else {
                    theme.foreground
                })
                .aria_label(label.clone())
                .child(faces::digits(
                    face,
                    &reading,
                    "timer-flip",
                    !reduce_motion,
                    cx,
                ))
                .when(editable, |d| {
                    d.cursor_pointer()
                        .lit(theme.muted, cx)
                        .tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("時間を変える")
                                .build(window, cx)
                        })
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.start_editing(window, cx)
                        }))
                })
                .test_support()
                .into_any_element()
        };
        let status = div()
            .id("timer-status")
            .text_sm()
            .aria_label(status.clone())
            .child(status)
            .test_support()
            .into_any_element();
        // 終わったら、面の外側が 3 回ふくらんで消える
        faces::frame(
            face,
            "timer-face",
            &reading,
            status,
            time,
            None,
            (flashing && !reduce_motion).then_some(("timer-flash", seen)),
            !reduce_motion,
            cx,
        )
        .into_any_element()
    }

    /// 表示テーマが後ろに敷くもの。
    fn backdrop(&self, now: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let s = self.state.read(cx);
        let t = &s.timer;
        let theme = cx.theme();
        let reading = Reading {
            label: "".into(),
            prev: "".into(),
            secs: 0,
            countdown: true,
            progress: t.progress(now),
            color: if t.run() == Run::Done {
                theme.success
            } else {
                theme.primary
            },
            work: true,
            dim: false,
            running: t.running(),
            area: self.area,
        };
        faces::backdrop(s.face, &reading, cx)
    }

    fn render_body(&self, now: i64, reduce_motion: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = self.state.read(cx).timer.clone();
        let running = t.running();
        let countdown = t.mode == Mode::Countdown;
        // 書き直している間も出したままにする。出さないときも場所は空けておき、
        // 時間とボタンの位置を動かさない（押そうとしたボタンがずれない）
        let presets = (countdown && !running).then(|| {
            let ready = t.run() == Run::Ready;
            row().id("timer-presets").gap_1().justify_center().children(
                PRESETS.iter().enumerate().map(|(i, &secs)| {
                    crate::render::chip(
                        ("timer-preset", i),
                        timer::length_label(secs),
                        ready && t.length == secs,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.act(Op::SetLength(secs), cx)))
                    .test_support()
                }),
            )
        });
        let slot = || div().w(px(40.)).flex().justify_center();
        let tool = |id: &'static str, icon: &str, tip: &'static str| {
            button(id).icon(app_icon(icon)).tooltip(tip).ghost()
        };
        let can_reset = t.run() != Run::Ready;
        let controls = row()
            .gap_3()
            .items_center()
            .child(
                slot().child(feel::gloss_when(
                    can_reset,
                    tool("timer-reset", "rotate-ccw", "リセット")
                        .disabled(!can_reset)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.cancel_editing(window, cx);
                            this.act(Op::Reset, cx)
                        })),
                )),
            )
            .child(feel::gloss_round(
                button("timer-toggle")
                    .icon(app_icon(if running { "pause" } else { "play" }))
                    .accessibility_label(if running { "一時停止" } else { "開始" })
                    .tooltip(if running {
                        "一時停止（Space）"
                    } else {
                        "開始（Space）"
                    })
                    .large()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.cancel_editing(window, cx);
                        this.state.update(cx, |s, cx| s.toggle(cx))
                    })),
            ))
            .child(slot().when(countdown, |d| {
                d.child(feel::gloss(tool("timer-add", "plus", "1 分追加").on_click(
                    cx.listener(|this, _, window, cx| {
                        this.cancel_editing(window, cx);
                        this.act(Op::Add(ADD_SECS), cx)
                    }),
                )))
            }));
        col()
            .key_context("TimerFace")
            .track_focus(&self.focus)
            .relative()
            .flex_1()
            .min_h_0()
            .children(self.backdrop(now, cx))
            .items_center()
            .justify_center()
            .gap_3()
            .p_3()
            .child(self.render_face(now, reduce_motion, cx))
            .child(
                div()
                    .h(PRESETS_HEIGHT)
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(presets),
            )
            .child(controls)
            .into_any_element()
    }
}

impl BarHold for TimerView {
    fn bar_pressed(&mut self) -> &mut bool {
        &mut self.bar_pressed
    }
}

impl Render for TimerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let now = malakt_core::now_ms();
        let reduce_motion = cx.reduce_motion();
        let (error, flashing) = {
            let s = self.state.read(cx);
            (
                s.error.clone(),
                s.flashed.is_some_and(|at| at.elapsed() < FLASH),
            )
        };
        // 光っている間は描き続け、終わったら止める
        if flashing {
            window.request_animation_frame();
        }
        // 面に使える大きさ。ウィンドウの中から、バーと下のボタンの分を除く
        let view = window.viewport_size();
        self.area = size(view.width - px(24.), (view.height - px(168.)).max(px(120.)));
        let body = self.render_body(now, reduce_motion, cx);
        let bar = self.render_bar(window, cx).right_menu(|menu, window, cx| {
            crate::render::window_menu(menu, None, None, window, cx)
        });
        div()
            .id("timer")
            .key_context("TimerWindow")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(cx.listener(|this, _: &ToggleTimer, _, cx| {
                this.state.update(cx, |s, cx| s.toggle(cx))
            }))
            .on_action(cx.listener(|this, _: &CloseTimerEdit, window, cx| {
                if this.editing {
                    this.cancel_editing(window, cx);
                } else if this.state.read(cx).error.is_some() {
                    this.state.update(cx, |s, cx| {
                        s.error = None;
                        cx.notify();
                    });
                } else {
                    cx.propagate();
                }
            }))
            .on_action(|_: &crate::shortcuts::ToggleFullscreen, window, _| {
                window.toggle_fullscreen()
            })
            .on_action(|_: &crate::shortcuts::ShowKeys, window, cx| {
                crate::keys_help::toggle(window, cx)
            })
            // ホイールクリックの自動スクロール
            .child(crate::autoscroll::layer(window, cx))
            // ここでもマウスの操作を見張る（自動でロックするまでの時間）
            .child(db::input_watcher())
            .child(bar)
            .children(error.map(|error| {
                clock::error_row("timer", error, cx, |this, cx| {
                    this.state.update(cx, |s, cx| {
                        s.error = None;
                        cx.notify();
                    })
                })
            }))
            .child(body)
            .children(crate::keys_help::overlay(window, cx))
            .test_support()
    }
}
