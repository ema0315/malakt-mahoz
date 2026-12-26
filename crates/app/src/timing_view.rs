use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::act::Act;
use malakt_core::estimate::elapsed_label;
use malakt_core::timing::{self, Basis, EndBasis, Period, Span, StartBasis, Stats};
use malakt_core::{view, Id, Scope, Task};
use malakt_words::say;

use crate::feel;
use crate::press::button;
use crate::render::{app_icon, chip, col, px, row, Framed};
use crate::state::{MainView, Modal};

const TIMING_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Default)]
pub struct StatsView {
    pub scope: Option<Id>,
    pub report: timing::Report,
}

type OnBasis = std::rc::Rc<dyn Fn(&mut MainView, Option<Basis>, &mut Context<MainView>)>;

fn estimate_meter(task: &Task, span: &Span, cx: &App) -> Option<AnyElement> {
    let est = task.estimate?.total_ms();
    if est <= 0 {
        return None;
    }
    let theme = cx.theme();
    let elapsed = span.ms().max(0);
    let percent = elapsed.saturating_mul(100) / est;
    let tip = say!(
        "予想工数 {estimate} に対して {elapsed}（{percent}%）",
        estimate = elapsed_label(est),
        elapsed = elapsed_label(elapsed),
        percent
    );
    let track = row()
        .w_full()
        .h(px(6.))
        .gap(px(2.))
        .rounded(px(3.))
        .overflow_hidden()
        .bg(theme.secondary);
    let track = if elapsed > est {
        track
            .child(
                div()
                    .h_full()
                    .w(relative(est as f32 / elapsed as f32))
                    .bg(theme.success),
            )
            .child(div().h_full().flex_1().bg(theme.danger))
    } else {
        track.child(
            div()
                .h_full()
                .w(relative(elapsed as f32 / est as f32))
                .bg(theme.success),
        )
    };
    Some(
        div()
            .id("elapsed-meter")
            .w_full()
            .max_w(px(260.))
            .px_2()
            .py_0p5()
            .child(track)
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            })
            .test_support()
            .into_any_element(),
    )
}

fn pr_line(task: &Task, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let text = timing::pr_text(task, &|url| malakt_ai::link::shown(url).label);
    div()
        .id("elapsed-pr")
        .px_2()
        .text_xs()
        .text_color(muted)
        .child(text)
        .test_support()
        .into_any_element()
}

