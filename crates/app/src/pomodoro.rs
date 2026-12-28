use malakt_words::{mark, say};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Placement, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::pomodoro::{self, Media, Op, Phase, Run, Settings, Timer};
use malakt_core::{Scope, Task, TaskFilter};
use malakt_media::{Command, Failure};

use crate::clock::{self, px, BarHold, FLASH, TICK};
use crate::db;
use crate::faces::{self, Face, Owner, Reading};
use crate::feel;
use crate::fonts::MonoFont;
use crate::press::button;
use crate::render::{app_icon, col, row};
use crate::scroll::Menus;

actions!(pomodoro, [OpenPomodoro, TogglePomodoro, ClosePomodoroPage]);

pub fn help() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Space", say!("開始 / 一時停止")),
        ("Esc", say!("タイマーの画面に戻る")),
    ]
}

const SIZE: Size<Pixels> = Size {
    width: px(340.),
    height: px(440.),
};
const PICK_LIMIT: usize = 100;
const WINDOW_KEY: &str = "pomodoro.window";
const OPEN_KEY: &str = "pomodoro.open";
const MEDIA_LATE_MS: i64 = 60_000;

#[derive(Clone)]
pub struct MediaSender(pub Arc<dyn Fn(Command) -> Result<(), Failure> + Send + Sync>);

impl Global for MediaSender {}

pub struct Pomodoro {
    pub timer: Timer,
    pub settings: Settings,
    pub face: Face,
    pub style: malakt_core::clock_style::Style,
    pub today: (usize, i64),
    pub error: Option<SharedString>,
    seen_ended: u64,
    pub flashed: Option<Instant>,
    window: Option<AnyWindowHandle>,
}

pub struct Shared(pub Entity<Pomodoro>);

impl Global for Shared {}

pub fn shared(cx: &App) -> Entity<Pomodoro> {
    cx.global::<Shared>().0.clone()
}

pub fn init(cx: &mut App) {
    let db = db::shared(cx);
    let loaded = {
        let store = &db.read(cx).store;
        store.pomodoro_timer().and_then(|timer| {
            Ok((
                timer,
                store.pomodoro_settings()?,
                store.face(Owner::Pomodoro)?,
            ))
        })
    };
    let (timer, settings, face, error) = match loaded {
        Ok((timer, settings, face)) => (timer, settings, face, None),
        Err(e) => (
            Timer::default(),
            Settings::default(),
            Face::default(),
            Some(say!("ポモドーロの設定を読めませんでした: {e}", e).into()),
        ),
    };
    let entity = cx.new(|cx| {
        cx.observe(&db, |this: &mut Pomodoro, _, cx| this.refresh(cx))
            .detach();
        Pomodoro {
            seen_ended: timer.ended,
            timer,
            settings,
            face,
            style: Default::default(),
            today: (0, 0),
            error,
            flashed: None,
            window: None,
        }
    });
    cx.set_global(Shared(entity.clone()));
    if !cx.has_global::<MediaSender>() {
        cx.set_global(MediaSender(Arc::new(malakt_media::send)));
    }
    entity.update(cx, |this, cx| this.refresh(cx));
    cx.bind_keys([
        KeyBinding::new("space", TogglePomodoro, Some("PomodoroTimer")),
        KeyBinding::new("escape", ClosePomodoroPage, Some("Pomodoro")),
    ]);
    cx.on_action(|_: &OpenPomodoro, cx| show(cx));
    crate::ipc::on_note(OPEN_NOTE, |_, _, cx| show(cx), cx);
}

const OPEN_NOTE: &str = "pomodoro.open";

pub fn show(cx: &mut App) {
    if crate::ipc::is_child(cx) {
        crate::ipc::allow_foreground();
        if crate::ipc::send_note(Some(0), OPEN_NOTE, serde_json::Value::Null, cx) {
            return;
        }
    }
    cx.defer(|cx| {
        if let Err(e) = open(cx) {
            shared(cx).update(cx, |this, cx| {
                this.fail(say!("ポモドーロのウィンドウを開けませんでした: {e}", e), cx)
            });
        }
    });
}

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

