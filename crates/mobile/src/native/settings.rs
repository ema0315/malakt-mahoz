use super::{invalid, option, Form, Result, Store, Values};
use malakt_core::{
    appearance::{fonts_text, parse_fonts, tidy_fonts, STOCK_FONT},
    done_notice::{DoneNotices, When},
    download, lock,
    prefs::{NewAssignee, NewDue, StatsPref, TaskPref, WorkspacePref, WATCH_INSTRUCTION},
    timing::{Basis, Period, WeekStart},
    view, Role, Roles, Status,
};

const FLAGS: &[(&str, &str, bool)] = &[
    ("Cards", "list.cards", false),
    ("Float", "panels.float", false),
    ("AiArrange", "ai.arrange", false),
    ("AiTrack", "ai.track", false),
    ("AiWatch", "ai.watch.enabled", false),
    ("AiBrowserLinks", "ai.browser_links", false),
    ("AiSlackBrowser", "ai.slack_browser", false),
    ("AiAutoRun", "ai.auto_run", false),
    ("AiCatchOs", "catch.os", false),
    ("AiCatchBrowser", "catch.browser", false),
    ("Download1", "mobile.download.ask", true),
];
pub(crate) const STOCK_MONO: &str = "JetBrainsMono Nerd Font Mono";
const MONO: &str = "font.mono";

const TEXT: &[(&str, &str)] = &[
    ("AppName", "app.name"),
    ("AppIcon", "app.icon"),
    ("AiCoordinator", "mobile.ai.coordinator"),
    ("AiWatchInstruction", "ai.watch.instruction"),
    ("AiWatchMinutes", "ai.watch.minutes"),
    ("Download2", "mobile.download.pattern"),
    ("AiShell", super::chat::work::SHELL),
    ("AiAccount", crate::gh::PLACE),
];
pub(crate) fn mono_fonts(s: &Store) -> Result<Vec<String>> {
    Ok(match s.setting(MONO)? {
        Some(saved) if !saved.starts_with('[') => tidy_fonts(&[saved]),
        saved => parse_fonts(&saved.unwrap_or_default()),
    })
}

fn flag(id: &str, key: &'static str, default: bool) -> (&'static str, bool) {
    match id {
        _ if !super::on_desktop() => (key, default),
        "AiArrange" | "AiTrack" | "AiWatch" => (key, true),
        "AiBrowserLinks" => ("ai.links.browser", default),
        "AiSlackBrowser" => ("ai.links.slack_browser", default),
        _ => (key, default),
    }
}

pub(super) fn fields(s: &Store, f: &mut Form) -> Result<()> {
    for (id, fonts, stock) in [
        ("Font", s.fonts()?, STOCK_FONT),
        ("MonoFont", mono_fonts(s)?, STOCK_MONO),
    ] {
        f.add(
            id,
            fonts_text(&fonts, stock).unwrap_or_default(),
            "font",
            vec![],
        );
    }
    for &(id, key, default) in FLAGS {
        let (key, default) = flag(id, key, default);
        f.flag(id, s.setting(key)?.map_or(default, |v| v == "1"));
    }
    for &(id, key) in TEXT {
        let input = match id {
            "AiCoordinator" => "model",
            "AiWatchMinutes" => "number",
            "AppIcon" => "icon",
            _ => "text",
        };
        let mut value = s.setting(key)?.unwrap_or_default();
        if id == "AiWatchInstruction" && super::on_desktop() && value.trim().is_empty() {
            value = WATCH_INSTRUCTION.to_owned();
        }
        f.add(id, value, input, vec![]);
    }
    f.flag(
        "AppNameShown",
        s.setting("app.name_hidden")?.as_deref() != Some("1"),
    );
    f.flag("TaskRemember", s.task_prefs()?.remember_quick);
    f.flag(
        "WorkspaceAiIcon",
        s.workspace_prefs()?.ai_icon
            && (super::on_desktop() || s.setting("mobile.icon.enabled")?.as_deref() == Some("1")),
    );
    f.choice(
        "DueFormat",
        view::DueFormat::from_key(s.setting("due.format")?.as_deref()).key(),
        view::DueFormat::ALL
            .iter()
            .map(|d| option(d.key(), d.label()))
            .collect(),
    );
    f.choice(
        "AiEffort",
        s.setting("mobile.ai.effort")?.unwrap_or_default(),
        vec![
            option("", "標準"),
            option("low", "low"),
            option("medium", "medium"),
            option("high", "high"),
            option("xhigh", "xhigh"),
            option("max", "max"),
        ],
    );
    let notices = s.done_notices()?;
    f.flag("DoneOn", notices.enabled);
    f.choice(
        "DoneWhen",
        notices.when.code(),
        When::ALL
            .iter()
            .map(|w| option(w.code(), w.label()))
            .collect(),
    );
    f.add(
        "DoneRoles",
        notices
            .roles
            .iter()
            .map(Role::code)
            .collect::<Vec<_>>()
            .join(","),
        "multi",
        Role::ALL
            .iter()
            .map(|r| option(r.code(), r.label()))
            .collect(),
    );
    for (id, muted, all) in [
        (
            "DonePeople",
            notices.muted_people,
            s.people()?
                .into_iter()
                .map(|p| (p.id, p.name))
                .collect::<Vec<_>>(),
        ),
        (
            "DoneWorkspaces",
            notices.muted_workspaces,
            s.workspaces()?
                .into_iter()
                .map(|w| (w.id, w.name))
                .collect(),
        ),
    ] {
        f.add(
            id,
            all.iter()
                .filter(|(k, _)| !muted.contains(k))
                .map(|(k, _)| k.clone())
                .collect::<Vec<_>>()
                .join(","),
            "multi",
            all.iter().map(|(k, v)| option(k, v)).collect(),
        );
    }
    f.choice(
        "LockedNotices",
        lock::locked_notices(s)?.code(),
        lock::LockedNotices::ALL
            .into_iter()
            .map(|x| option(x.code(), x.label()))
            .collect(),
    );
    let mut timeout = vec![option("", "しない")];
    timeout.extend(
        lock::AUTO_CHOICES
            .into_iter()
            .map(|m| option(&m.to_string(), &format!("{m} 分"))),
    );
    f.choice(
        "AutoLock",
        lock::phone_auto_after(s)?
            .map(|v| v.to_string())
            .unwrap_or_default(),
        timeout,
    );
    Ok(())
}

