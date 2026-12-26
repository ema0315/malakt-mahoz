use gpui_kit::base::{Disableable, TestSupportExt};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::prefs::{
    StatsPref, StatsPrefs, TaskPref, TaskPrefs, WorkspacePref, WorkspacePrefs,
};
use malakt_core::Id;
use malakt_words::say;

use gpui_kit::component::switch::Switch;
use malakt_core::view;

use crate::feel::{self, Lit, Sunk};
use crate::press::{button, Unpressed};
use crate::render::{app_icon, chip, col, on_off, px, row, Setting, SettingKey, CONTROL_WIDTH};
use crate::state::{build_tree, CustomizeSection as Section, MainView, Nav, SubModal};

pub(crate) fn settings(list: impl Fn(&[&str]) -> String) -> Vec<Setting> {
    vec![
        Setting::new(
            Section::NewTask,
            SettingKey::TaskStatus,
            say!("状態"),
            None,
            list(&[
                say!("タスク"),
                say!("新しいタスク"),
                say!("追加"),
                say!("状態"),
                say!("未着手"),
                say!("進行中"),
                say!("標準"),
            ]),
        ),
        Setting::new(
            Section::NewTask,
            SettingKey::TaskPriority,
            say!("優先度"),
            None,
            list(&[
                say!("タスク"),
                say!("新しいタスク"),
                say!("追加"),
                say!("優先度"),
                say!("高"),
                say!("中"),
                say!("低"),
            ]),
        ),
        Setting::new(
            Section::NewTask,
            SettingKey::TaskAssignee,
            say!("担当"),
            None,
            list(&[
                say!("タスク"),
                say!("新しいタスク"),
                say!("追加"),
                say!("担当"),
                say!("自分"),
            ]),
        ),
        Setting::new(
            Section::NewTask,
            SettingKey::TaskDue,
            say!("期限"),
            None,
            list(&[
                say!("タスク"),
                say!("新しいタスク"),
                say!("追加"),
                say!("期限"),
                say!("今日"),
                say!("明日"),
                say!("1 週間後"),
            ]),
        ),
        Setting::new(
            Section::NewTask,
            SettingKey::TaskWorkspace,
            say!("ワークスペース"),
            Some(say!("ホーム・すべてのタスクで追加したとき")),
            list(&[
                say!("タスク"),
                say!("新しいタスク"),
                say!("追加"),
                say!("ワークスペース"),
                say!("未所属"),
                say!("ホーム"),
            ]),
        ),
        Setting::new(
            Section::NewTask,
            SettingKey::TaskRemember,
            say!("追加行の記憶"),
            Some(say!("前に選んだ状態・優先度・担当")),
            list(&[say!("タスク"), say!("追加行"), say!("覚える"), say!("記憶")]),
        ),
        Setting::new(
            Section::TaskDone,
            SettingKey::TaskAllDone,
            say!("担当者全員の完了"),
            None,
            list(&[
                say!("タスク"),
                say!("完了"),
                say!("担当者"),
                say!("全員"),
                say!("自分の分"),
            ]),
        ),
        Setting::new(
            Section::TaskList,
            SettingKey::DueFormat,
            say!("期限の表示"),
            Some(say!("一覧の期限の出し方")),
            list(&[
                say!("期限"),
                say!("開始"),
                say!("日付"),
                say!("相対"),
                say!("あと"),
                say!("残り"),
            ]),
        ),
        Setting::new(
            Section::Stats,
            SettingKey::TimeBasis,
            say!("所要時間の基準"),
            None,
            list(&[
                say!("統計"),
                say!("アナリティクス"),
                say!("所要時間"),
                say!("基準"),
                say!("開始"),
                say!("完了"),
                "PR",
            ]),
        ),
        Setting::new(
            Section::Stats,
            SettingKey::StatsPeriod,
            say!("期間"),
            None,
            list(&[
                say!("統計"),
                say!("アナリティクス"),
                say!("期間"),
                say!("7 日"),
                say!("30 日"),
                say!("90 日"),
                say!("1 年"),
            ]),
        ),
        Setting::new(
            Section::Stats,
            SettingKey::StatsWeek,
            say!("週の区切り"),
            None,
            list(&[
                say!("統計"),
                say!("アナリティクス"),
                say!("週"),
                say!("月曜"),
                say!("日曜"),
                say!("直近 7 日"),
            ]),
        ),
        Setting::new(
            Section::NewWorkspace,
            SettingKey::WorkspaceFirst,
            say!("追加位置"),
            None,
            list(&[
                say!("ワークスペース"),
                say!("新しいワークスペース"),
                say!("追加"),
                say!("位置"),
                say!("先頭"),
                say!("末尾"),
            ]),
        ),
        Setting::new(
            Section::NewWorkspace,
            SettingKey::WorkspaceAiIcon,
            say!("アイコンの自動選択"),
            Some(say!("名前から AI が選ぶ")),
            list(&[say!("ワークスペース"), say!("アイコン"), "AI", say!("自動")]),
        ),
        Setting::new(
            Section::EachWorkspace,
            SettingKey::WorkspaceSettings,
            say!("基準日と既定値"),
            None,
            list(&[
                say!("ワークスペース"),
                say!("設定"),
                say!("基準日"),
                say!("既定値"),
                say!("ターミナル"),
            ]),
        ),
    ]
}