pub fn reopen(cx: &mut App) {
    if clock::was_open(OPEN_KEY, cx) {
        if let Err(e) = open(cx) {
            shared(cx).update(cx, |this, cx| {
                this.fail(say!("ポモドーロのウィンドウを開けませんでした: {e}", e), cx)
            });
        }
    }
}

fn media_command(media: Media) -> Option<Command> {
    match media {
        Media::None => None,
        Media::Play => Some(Command::Play),
        Media::Pause => Some(Command::Pause),
    }
}

pub fn media_step(before: &Timer, after: &Timer, settings: &Settings, now: i64) -> Option<Command> {
    let was = before.since.map(|_| before.phase);
    let is = after.since.map(|_| after.phase);
    let work_ended = before.phase == Phase::Work && after.phase.is_break();
    if is == Some(Phase::Work) && was != Some(Phase::Work) {
        return media_command(settings.work_media);
    }
    let break_began = is.is_some_and(Phase::is_break) && !was.is_some_and(Phase::is_break);
    if work_ended || break_began {
        let late = after.ended_at.is_some_and(|at| now - at > MEDIA_LATE_MS)
            && after.ended > before.ended
            && !break_began;
        return media_command(settings.break_media).filter(|_| !late);
    }
    if was == Some(Phase::Work) && is.is_none() && settings.work_media == Media::Play {
        return Some(Command::Pause);
    }
    None
}

impl Pomodoro {
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let now = malakt_core::now_ms();
        let today = pomodoro::day_start(&malakt_core::view::today()).unwrap_or(0);
        let result = db::shared(cx).update(cx, |db, cx| {
            let before = db.store.pomodoro_timer();
            let result = db.store.pomodoro_now(now).and_then(|timer| {
                Ok((
                    timer,
                    db.store.pomodoro_settings()?,
                    db.store.work_total_since(today)?,
                    db.store.face(Owner::Pomodoro)?,
                    db.store.clock_style(Owner::Pomodoro)?,
                ))
            });
            if let (Ok(before), Ok((after, ..))) = (&before, &result) {
                if before.ended != after.ended {
                    cx.notify();
                }
            }
            result
        });
        match result {
            Ok((timer, settings, today, face, style)) => {
                self.style = style;
                self.face = face;
                self.apply(timer, settings, today, now, cx)
            }
            Err(e) => self.fail(say!("ポモドーロのタイマーを読めませんでした: {e}", e), cx),
        }
    }

    fn apply(
        &mut self,
        timer: Timer,
        settings: Settings,
        today: (usize, i64),
        now: i64,
        cx: &mut Context<Self>,
    ) {
        if timer.ended > self.seen_ended {
            let (field, key) = if timer.last_ended.is_some_and(Phase::is_break) {
                ("break_sound", &self.style.break_sound)
            } else {
                ("sound", &self.style.sound)
            };
            crate::studio::play(Owner::Pomodoro, field, key, cx);
            self.announce();
        }
        self.seen_ended = timer.ended;
        if let Some(command) = media_step(&self.timer, &timer, &settings, now) {
            self.send_media(command, cx);
        }
        self.timer = timer;
        self.settings = settings;
        self.today = today;
        cx.notify();
    }

    pub fn act(&mut self, op: Op, cx: &mut Context<Self>) {
        let now = malakt_core::now_ms();
        let result = db::shared(cx).update(cx, |db, cx| {
            let result = db.store.pomodoro(op, now);
            cx.notify();
            result
        });
        match result {
            Ok(_) => self.refresh(cx),
            Err(e) => self.fail(say!("ポモドーロを操作できませんでした: {e}", e), cx),
        }
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        let op = if self.timer.running() {
            Op::Pause
        } else {
            Op::Start { task: None }
        };
        self.act(op, cx);
    }

    pub fn set_settings(&mut self, settings: Settings, cx: &mut Context<Self>) {
        let result = db::shared(cx).update(cx, |db, cx| {
            let result = db.store.set_pomodoro_settings(&settings);
            cx.notify();
            result
        });
        match result {
            Ok(_) => self.refresh(cx),
            Err(e) => self.fail(say!("ポモドーロの設定を変えられませんでした: {e}", e), cx),
        }
    }

    pub fn set_face(&mut self, face: Face, cx: &mut Context<Self>) {
        let result = db::shared(cx).update(cx, |db, cx| {
            let result = db.store.set_face(Owner::Pomodoro, face);
            cx.notify();
            result
        });
        match result {
            Ok(()) => {
                self.face = face;
                cx.notify();
            }
            Err(e) => self.fail(
                say!(
                    "表示テーマを「{face}」に変えられませんでした: {e}",
                    face = face.label(),
                    e
                ),
                cx,
            ),
        }
    }

    pub fn fail(&mut self, text: String, cx: &mut Context<Self>) {
        self.error = Some(text.into());
        cx.notify();
    }

    pub fn send_media(&mut self, command: Command, cx: &mut Context<Self>) {
        let sender = cx.global::<MediaSender>().clone();
        let task = cx
            .background_executor()
            .spawn(async move { (sender.0)(command) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => crate::now_playing::shared(cx).update(cx, |m, cx| m.read_soon(cx)),
                Err(e) => this.fail(
                    say!(
                        "音楽を「{command}」にできませんでした: {e}",
                        command = command.label(),
                        e
                    ),
                    cx,
                ),
            });
        })
        .detach();
    }

    fn announce(&mut self) {
        self.flashed = Some(Instant::now());
    }
}