pub(super) fn save(s: &mut Store, v: &Values, old: &Values) -> Result<()> {
    let changed = |id: &str| v[id] != old[id];
    let on = |id: &str| {
        v[id]
            .parse::<bool>()
            .map_err(|_| invalid("選んだものが見つかりません。選び直してください"))
    };
    for &(id, key, default) in FLAGS {
        if changed(id) {
            let (key, _) = flag(id, key, default);
            s.set_setting(
                key,
                if on(id)? {
                    Some("1")
                } else if matches!(id, "Float" | "Cards") {
                    None
                } else {
                    Some("0")
                },
            )?;
        }
    }
    for &(id, key) in TEXT {
        if changed(id) {
            if id == "AiWatchMinutes"
                && !v[id].is_empty()
                && !v[id]
                    .parse::<u16>()
                    .is_ok_and(|minutes| (1..=1440).contains(&minutes))
            {
                return Err(invalid("確認間隔は 1〜1440 分で指定してください"));
            }
            if id == "Download2" {
                download::subfolder(v[id].trim(), download::today()).map_err(|e| invalid(&e))?;
            }
            s.set_setting(key, super::optional(v[id].trim()).as_deref())?;
        }
    }
    if changed("Font") {
        s.set_fonts(&parse_fonts(&v["Font"]))?;
    }
    if changed("MonoFont") {
        let fonts = fonts_text(&parse_fonts(&v["MonoFont"]), STOCK_MONO);
        s.set_setting(MONO, fonts.as_deref())?;
    }
    if changed("AppNameShown") {
        s.set_setting("app.name_hidden", (!on("AppNameShown")?).then_some("1"))?;
    }
    if changed("DueFormat") {
        s.set_setting(
            "due.format",
            (v["DueFormat"] == "relative").then_some("relative"),
        )?;
    }
    if changed("TaskRemember") {
        s.set_task_pref(&TaskPref::RememberQuick(on("TaskRemember")?))?;
    }
    if changed("WorkspaceAiIcon") {
        s.set_workspace_pref(WorkspacePref::AiIcon(on("WorkspaceAiIcon")?))?;
        if !super::on_desktop() {
            s.set_setting("mobile.icon.enabled", on("WorkspaceAiIcon")?.then_some("1"))?;
        }
    }
    if changed("AiEffort") {
        s.set_setting(
            "mobile.ai.effort",
            super::optional(&v["AiEffort"]).as_deref(),
        )?;
    }
    if changed("AutoLock") {
        lock::set_phone_auto_after(
            s,
            if v["AutoLock"].is_empty() {
                None
            } else {
                Some(
                    v["AutoLock"]
                        .parse()
                        .map_err(|_| invalid("時間を選んでください"))?,
                )
            },
        )?;
    }
    if changed("LockedNotices") {
        lock::set_locked_notices(
            s,
            lock::LockedNotices::parse(&v["LockedNotices"])
                .ok_or_else(|| invalid("通知の設定を選び直してください"))?,
        )?;
    }
    if v.keys().any(|id| id.starts_with("Done") && changed(id)) {
        let muted = |id: &str, all: Vec<String>| {
            all.into_iter()
                .filter(|k| !v[id].split(',').any(|x| x == k))
                .collect()
        };
        s.set_done_notices(&DoneNotices {
            enabled: on("DoneOn")?,
            when: When::parse(&v["DoneWhen"])
                .ok_or_else(|| invalid("通知の設定を選び直してください"))?,
            roles: Roles::of(
                &v["DoneRoles"]
                    .split(',')
                    .filter_map(Role::parse)
                    .collect::<Vec<_>>(),
            ),
            muted_people: muted(
                "DonePeople",
                s.people()?.into_iter().map(|p| p.id).collect(),
            ),
            muted_workspaces: muted(
                "DoneWorkspaces",
                s.workspaces()?.into_iter().map(|w| w.id).collect(),
            ),
        })?;
    }
    Ok(())
}