impl MainView {
    pub(crate) fn elapsed_cell(&self, task: &Task, ix: usize, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let Some(span) = self.task_span(task) else {
            return div().into_any_element();
        };
        let over = timing::over_estimate(task, Some(span));
        let tip = span.tip();
        div()
            .id(("elapsed", ix))
            .flex()
            .items_center()
            .gap_1()
            .text_sm()
            .when(over, |d| d.text_color(theme.danger))
            .when(!over && span.running, |d| {
                d.text_color(theme.muted_foreground)
            })
            .when(span.running, |d| d.child(app_icon("timer").xsmall()))
            .child(div().truncate().child(elapsed_label(span.ms())))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            })
            .test_support()
            .into_any_element()
    }

    pub(crate) fn elapsed_property(&self, task: &Task, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let basis = self.task_basis(task);
        let span = self.task_span(task);
        let mut value = row()
            .min_w_0()
            .flex_wrap()
            .gap_x_2()
            .items_center()
            .text_sm();
        match &span {
            Some(span) => {
                let over = timing::over_estimate(task, Some(*span));
                value = value
                    .when(span.running, |d| {
                        d.child(app_icon("timer").small().text_color(theme.muted_foreground))
                    })
                    .child(
                        div()
                            .id("elapsed-value")
                            .when(over, |d| d.text_color(theme.danger))
                            .child(elapsed_label(span.ms()))
                            .test_support(),
                    )
                    .when_some(timing::diff_text(task, span), |d, (text, over)| {
                        d.child(
                            div()
                                .id("elapsed-diff")
                                .text_xs()
                                .px_1p5()
                                .rounded(feel::md())
                                .when(over, |d| {
                                    d.bg(theme.danger.opacity(0.12)).text_color(theme.danger)
                                })
                                .when(!over, |d| {
                                    d.bg(theme.secondary).text_color(theme.muted_foreground)
                                })
                                .child(text)
                                .test_support(),
                        )
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(span.text()),
                    );
            }
            None => {
                value = value.child(div().text_color(theme.muted_foreground).child("—"));
            }
        }
        let id = task.id.clone();
        let own = task.time_basis;
        let standard = self.workspace_or_standard(task.workspace_id.as_deref());
        let view = cx.entity().downgrade();
        let on: OnBasis = std::rc::Rc::new(move |this, basis, cx| {
            let act = Act::TaskBasis {
                id: id.clone(),
                value: basis.map(|b| b.code()),
            };
            this.act(act, cx);
            let uses_pr = this
                .db
                .read(cx)
                .store
                .task(&id)
                .is_ok_and(|t| this.task_basis(&t).uses_pr());
            if uses_pr {
                crate::pr_times::read_now(Some(id.clone()), cx);
            }
        });
        let uses_pr = basis.uses_pr();
        let pr_line = uses_pr.then(|| pr_line(task, cx));
        let reread = task.id.clone();
        let muted = theme.muted_foreground;
        let meter = span
            .as_ref()
            .and_then(|span| estimate_meter(task, span, cx));
        col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .items_start()
            .child(
                div().min_w_0().max_w_full().child(
                    button("elapsed-basis")
                        .ghost()
                        .small()
                        .h_auto()
                        .min_h_6()
                        .max_w_full()
                        .py_0p5()
                        .justify_start()
                        .tooltip(say!("所要時間の基準: {basis}", basis = basis.label()))
                        .child(
                            row().min_w_0().gap_2().child(value).child(
                                app_icon("chevron-down")
                                    .small()
                                    .flex_none()
                                    .text_color(muted),
                            ),
                        )
                        .pop_menu(move |menu, _, _| {
                            let menu = basis_items(
                                menu,
                                &view,
                                own,
                                standard,
                                say!("標準に合わせる"),
                                on.clone(),
                            );
                            if !uses_pr {
                                return menu;
                            }
                            let id = reread.clone();
                            menu.separator().item(
                                PopupMenuItem::new(say!("PR の時刻を読み直す"))
                                    .icon(app_icon("refresh-cw"))
                                    .on_click(move |_, _, cx| {
                                        crate::pr_times::read_now(Some(id.clone()), cx)
                                    }),
                            )
                        }),
                ),
            )
            .children(pr_line)
            .children(meter)
            .into_any_element()
    }

    pub(crate) fn workspace_or_standard(&self, workspace_id: Option<&str>) -> Basis {
        workspace_id
            .and_then(|id| timing::workspace_basis(&self.workspaces, id))
            .unwrap_or(self.time_standard)
    }

    pub(crate) fn set_time_standard(&mut self, basis: Basis, cx: &mut Context<Self>) {
        self.write(cx, |s| s.set_time_basis_standard(basis));
        self.reload(cx);
        if basis.uses_pr() {
            crate::pr_times::read_now(None, cx);
        }
    }

    pub(crate) fn set_workspace_basis(
        &mut self,
        id: &str,
        basis: Option<Basis>,
        cx: &mut Context<Self>,
    ) {
        let act = Act::WorkspaceBasis {
            id: id.to_owned(),
            value: basis.map(|b| b.code()),
        };
        self.act(act, cx);
        self.reload(cx);
        if basis.is_some_and(|b| b.uses_pr()) {
            crate::pr_times::read_now(None, cx);
        }
    }

    pub(crate) fn basis_button(
        &self,
        id: &'static str,
        workspace: Option<&str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let view = cx.entity().downgrade();
        let (current, standard, reset, on): (Option<Basis>, Basis, &'static str, OnBasis) =
            match workspace {
                Some(ws) => {
                    let own = self
                        .workspaces
                        .iter()
                        .find(|w| w.id == ws)
                        .and_then(|w| w.time_basis);
                    let parent = self
                        .workspaces
                        .iter()
                        .find(|w| w.id == ws)
                        .and_then(|w| w.parent_id.as_deref())
                        .and_then(|p| timing::workspace_basis(&self.workspaces, p));
                    let ws = ws.to_owned();
                    (
                        own,
                        parent.unwrap_or(self.time_standard),
                        if parent.is_some() {
                            say!("親のワークスペースに合わせる")
                        } else {
                            say!("標準に合わせる")
                        },
                        std::rc::Rc::new(
                            move |this: &mut MainView, basis, cx: &mut Context<MainView>| {
                                this.set_workspace_basis(&ws, basis, cx)
                            },
                        ),
                    )
                }
                None => (
                    Some(self.time_standard),
                    self.time_standard,
                    "",
                    std::rc::Rc::new(
                        |this: &mut MainView, basis: Option<Basis>, cx: &mut Context<MainView>| {
                            this.set_time_standard(basis.unwrap_or_default(), cx)
                        },
                    ),
                ),
            };
        let shown = current.unwrap_or(standard);
        button(id)
            .outline()
            .small()
            .max_w_full()
            .tooltip(say!("所要時間の基準"))
            .child(
                row()
                    .min_w_0()
                    .gap_2()
                    .child(app_icon("timer").small().flex_none().text_color(muted))
                    .child(div().min_w_0().truncate().child(shown.label()))
                    .child(
                        app_icon("chevron-down")
                            .small()
                            .flex_none()
                            .text_color(muted),
                    ),
            )
            .pop_menu(move |menu, _, _| {
                basis_items(menu, &view, current, standard, reset, on.clone())
            })
    }

    pub(crate) fn open_stats(&mut self, scope: Option<Id>, cx: &mut Context<Self>) {
        self.modal = Modal::Stats(scope);
        self.stats_period = self.stats_prefs(cx).period;
        self.refresh_stats(cx);
        cx.notify();
    }

    pub(crate) fn set_stats_period(&mut self, period: Period, cx: &mut Context<Self>) {
        self.stats_period = period;
        self.refresh_stats(cx);
        cx.notify();
    }

    pub(crate) fn start_timing_clock(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TIMING_EVERY).await;
            if this.update(cx, |v, cx| v.tick_timing(cx)).is_err() {
                break;
            }
        })
        .detach();
    }

    fn tick_timing(&mut self, cx: &mut Context<Self>) {
        if self.query.time.is_some() || self.query.sort == view::Sort::Elapsed {
            self.refilter();
        }
        if matches!(self.modal, Modal::Stats(_)) {
            self.refresh_stats(cx);
        }
        cx.notify();
    }

    pub(crate) fn refresh_stats(&mut self, cx: &App) {
        let Modal::Stats(scope) = &self.modal else {
            self.stats_view = None;
            return;
        };
        let scope = scope.clone();
        let store = &self.db.read(cx).store;
        let tasks = match &scope {
            Some(id) => store.listed_tasks(id.as_str()),
            None => store.listed_tasks(Scope::All),
        };
        let tasks = match tasks {
            Ok(tasks) => tasks,
            Err(e) => {
                self.error = Some(say!("統計を出すタスクを読めませんでした: {e}", e).into());
                self.stats_view = None;
                return;
            }
        };
        self.stats_view = Some(StatsView {
            report: timing::report(
                &tasks,
                &timing::Survey {
                    scope: scope.as_deref(),
                    workspaces: &self.workspaces,
                    standard: self.time_standard,
                    me: self.self_id.as_deref(),
                    now: malakt_core::now_ms(),
                    period: self.stats_period,
                    week: self.stats_prefs(cx).week,
                },
                &|id| self.person_name(id).to_string(),
            ),
            scope,
        });
    }

    #[inline(never)]
    pub(crate) fn stats_dialog(&self, scope: Option<&str>, cx: &mut Context<Self>) -> Div {
        let title = match scope {
            Some(id) => say!("「{name}」の統計", name = self.workspace_name(Some(id))),
            None => say!("すべてのタスクの統計").to_owned(),
        };
        let body = col().flex_1().min_h_0().child(
            div()
                .id("stats-scroll")
                .flex_1()
                .min_h_0()
                .child(self.render_stats(cx).pr_3().pb_1())
                .overflow_y_scrollbar(),
        );
        self.dialog_sized("dialog", px(760.), Some(px(860.)), title, body, cx)
    }

    #[inline(never)]
    pub(crate) fn workspace_basis_setting(&self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        col()
            .gap_1()
            .child(div().text_sm().child(say!("所要時間の基準")))
            .child(
                div()
                    .flex()
                    .child(self.basis_button("ws-time-basis", Some(id), cx)),
            )
            .into_any_element()
    }

    pub(crate) fn render_stats(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let Some(stats) = &self.stats_view else {
            return col();
        };
        let mut periods = row().gap_1().flex_wrap();
        for (ix, period) in Period::ALL.into_iter().enumerate() {
            periods =
                periods.child(
                    chip(
                        ("stats-period", ix),
                        period.label(),
                        self.stats_period == period,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_stats_period(period, cx)
                    }))
                    .test_support(),
                );
        }
        let s = &stats.report.total;
        let ms = |v: Option<i64>| v.map(elapsed_label).unwrap_or_else(|| "—".into());
        let tile = |id: &'static str, label: &'static str, value: String, note: Option<String>| {
            col()
                .id(id)
                .flex_1()
                .min_w(px(120.))
                .gap_0p5()
                .p_3()
                .rounded(feel::md())
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(div().text_xl().child(value))
                .when_some(note, |d, note| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(note),
                    )
                })
                .test_support()
        };
        let within = match s.within_percent() {
            Some(p) => format!("{p}%"),
            None => "—".into(),
        };
        let actual = match s.actual_percent() {
            Some(p) => format!("{p}%"),
            None => "—".into(),
        };
        let tiles = col()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .items_stretch()
                    .child(tile(
                        "stats-done",
                        say!("完了"),
                        say!("{n} 件"; "stats", n = s.done),
                        None,
                    ))
                    .child(tile("stats-mean", say!("平均"), ms(s.mean_ms), None))
                    .child(tile("stats-median", say!("中央値"), ms(s.median_ms), None))
                    .child(tile(
                        "stats-total",
                        say!("合計"),
                        if s.done > 0 {
                            elapsed_label(s.total_ms)
                        } else {
                            "—".into()
                        },
                        s.longest_ms
                            .map(|l| say!("最長 {time}", time = elapsed_label(l))),
                    )),
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .items_stretch()
                    .child(tile(
                        "stats-within",
                        say!("予想工数に収まった"),
                        within,
                        (s.estimated > 0)
                            .then(|| say!("{part} / {n} 件", part = s.within, n = s.estimated)),
                    ))
                    .child(tile(
                        "stats-ratio",
                        say!("予想工数に対する所要時間"),
                        actual,
                        (s.estimated > 0).then(|| {
                            format!(
                                "{} / {}",
                                elapsed_label(s.estimated_actual_ms),
                                elapsed_label(s.estimated_ms)
                            )
                        }),
                    ))
                    .child(tile(
                        "stats-open",
                        say!("未完了の予想工数"),
                        if s.open_estimated > 0 {
                            elapsed_label(s.open_estimate_ms)
                        } else {
                            "—".into()
                        },
                        Some(say!("{part} / {n} 件", part = s.open_estimated, n = s.open)),
                    ))
                    .child(tile(
                        "stats-over",
                        say!("予想工数を超えて進行中"),
                        say!("{n} 件"; "stats", n = s.open_over),
                        None,
                    )),
            );
        let table = |id: &'static str, head: &'static str, rows: &[(String, Stats)]| {
            let cell = |w: f32| div().w(px(w)).flex_none().text_right();
            let line = |a: Div, b: String, c: String, d: String, e: String| {
                row()
                    .gap_2()
                    .py_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .text_sm()
                    .child(a.flex_1().min_w_0().truncate())
                    .child(cell(56.).child(b))
                    .child(cell(96.).child(c))
                    .child(cell(96.).child(d))
                    .child(cell(88.).child(e))
            };
            let mut list = col().id(id).child(
                line(
                    div().child(head),
                    say!("完了").into(),
                    say!("平均").into(),
                    say!("中央値").into(),
                    say!("予想内").into(),
                )
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(theme.muted_foreground),
            );
            for (name, s) in rows {
                list = list.child(line(
                    div().child(name.clone()),
                    s.done.to_string(),
                    ms(s.mean_ms),
                    ms(s.median_ms),
                    match s.within_percent() {
                        Some(p) => format!("{p}%"),
                        None => "—".into(),
                    },
                ));
            }
            list.test_support()
        };
        let scope = stats.scope.clone();
        col()
            .gap_4()
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(div().flex_1().child(periods))
                    .child(self.basis_button("stats-basis", scope.as_deref(), cx)),
            )
            .child(tiles)
            .when(stats.report.total.done > 0, |d| {
                d.child(charts(&stats.report.charts, cx))
            })
            .when(!stats.report.people.is_empty(), |d| {
                d.child(table("stats-people", say!("担当"), &stats.report.people))
            })
            .when(!stats.report.groups.is_empty(), |d| {
                d.child(table(
                    "stats-groups",
                    say!("ワークスペース"),
                    &stats.report.groups,
                ))
            })
    }

    pub(crate) fn stats_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let scope = self.current_workspace().map(str::to_owned);
        feel::gloss(
            button("open-stats")
                .icon(app_icon("chart-column"))
                .tooltip(say!("統計"))
                .framed(cx)
                .on_click(cx.listener(move |this, _, _, cx| this.open_stats(scope.clone(), cx))),
        )
    }
}