pub fn window(cx: &App) -> Option<AnyWindowHandle> {
    shared(cx).read(cx).window
}

pub fn open(cx: &mut App) -> Result<AnyWindowHandle> {
    if let Some(handle) = shared(cx).read(cx).window {
        if handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
        {
            return Ok(handle);
        }
    }
    let options = clock::window_options(
        say!("ポモドーロ"),
        WINDOW_KEY,
        SIZE,
        size(px(260.), px(320.)),
        cx,
    );
    let (handle, _) = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| PomodoroView::new(window, cx))
    })?;
    shared(cx).update(cx, |this, _| this.window = Some(handle));
    crate::on_top::opened(handle, crate::on_top::Kind::Pomodoro, None, cx);
    crate::profile_icon::opened(handle, cx);
    crate::app_look::fixed_title(handle, mark!("ポモドーロ"), cx);
    clock::mark_open(OPEN_KEY, cx)?;
    Ok(handle)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Timer,
    Tasks,
    Settings,
}

pub struct PomodoroView {
    pomodoro: Entity<Pomodoro>,
    pub page: Page,
    bar_pressed: bool,
    focus: FocusHandle,
    page_focus: FocusHandle,
    search: Entity<InputState>,
    pub found: Vec<Task>,
    bounds: Option<[f32; 4]>,
    area: Size<Pixels>,
    _subscriptions: Vec<Subscription>,
}