pub(super) fn save_prefs(s: &mut Store, v: &Values, old: &Values) -> Result<()> {
    let changed = |id: &str| v[id] != old[id];
    let list = |id: &str| v[id].split(',').filter(|x| !x.is_empty());
    let minutes = |id: &str| {
        list(id)
            .map(|entry| {
                entry
                    .parse::<u32>()
                    .map_err(|_| invalid("通知時刻を選んでください"))
            })
            .collect::<Result<Vec<_>>>()
    };
    let on = |id: &str| {
        v[id]
            .parse::<bool>()
            .map_err(|_| invalid("選んだものが見つかりません。選び直してください"))
    };
    if changed("theme") {
        if !matches!(v["theme"].as_str(), "system" | "light" | "dark") {
            return Err(invalid("外観を選んでください"));
        }
        s.set_setting("theme", Some(&v["theme"]))?;
    }
    if changed("density") {
        if !matches!(v["density"].as_str(), "roomy" | "standard" | "compact") {
            return Err(invalid("外観を選んでください"));
        }
        let density = v["density"].as_str();
        s.set_setting("density", (density != "standard").then_some(density))?;
    }
    if changed("status") {
        let status =
            Status::parse(&v["status"]).ok_or_else(|| invalid("状態を選び直してください"))?;
        s.set_task_pref(&TaskPref::Status(status))?;
    }
    if changed("priority") {
        let priority = v["priority"]
            .parse()
            .map_err(|_| invalid("数字で入力してください"))?;
        s.set_task_pref(&TaskPref::Priority(priority))?;
    }
    if changed("person") {
        let who =
            NewAssignee::parse(&v["person"]).ok_or_else(|| invalid("担当者を選んでください"))?;
        s.set_task_pref(&TaskPref::Assignee(who))?;
    }
    if changed("due") {
        let due = NewDue::parse(&v["due"]).ok_or_else(|| invalid("期限を選んでください"))?;
        s.set_task_pref(&TaskPref::Due(due))?;
    }
    if changed("workspace") {
        s.set_task_pref(&TaskPref::Workspace(super::optional(&v["workspace"])))?;
    }
    if changed("all_done") {
        s.set_task_pref(&TaskPref::AllDoneCompletes(on("all_done")?))?;
    }
    if changed("first") {
        s.set_workspace_pref(WorkspacePref::NewFirst(on("first")?))?;
    }
    if changed("timed") {
        s.set_due_alert_timed(&minutes("timed")?)?;
    }
    if changed("days") {
        s.set_due_alert_date(&minutes("days")?)?;
    }
    if changed("hour") {
        let hour = v["hour"]
            .parse()
            .map_err(|_| invalid("数字で入力してください"))?;
        s.set_due_alert_hour(hour)?;
    }
    if changed("basis") {
        let basis = Basis::parse(&v["basis"]).ok_or_else(|| invalid("計測方法を選んでください"))?;
        s.set_time_basis_standard(basis)?;
    }
    if changed("week") {
        let week =
            WeekStart::parse(&v["week"]).ok_or_else(|| invalid("週の始まりを選んでください"))?;
        s.set_stats_pref(StatsPref::Week(week))?;
    }
    if changed("period") {
        let period =
            Period::parse(&v["period"]).ok_or_else(|| invalid("集計期間を選んでください"))?;
        s.set_stats_pref(StatsPref::Period(period))?;
    }
    Ok(())
}

pub(crate) fn key(id: &str) -> &str {
    match id {
        "Themes" => "preset",
        "Density" => "density",
        "TaskStatus" => "status",
        "TaskPriority" => "priority",
        "TaskAssignee" => "person",
        "TaskDue" => "due",
        "TaskWorkspace" => "workspace",
        "TaskAllDone" => "all_done",
        "TimeBasis" => "basis",
        "StatsPeriod" => "period",
        "StatsWeek" => "week",
        "WorkspaceFirst" => "first",
        "AlertTimed" => "timed",
        "AlertDate" => "days",
        "AlertHour" => "hour",
        other => other,
    }
}