fn basis_items(
    mut menu: PopupMenu,
    view: &WeakEntity<MainView>,
    current: Option<Basis>,
    standard: Basis,
    reset: &'static str,
    on: OnBasis,
) -> PopupMenu {
    let pick = |basis: Option<Basis>| {
        let view = view.clone();
        let on = on.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| on(this, basis, cx));
        }
    };
    if !reset.is_empty() {
        menu = menu
            .item(
                PopupMenuItem::new(say!("{reset}（{basis}）", reset, basis = standard.label()))
                    .checked(current.is_none())
                    .on_click(pick(None)),
            )
            .separator();
    }
    let shown = current.unwrap_or(standard);
    menu = menu.label(say!("開始"));
    for start in StartBasis::ALL {
        let next = Basis::new(start, shown.end);
        menu = menu.item(
            PopupMenuItem::new(start.label())
                .checked(current.is_some() && shown.start == start)
                .on_click(pick(Some(next))),
        );
    }
    menu = menu.separator().label(say!("完了"));
    for end in EndBasis::ALL {
        let next = Basis::new(shown.start, end);
        menu = menu.item(
            PopupMenuItem::new(end.label())
                .checked(current.is_some() && shown.end == end)
                .on_click(pick(Some(next))),
        );
    }
    menu
}

#[inline(never)]
fn charts(charts: &timing::Charts, cx: &App) -> AnyElement {
    use crate::stats_chart::{bar_chart, legend};
    col()
        .id("stats-charts")
        .gap_3()
        .child(legend(cx))
        .child(bar_chart(
            "stats-trend",
            say!("終わった数の推移"),
            &charts.trend,
            cx,
        ))
        .child(
            row()
                .gap_6()
                .flex_wrap()
                .child(bar_chart(
                    "stats-spread",
                    say!("所要時間の分布"),
                    &charts.spread,
                    cx,
                ))
                .child(bar_chart(
                    "stats-ratio",
                    say!("予想工数との比"),
                    &charts.ratio,
                    cx,
                )),
        )
        .test_support()
        .into_any_element()
}