fn reset(id: &'static str, shown: bool) -> Unpressed {
    button(id)
        .icon(app_icon("rotate-ccw"))
        .ghost()
        .small()
        .tooltip(say!("標準に戻す"))
        .when(!shown, |b| b.invisible().disabled(true))
}

fn opener(id: &'static str, text: String, cx: &mut Context<MainView>) -> Stateful<Div> {
    let theme = cx.theme().clone();
    row()
        .id(id)
        .w(CONTROL_WIDTH)
        .min_w_0()
        .max_w_full()
        .h_8()
        .px_3()
        .gap_2()
        .rounded(feel::md())
        .border_1()
        .border_color(theme.input)
        .cursor_pointer()
        .text_sm()
        .lit(theme.accent, cx)
        .sunk(theme.primary.opacity(0.4), cx)
        .child(div().flex_1().truncate().child(text))
        .child(
            app_icon("chevron-right")
                .small()
                .text_color(theme.muted_foreground),
        )
}

fn pref_chips<T: Copy + PartialEq + 'static, const N: usize>(
    id: &'static str,
    choices: [(&'static str, T); N],
    now: T,
    cx: &mut Context<MainView>,
    on_pick: fn(&mut MainView, T, &mut Context<MainView>),
) -> Div {
    row()
        .flex_wrap()
        .justify_end()
        .gap_1()
        .children(choices.into_iter().enumerate().map(|(ix, (label, value))| {
            chip((id, ix), label, now == value, cx)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| on_pick(this, value, cx)))
                .test_support()
        }))
}