impl PomodoroView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pomodoro = shared(cx);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(mark!("タスクを検索")));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let music = crate::now_playing::shared(cx);
        cx.spawn(async move |this, cx| loop {
            let alive = this.update(cx, |_, cx| {
                crate::now_playing::shared(cx).update(cx, |m, cx| m.read(cx))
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
            cx.observe(&pomodoro, |_, _, cx| cx.notify()),
            cx.observe(&music, |_, _, cx| cx.notify()),
            cx.observe(&db::shared(cx), |this, _, cx| {
                if this.page == Page::Tasks {
                    this.find_tasks(cx);
                }
                cx.notify()
            }),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.find_tasks(cx);
                }
            }),
            cx.observe_window_bounds(window, |this, window, _| {
                this.bounds = Some(clock::bounds_of(window));
            }),
            cx.on_release(|this, cx| {
                let bounds = this.bounds;
                cx.defer(move |cx| {
                    shared(cx).update(cx, |this, _| this.window = None);
                    if let Err(e) = clock::remember_closed(WINDOW_KEY, OPEN_KEY, bounds, cx) {
                        shared(cx).update(cx, |this, cx| {
                            this.fail(
                                say!("ポモドーロのウィンドウの位置を保存できませんでした: {e}", e),
                                cx,
                            )
                        });
                    }
                });
            }),
        ];
        Self {
            pomodoro,
            page: Page::Timer,
            bar_pressed: false,
            focus,
            page_focus: cx.focus_handle(),
            search,
            found: Vec::new(),
            bounds: None,
            area: window.viewport_size(),
            _subscriptions: subscriptions,
        }
    }

    pub fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        if page == Page::Tasks {
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.find_tasks(cx);
            let search = self.search.clone();
            search.update(cx, |input, cx| input.focus(window, cx));
        } else if page == Page::Settings {
            window.focus(&self.page_focus, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn find_tasks(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_owned();
        let filter = TaskFilter {
            include_descendants: true,
            open_only: true,
            query: (!query.is_empty()).then_some(query),
            ..Default::default()
        };
        match db::shared(cx).read(cx).store.tasks(Scope::All, &filter) {
            Ok(mut tasks) => {
                tasks.truncate(PICK_LIMIT);
                self.found = tasks;
            }
            Err(e) => self.pomodoro.update(cx, |this, cx| {
                this.fail(say!("タスクの一覧を読めませんでした: {e}", e), cx)
            }),
        }
        cx.notify();
    }

    fn pick(&mut self, task: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.pomodoro
            .update(cx, |this, cx| this.act(Op::SetTask(task), cx));
        self.show(Page::Timer, window, cx);
    }

    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        let mut settings = self.pomodoro.read(cx).settings;
        f(&mut settings);
        self.pomodoro
            .update(cx, |this, cx| this.set_settings(settings, cx));
    }

    fn render_bar(&self, unlocked: bool, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let (back, title) = match self.page {
            Page::Timer => (false, say!("ポモドーロ")),
            Page::Tasks => (true, say!("タスクを選ぶ")),
            Page::Settings => (true, say!("ポモドーロの設定")),
        };
        let left = if back {
            clock::back_button("pomodoro-back", cx, |this, window, cx| {
                this.show(Page::Timer, window, cx)
            })
        } else {
            clock::bar_icon("timer")
        };
        let mut right = Vec::new();
        if self.page == Page::Timer {
            right.push(faces::menu_button(
                "pomodoro-face-menu",
                Owner::Pomodoro,
                self.pomodoro.read(cx).face,
                |face, cx| shared(cx).update(cx, |p, cx| p.set_face(face, cx)),
            ));
        }
        if self.page == Page::Timer && unlocked {
            right.push(
                feel::gloss(
                    button("pomodoro-settings")
                        .icon(app_icon("settings"))
                        .tooltip(say!("設定"))
                        .tooltip_placement(Placement::Left)
                        .ghost()
                        .xsmall()
                        .on_click(
                            cx.listener(|this, _, window, cx| {
                                this.show(Page::Settings, window, cx)
                            }),
                        ),
                )
                .into_any_element(),
            );
        }
        clock::bar("pomodoro-bar", left, title.into(), right, window, cx)
    }

    fn render_face(&self, now: i64, reduce_motion: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let p = self.pomodoro.read(cx);
        let timer = &p.timer;
        let color = if timer.phase.is_break() {
            theme.success
        } else {
            theme.primary
        };
        let progress = timer.progress(now);
        let flashing = p.flashed.is_some_and(|at| at.elapsed() < FLASH);
        let rounds = p.settings.rounds;
        let done = timer.done.min(rounds);
        let today = p.today;
        let face = p.face;
        let paint = crate::studio::paint(&p.style, cx);
        let color = paint.accent.map_or(color, |n| rgb(n).into());
        let dots = row()
            .id("pomodoro-rounds")
            .gap_1()
            .children((0..rounds).map(|i| {
                div()
                    .size(px(7.))
                    .rounded_full()
                    .when(i < done, |d| d.bg(color))
                    .when(i >= done, |d| d.border_1().border_color(theme.border))
            }))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(say!(
                    "今日 {n} 回・{length}",
                    n = today.0,
                    length = pomodoro::duration_label(today.1)
                ))
                .build(window, cx)
            })
            .test_support();
        let label = match timer.run() {
            Run::Paused => say!("{phase}（一時停止中）", phase = timer.phase.label()),
            _ => timer.phase.label().to_owned(),
        };
        let clock_label = pomodoro::clock_label(timer.remaining_ms(now));
        let dim = timer.run() == Run::Paused;
        let secs = (timer.remaining_ms(now) + 999) / 1000;
        let prev = if timer.running() {
            pomodoro::clock_label((secs + 1) * 1000)
        } else {
            clock_label.clone()
        };
        let reading = Reading {
            paint,
            background: p.style.background.clone(),
            label: clock_label.clone().into(),
            prev: prev.into(),
            secs,
            countdown: true,
            progress,
            color,
            work: !timer.phase.is_break(),
            dim,
            running: timer.running(),
            area: self.area,
        };
        let style = faces::time_style(face, &reading);
        let status = div()
            .id("pomodoro-phase")
            .text_sm()
            .aria_label(label.clone())
            .child(label)
            .test_support()
            .into_any_element();
        let time = style
            .apply(div().id("pomodoro-time"))
            .flex()
            .items_center()
            .justify_center()
            .when(style.mono && reading.paint.font.is_none(), |d| {
                d.mono_font(cx)
            })
            .map(|d| faces::typeface(d, &reading, cx))
            .text_color(if dim {
                theme.muted_foreground
            } else {
                reading.ink(face, theme.foreground)
            })
            .aria_label(clock_label)
            .child(faces::digits(
                face,
                &reading,
                "pomodoro-flip",
                !reduce_motion,
                cx,
            ))
            .test_support()
            .into_any_element();
        faces::frame(
            face,
            "pomodoro-face",
            &reading,
            status,
            time,
            Some(dots.into_any_element()),
            (flashing && !reduce_motion).then_some(("pomodoro-flash", p.seen_ended)),
            !reduce_motion,
            cx,
        )
        .into_any_element()
    }

    fn backdrop(&self, now: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.pomodoro.read(cx);
        let theme = cx.theme();
        let rest = p.timer.phase.is_break();
        let reading = Reading {
            paint: crate::studio::paint(&p.style, cx),
            background: p.style.background.clone(),
            label: "".into(),
            prev: "".into(),
            secs: 0,
            countdown: true,
            progress: p.timer.progress(now),
            color: if rest { theme.success } else { theme.primary },
            work: !rest,
            dim: false,
            running: p.timer.running(),
            area: self.area,
        };
        faces::backdrop(p.face, &reading, cx)
    }

    fn render_timer(
        &self,
        unlocked: bool,
        now: i64,
        reduce_motion: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (running, fresh, task_id) = {
            let timer = &self.pomodoro.read(cx).timer;
            let fresh = timer.run() == Run::Ready && timer.phase == Phase::Work && timer.done == 0;
            (timer.running(), fresh, timer.task_id.clone())
        };
        let task_title = task_id
            .as_deref()
            .and_then(|id| db::shared(cx).read(cx).store.task(id).ok().map(|t| t.title));
        let task = button("pomodoro-task")
            .icon(app_icon("list-todo"))
            .label(match (&task_title, unlocked) {
                (Some(title), true) => title.clone(),
                _ => say!("タスクなし").to_owned(),
            })
            .tooltip(say!("タスクを選ぶ"))
            .ghost()
            .small()
            .disabled(!unlocked)
            .on_click(cx.listener(|this, _, window, cx| this.show(Page::Tasks, window, cx)));
        let tool = |id: &'static str, icon: &str, tip: &'static str| {
            button(id).icon(app_icon(icon)).tooltip(tip).ghost()
        };
        let controls =
            row()
                .gap_3()
                .items_center()
                .child(feel::gloss_when(
                    !fresh,
                    tool("pomodoro-stop", "square", say!("停止"))
                        .disabled(fresh)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pomodoro.update(cx, |p, cx| p.act(Op::Stop, cx))
                        })),
                ))
                .child(feel::gloss_round(
                    button("pomodoro-toggle")
                        .icon(app_icon(if running { "pause" } else { "play" }))
                        .accessibility_label(if running {
                            say!("一時停止")
                        } else {
                            say!("開始")
                        })
                        .tooltip(if running {
                            say!("一時停止（Space）")
                        } else {
                            say!("開始（Space）")
                        })
                        .large()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pomodoro.update(cx, |p, cx| p.toggle(cx))
                        })),
                ))
                .child(feel::gloss(
                    tool("pomodoro-skip", "skip-forward", say!("次の段へ")).on_click(cx.listener(
                        |this, _, _, cx| this.pomodoro.update(cx, |p, cx| p.act(Op::Skip, cx)),
                    )),
                ));
        let media = malakt_media::supported()
            .then(|| self.render_music(cx))
            .flatten();
        col()
            .key_context("PomodoroTimer")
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
            .child(div().max_w_full().child(task))
            .child(controls)
            .children(media)
            .into_any_element()
    }

    fn render_music(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let music = crate::now_playing::shared(cx);
        let (track, error) = {
            let m = music.read(cx);
            (m.track.clone(), m.error.clone())
        };
        let reads_tracks = cx.global::<crate::now_playing::TrackReading>().0;
        if track.is_none() && error.is_none() && reads_tracks {
            return None;
        }
        let send = |command: Command| {
            cx.listener(move |this: &mut Self, _, _, cx| {
                this.pomodoro.update(cx, |p, cx| p.send_media(command, cx))
            })
        };
        let tool = |id: &'static str, icon: &str, tip: &'static str| {
            button(id)
                .icon(app_icon(icon))
                .tooltip(tip)
                .ghost()
                .xsmall()
        };
        let toggle = match &track {
            Some(t) if t.playing => ("pause", say!("再生中の音楽を一時停止")),
            Some(_) => ("play", say!("再生中の音楽を再生")),
            None => ("music", say!("再生中の音楽を再生 / 一時停止")),
        };
        let buttons = row()
            .flex_none()
            .gap_1()
            .text_color(theme.muted_foreground)
            .child(
                tool("media-previous", "skip-back", say!("前の曲"))
                    .on_click(send(Command::Previous)),
            )
            .child(
                tool("media-toggle", toggle.0, toggle.1)
                    .accessibility_label(toggle.1)
                    .on_click(send(Command::Toggle)),
            )
            .child(
                tool("media-next", "skip-forward", say!("次の曲")).on_click(send(Command::Next)),
            );
        let Some(track) = track else {
            let column = col()
                .items_center()
                .gap_1()
                .child(buttons)
                .children(error.map(|text| {
                    div()
                        .id("now-playing-error")
                        .test_support()
                        .aria_label(text.clone())
                        .max_w_full()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(text)
                }));
            return Some(column.into_any_element());
        };
        let art = px(40.);
        let artwork = match track.artwork.clone() {
            Some(image) => img(image)
                .size(art)
                .rounded(px(4.))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size(art)
                .flex_none()
                .rounded(px(4.))
                .bg(theme.muted)
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.muted_foreground)
                .child(app_icon("music"))
                .into_any_element(),
        };
        let sub = [track.artist.as_ref(), track.album.as_ref()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("　");
        let song = row()
            .id("now-playing")
            .test_support()
            .w_full()
            .max_w(px(320.))
            .gap_2()
            .child(div().flex_none().child(artwork))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id("now-playing-title")
                            .test_support()
                            .aria_label(track.title.clone())
                            .text_sm()
                            .truncate()
                            .child(track.title.clone()),
                    )
                    .when(!sub.is_empty(), |this| {
                        this.child(
                            div()
                                .id("now-playing-artist")
                                .test_support()
                                .aria_label(sub.clone())
                                .text_xs()
                                .truncate()
                                .text_color(theme.muted_foreground)
                                .child(sub),
                        )
                    }),
            )
            .child(buttons);
        Some(song.into_any_element())
    }

    fn render_tasks(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let current = self.pomodoro.read(cx).timer.task_id.clone();
        let entry = |id: ElementId, title: SharedString, chosen: bool, muted: bool| {
            row()
                .id(id)
                .w_full()
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded(feel::md())
                .cursor_pointer()
                .text_sm()
                .when(muted, |d| d.text_color(theme.muted_foreground))
                .when(chosen, |d| feel::selected(d, theme.accent, cx))
                .hover(|s| s.bg(theme.secondary_hover))
                .aria_label(title.clone())
                .child(div().flex_1().min_w_0().truncate().child(title))
                .when(chosen, |d| d.child(app_icon("check").small()))
        };
        let mut list = col().id("pomodoro-tasks").gap_0p5().child(
            entry(
                "pomodoro-no-task".into(),
                say!("タスクなし").into(),
                current.is_none(),
                true,
            )
            .on_click(cx.listener(|this, _, window, cx| this.pick(None, window, cx)))
            .test_support(),
        );
        for (i, task) in self.found.iter().enumerate() {
            let id = task.id.clone();
            list = list.child(
                entry(
                    ("pomodoro-pick", i).into(),
                    task.title.clone().into(),
                    current.as_deref() == Some(task.id.as_str()),
                    false,
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.pick(Some(id.clone()), window, cx)),
                )
                .test_support(),
            );
        }
        col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .p_2()
            .child(
                Input::new(&self.search)
                    .id("pomodoro-search")
                    .aria_label(say!("タスクを検索"))
                    .small(),
            )
            .child(
                div()
                    .id("pomodoro-tasks-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(list),
            )
            .into_any_element()
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let settings = self.pomodoro.read(cx).settings;
        let line = |label: &'static str| {
            row()
                .w_full()
                .gap_2()
                .items_center()
                .min_h(px(28.))
                .child(div().flex_1().min_w_0().text_sm().child(label))
        };
        let stepper = |id: &'static str,
                       value: u32,
                       shown: String,
                       jump: u32,
                       min: u32,
                       max: u32,
                       set: fn(&mut Settings, u32),
                       cx: &mut Context<Self>| {
            let step = |value: u32, up: bool| -> u32 {
                let by = if value < jump || (value == jump && !up) {
                    1
                } else {
                    jump
                };
                if up {
                    (value + by).min(max)
                } else {
                    value.saturating_sub(by).max(min)
                }
            };
            let (down, up) = (step(value, false), step(value, true));
            row()
                .gap_1()
                .items_center()
                .child(
                    button(SharedString::from(format!("{id}-down")))
                        .icon(app_icon("minus"))
                        .tooltip(say!("減らす"))
                        .ghost()
                        .xsmall()
                        .disabled(value <= min)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.edit(cx, |s| set(s, down))),
                        ),
                )
                .child(
                    div()
                        .id(id)
                        .w(px(52.))
                        .text_center()
                        .text_sm()
                        .child(shown)
                        .test_support(),
                )
                .child(
                    button(SharedString::from(format!("{id}-up")))
                        .icon(app_icon("plus"))
                        .tooltip(say!("増やす"))
                        .ghost()
                        .xsmall()
                        .disabled(value >= max)
                        .on_click(cx.listener(move |this, _, _, cx| this.edit(cx, |s| set(s, up)))),
                )
        };
        let (min, max) = (pomodoro::MIN_MINUTES, pomodoro::MAX_MINUTES);
        let media_row = |id: &'static str,
                         current: Media,
                         set: fn(&mut Settings, Media),
                         cx: &mut Context<Self>| {
            row().gap_1().children(Media::ALL.into_iter().map(|m| {
                crate::render::chip((id, m as usize), m.label(), m == current, cx)
                    .on_click(cx.listener(move |this, _, _, cx| this.edit(cx, |s| set(s, m))))
                    .test_support()
            }))
        };
        let mut list = col()
            .id("pomodoro-settings-list")
            .gap_2()
            .child(line(say!("作業")).child(stepper(
                "pomodoro-work",
                settings.work,
                format!("{} {}", settings.work, say!("分")),
                5,
                min,
                max,
                |s, v| s.work = v,
                cx,
            )))
            .child(line(say!("休憩")).child(stepper(
                "pomodoro-short",
                settings.short_break,
                format!("{} {}", settings.short_break, say!("分")),
                5,
                min,
                max,
                |s, v| s.short_break = v,
                cx,
            )))
            .child(line(say!("長い休憩")).child(stepper(
                "pomodoro-long",
                settings.long_break,
                format!("{} {}", settings.long_break, say!("分")),
                5,
                min,
                max,
                |s, v| s.long_break = v,
                cx,
            )))
            .child(line(say!("長い休憩までの回数")).child(stepper(
                "pomodoro-rounds-count",
                settings.rounds,
                say!("{n} 回", n = settings.rounds),
                1,
                pomodoro::MIN_ROUNDS,
                pomodoro::MAX_ROUNDS,
                |s, v| s.rounds = v,
                cx,
            )))
            .child(
                line(say!("休憩を自動で始める")).child(
                    Switch::new("pomodoro-auto-break")
                        .checked(settings.auto_break)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            let on = *on;
                            this.edit(cx, |s| s.auto_break = on)
                        })),
                ),
            );
        if malakt_media::supported() {
            list = list
                .child(div().h(gpui_kit::px(1.)).bg(theme.border))
                .child(line(say!("作業を始めたときの音楽")))
                .child(media_row(
                    "pomodoro-work-media",
                    settings.work_media,
                    |s, m| s.work_media = m,
                    cx,
                ))
                .child(line(say!("休憩を始めたときの音楽")))
                .child(media_row(
                    "pomodoro-break-media",
                    settings.break_media,
                    |s, m| s.break_media = m,
                    cx,
                ));
        }
        div()
            .id("pomodoro-settings-scroll")
            .track_focus(&self.page_focus)
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p_3()
            .child(list)
            .into_any_element()
    }
}