impl MainView {
    pub(crate) fn pref_control(&self, key: SettingKey, cx: &mut Context<Self>) -> AnyElement {
        match key {
            SettingKey::TaskStatus => {
                let now = self.task_prefs(cx).status;
                pref_chips(
                    "task-status",
                    malakt_core::prefs::NEW_STATUSES.map(|s| (s.label(), s)),
                    now,
                    cx,
                    |this, s, cx| {
                        this.set_task_pref(malakt_core::prefs::TaskPref::Status(s), cx);
                    },
                )
                .child(reset("task-status-reset", false).placeholder())
                .into_any_element()
            }
            SettingKey::TaskPriority => {
                let now = view::Priority::of(self.task_prefs(cx).priority);
                pref_chips(
                    "task-priority",
                    view::Priority::ALL.map(|p| (p.label(), p)),
                    now,
                    cx,
                    |this, p, cx| {
                        this.set_task_pref(malakt_core::prefs::TaskPref::Priority(p.value()), cx);
                    },
                )
                .child(reset("task-priority-reset", false).placeholder())
                .into_any_element()
            }
            SettingKey::TaskAssignee => {
                use malakt_core::prefs::NewAssignee;
                let now = self.task_prefs(cx).assignee;
                pref_chips(
                    "task-assignee",
                    NewAssignee::ALL.map(|a| (a.label(), a)),
                    now,
                    cx,
                    |this, a, cx| {
                        this.set_task_pref(malakt_core::prefs::TaskPref::Assignee(a), cx);
                    },
                )
                .child(reset("task-assignee-reset", false).placeholder())
                .into_any_element()
            }
            SettingKey::TaskDue => {
                use malakt_core::prefs::NewDue;
                let now = self.task_prefs(cx).due;
                pref_chips(
                    "task-due",
                    NewDue::ALL.map(|d| (d.label(), d)),
                    now,
                    cx,
                    |this, d, cx| {
                        this.set_task_pref(malakt_core::prefs::TaskPref::Due(d), cx);
                    },
                )
                .child(reset("task-due-reset", false).placeholder())
                .into_any_element()
            }
            SettingKey::TaskWorkspace => {
                let chosen = self.task_prefs(cx).workspace_id.is_some();
                row()
                    .gap_1()
                    .child(
                        opener("task-workspace-open", self.task_workspace_label(cx), cx)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.open_workspace_pick(false, cx)
                            }))
                            .test_support(),
                    )
                    .child(reset("task-workspace-reset", chosen).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.set_task_pref(malakt_core::prefs::TaskPref::Workspace(None), cx);
                        },
                    )))
                    .into_any_element()
            }
            SettingKey::TaskRemember => {
                let on = self.task_prefs(cx).remember_quick;
                row()
                    .gap_1()
                    .child(on_off(
                        on,
                        Switch::new("task-remember-switch")
                            .checked(on)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.set_task_pref(
                                    malakt_core::prefs::TaskPref::RememberQuick(*on),
                                    cx,
                                );
                            })),
                        cx,
                    ))
                    .child(reset("task-remember-reset", false).placeholder())
                    .into_any_element()
            }
            SettingKey::TaskAllDone => {
                let now = self.task_prefs(cx).all_done_completes;
                pref_chips(
                    "task-all-done",
                    [(say!("タスクを完了"), true), (say!("変更なし"), false)],
                    now,
                    cx,
                    |this, on, cx| {
                        this.set_task_pref(malakt_core::prefs::TaskPref::AllDoneCompletes(on), cx);
                    },
                )
                .child(reset("task-all-done-reset", false).placeholder())
                .into_any_element()
            }
            SettingKey::TimeBasis => row()
                .gap_1()
                .child(
                    div()
                        .min_w_0()
                        .child(self.basis_button("settings-time-basis", None, cx)),
                )
                .child(reset("time-basis-reset", false).placeholder())
                .into_any_element(),
            SettingKey::StatsPeriod => {
                use malakt_core::timing::Period;
                let now = self.stats_prefs(cx).period;
                pref_chips(
                    "stats-period",
                    Period::ALL.map(|p| (p.label(), p)),
                    now,
                    cx,
                    |this, p, cx| {
                        this.set_stats_pref(malakt_core::prefs::StatsPref::Period(p), cx);
                    },
                )
                .child(reset("stats-period-reset", false).placeholder())
                .into_any_element()
            }
            SettingKey::StatsWeek => {
                use malakt_core::timing::WeekStart;
                let now = self.stats_prefs(cx).week;
                pref_chips(
                    "stats-week",
                    WeekStart::ALL.map(|w| (w.label(), w)),
                    now,
                    cx,
                    |this, w, cx| {
                        this.set_stats_pref(malakt_core::prefs::StatsPref::Week(w), cx);
                    },
                )
                .child(reset("stats-week-reset", false).placeholder())
                .into_any_element()
            }
            SettingKey::WorkspaceFirst => {
                let now = self.workspace_prefs(cx).new_first;
                pref_chips(
                    "workspace-first",
                    [(say!("末尾"), false), (say!("先頭"), true)],
                    now,
                    cx,
                    |this, first, cx| {
                        this.set_workspace_pref(
                            malakt_core::prefs::WorkspacePref::NewFirst(first),
                            cx,
                        );
                    },
                )
                .child(reset("workspace-first-reset", false).placeholder())
                .into_any_element()
            }
            SettingKey::WorkspaceAiIcon => {
                let on = self.workspace_prefs(cx).ai_icon;
                row()
                    .gap_1()
                    .child(on_off(
                        on,
                        Switch::new("workspace-ai-icon-switch")
                            .checked(on)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.set_workspace_pref(
                                    malakt_core::prefs::WorkspacePref::AiIcon(*on),
                                    cx,
                                );
                            })),
                        cx,
                    ))
                    .child(reset("workspace-ai-icon-reset", false).placeholder())
                    .into_any_element()
            }
            SettingKey::WorkspaceSettings => {
                row()
                    .gap_1()
                    .child(
                        opener(
                            "workspace-settings-open",
                            say!("ワークスペースを選択").into(),
                            cx,
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.open_workspace_pick(true, cx)
                        }))
                        .test_support(),
                    )
                    .child(reset("workspace-settings-reset", false).placeholder())
                    .into_any_element()
            }

            _ => unreachable!("prefs_view の設定ではありません"),
        }
    }
    pub fn task_prefs(&self, cx: &App) -> TaskPrefs {
        self.db.read(cx).store.task_prefs().unwrap_or_default()
    }

    pub fn workspace_prefs(&self, cx: &App) -> WorkspacePrefs {
        self.db.read(cx).store.workspace_prefs().unwrap_or_default()
    }

    pub fn stats_prefs(&self, cx: &App) -> StatsPrefs {
        self.db.read(cx).store.stats_prefs().unwrap_or_default()
    }

    pub fn set_task_pref(&mut self, pref: TaskPref, cx: &mut Context<Self>) -> bool {
        let saved = self.write(cx, |s| s.set_task_pref(&pref)).is_some();
        if saved {
            self.reset_quick(cx);
        }
        cx.notify();
        saved
    }

    pub fn set_workspace_pref(&mut self, pref: WorkspacePref, cx: &mut Context<Self>) -> bool {
        let saved = self.write(cx, |s| s.set_workspace_pref(pref)).is_some();
        cx.notify();
        saved
    }

    pub fn set_stats_pref(&mut self, pref: StatsPref, cx: &mut Context<Self>) -> bool {
        let saved = self.write(cx, |s| s.set_stats_pref(pref)).is_some();
        if saved {
            if let StatsPref::Period(period) = pref {
                self.stats_period = period;
            }
            self.refresh_stats(cx);
        }
        cx.notify();
        saved
    }

    pub fn add_target(&self, cx: &App) -> Option<Id> {
        match &self.nav {
            Nav::Workspace(id) => Some(id.clone()),
            Nav::Unfiled => None,
            Nav::Home | Nav::All => self.task_prefs(cx).workspace_id,
        }
    }

    pub(crate) fn task_workspace_label(&self, cx: &App) -> String {
        self.workspace_name(self.task_prefs(cx).workspace_id.as_deref())
            .to_string()
    }

    pub fn open_workspace_pick(&mut self, settings: bool, cx: &mut Context<Self>) {
        self.sub_modal = Some(if settings {
            SubModal::WorkspaceSettingsPick
        } else {
            SubModal::TaskWorkspace
        });
        cx.notify();
    }

    fn pick_workspace(
        &mut self,
        id: Option<Id>,
        settings: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if settings {
            let Some(id) = id else { return };
            self.sub_modal = None;
            self.open_workspace_settings(&id, window, cx);
            return;
        }
        if self.set_task_pref(TaskPref::Workspace(id), cx) {
            self.sub_modal = None;
        }
        cx.notify();
    }

    pub(crate) fn workspace_pick(&self, settings: bool, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let chosen = (!settings).then(|| self.task_prefs(cx).workspace_id);
        let mut items: Vec<(Option<Id>, String, usize)> = Vec::new();
        if !settings {
            items.push((None, say!("未所属").to_owned(), 0));
        }
        for r in build_tree(&self.workspaces, &std::collections::HashSet::new()) {
            let w = &self.workspaces[r.index];
            items.push((Some(w.id.clone()), w.name.clone(), r.depth));
        }
        let empty = settings && self.workspaces.is_empty();
        let list = col()
            .id("workspace-pick-list")
            .gap_0p5()
            .children(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(ix, (id, name, depth))| {
                        let on = chosen.as_ref().is_some_and(|c| *c == id);
                        let ws = id
                            .as_deref()
                            .and_then(|id| self.workspaces.iter().find(|w| w.id == id));
                        let icon = match ws {
                            Some(w) => crate::render::workspace_icon(
                                w.icon.as_deref(),
                                w.color.as_deref(),
                                px(16.),
                                cx,
                            ),
                            None => app_icon("inbox")
                                .size(px(16.))
                                .text_color(theme.muted_foreground)
                                .into_any_element(),
                        };
                        row()
                            .id(("workspace-pick", ix))
                            .w_full()
                            .h(px(36.))
                            .pl(px(12. + 16. * depth as f32))
                            .pr_3()
                            .gap_2()
                            .rounded(feel::md())
                            .cursor_pointer()
                            .lit(theme.accent.opacity(0.6), cx)
                            .sunk(theme.primary.opacity(0.4), cx)
                            .child(icon)
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .child(
                                app_icon(if settings { "chevron-right" } else { "check" })
                                    .small()
                                    .text_color(if settings {
                                        theme.muted_foreground
                                    } else {
                                        theme.primary
                                    })
                                    .when(!settings && !on, |i| i.invisible()),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.pick_workspace(id.clone(), settings, window, cx)
                            }))
                            .test_support()
                    }),
            )
            .max_h(px(400.))
            .overflow_y_scrollbar();
        col().gap_3().child(list).when(empty, |d| {
            d.child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(say!("ワークスペースはありません。")),
            )
        })
    }
}