impl BarHold for PomodoroView {
    fn bar_pressed(&mut self) -> &mut bool {
        &mut self.bar_pressed
    }
}

impl Render for PomodoroView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let unlocked = db::shared(cx).read(cx).unlocked;
        if !unlocked && self.page != Page::Timer {
            self.page = Page::Timer;
        }
        let now = malakt_core::now_ms();
        let reduce_motion = cx.reduce_motion();
        let (error, flashing) = {
            let p = self.pomodoro.read(cx);
            (
                p.error.clone(),
                p.flashed.is_some_and(|at| at.elapsed() < FLASH),
            )
        };
        if flashing {
            window.request_animation_frame();
        }
        let view = window.viewport_size();
        self.area = size(view.width - px(24.), (view.height - px(164.)).max(px(120.)));
        let body = match self.page {
            Page::Timer => self.render_timer(unlocked, now, reduce_motion, cx),
            Page::Tasks => self.render_tasks(cx),
            Page::Settings => self.render_settings(cx),
        };
        let bar = self
            .render_bar(unlocked, window, cx)
            .right_menu(|menu, window, cx| {
                crate::render::window_menu(menu, None, None, window, cx)
            });
        div()
            .id("pomodoro")
            .key_context("Pomodoro")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(cx.listener(|this, _: &TogglePomodoro, _, cx| {
                this.pomodoro.update(cx, |p, cx| p.toggle(cx))
            }))
            .on_action(cx.listener(|this, _: &ClosePomodoroPage, window, cx| {
                if this.page != Page::Timer {
                    this.show(Page::Timer, window, cx);
                } else if this.pomodoro.read(cx).error.is_some() {
                    this.pomodoro.update(cx, |p, cx| {
                        p.error = None;
                        cx.notify()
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
            .child(crate::autoscroll::layer(window, cx))
            .child(db::input_watcher())
            .child(bar)
            .children(error.map(|error| {
                clock::error_row("pomodoro", error, cx, |this, cx| {
                    this.pomodoro.update(cx, |p, cx| {
                        p.error = None;
                        cx.notify()
                    })
                })
            }))
            .child(body)
            .children(crate::keys_help::overlay(window, cx))
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::media_step;
    use malakt_core::pomodoro::{Media, Settings, Timer};
    use malakt_media::Command;

    #[test]
    fn 段の始まりと終わりに送る操作() {
        let s = Settings {
            work_media: Media::Play,
            break_media: Media::Pause,
            ..Settings::default()
        };
        let ready = Timer::new(&s);
        let mut running = ready.clone();
        running.start(0);
        assert_eq!(media_step(&ready, &running, &s, 0), Some(Command::Play));
        let mut paused = running.clone();
        paused.pause(1000);
        assert_eq!(
            media_step(&running, &paused, &s, 1000),
            Some(Command::Pause)
        );
        let mut ended = running.clone();
        ended.advance(&s, 25 * 60_000);
        assert_eq!(
            media_step(&running, &ended, &s, 25 * 60_000),
            Some(Command::Pause)
        );
        assert_eq!(media_step(&running, &ended, &s, 3 * 3_600_000), None);
        let none = Settings::default();
        assert_eq!(media_step(&ready, &running, &none, 0), None);
        assert_eq!(media_step(&running, &paused, &none, 0), None);
        assert_eq!(media_step(&running, &ended, &none, 25 * 60_000), None);
    }
}
