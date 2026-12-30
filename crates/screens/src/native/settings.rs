use super::{invalid, option, Form, Result, Store, Values};
use malakt_core::autonomy::Autonomy;
use malakt_core::{
    appearance::{fonts_text, parse_fonts, STOCK_FONT},
    done_notice::{DoneNotices, When},
    download, lock,
    notice::NoticeKeep,
    prefs::{
        Arrange, NewAssignee, NewDue, StatsPref, TaskPref, WorkspacePref, ARRANGE_SETTING,
        WATCH_INSTRUCTION,
    },
    settings::{self, Density, Mode, Switch},
    timing::{Basis, Period, WeekStart},
    view, Role, Roles, Status,
};
use malakt_words::say;

const SWITCHES: [Switch; 10] = [
    settings::CARDS,
    settings::FLOAT,
    settings::ARRANGE,
    settings::TRACK,
    settings::WATCH,
    settings::BROWSER_LINKS,
    settings::SLACK_BROWSER,
    settings::AUTO_RUN,
    settings::CATCH_OS,
    settings::CATCH_BROWSER,
];
const AUTONOMY: &str = "AiAutonomy";
const ASK_WHERE: &str = "mobile.download.ask";
pub const STOCK_MONO: &str = "JetBrainsMono Nerd Font Mono";

const TEXT: &[(&str, &str)] = &[
    ("AppName", settings::APP_NAME),
    ("AppIcon", settings::APP_ICON),
    ("AiCoordinator", "mobile.ai.coordinator"),
    ("AiWatchInstruction", settings::WATCH_ASK),
    ("AiWatchMinutes", settings::WATCH_EVERY),
    ("Download2", "mobile.download.pattern"),
    ("AiShell", super::pcs::SHELL),
    ("AiAccount", super::pcs::GH),
];
fn local(row: Switch) -> Switch {
    match row == settings::CARDS {
        true => super::cards_switch(),
        false => row,
    }
}

pub fn switched(s: &Store, row: Switch) -> Result<bool> {
    if super::on_desktop() || row == settings::PHONE_CARDS {
        return row.read(s);
    }
    let earlier = match row {
        settings::BROWSER_LINKS => s.setting("ai.browser_links")?,
        settings::SLACK_BROWSER => s.setting("ai.slack_browser")?,
        _ => None,
    };
    row.read_or(s, earlier.as_deref() == Some("1"))
}

pub fn fields(s: &Store, f: &mut Form) -> Result<()> {
    for (id, fonts, stock) in [
        ("Font", s.fonts()?, STOCK_FONT),
        ("MonoFont", s.mono_fonts()?, STOCK_MONO),
    ] {
        f.add(
            id,
            fonts_text(&fonts, stock).unwrap_or_default(),
            "font",
            vec![],
        );
    }
    for row in SWITCHES.map(local) {
        f.flag(row.id, switched(s, row)?);
    }
    f.flag("Download1", s.setting(ASK_WHERE)?.is_none_or(|v| v == "1"));
    f.flag("EarlyUpdate", super::release::early(s)?);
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
    let rules = Autonomy::load(s)?.view().to_string();
    f.add(AUTONOMY, rules, "text", vec![]);
    f.flag("AppNameShown", !settings::NAME_HIDDEN.read(s)?);
    let arrange = Arrange::from_code(&s.setting(ARRANGE_SETTING)?.unwrap_or_default());
    f.choice(
        "SettingsArrange",
        arrange.code(),
        Arrange::ALL
            .iter()
            .map(|a| option(a.code(), a.code()))
            .collect(),
    );
    f.flag("TaskRemember", s.task_prefs()?.remember_quick);
    f.flag(
        "WorkspaceAiIcon",
        s.workspace_prefs()?.ai_icon
            && (super::on_desktop() || s.setting("mobile.icon.enabled")?.as_deref() == Some("1")),
    );
    f.choice(
        "DueFormat",
        view::DueFormat::from_key(s.setting(settings::DUE_FORMAT)?.as_deref()).key(),
        view::DueFormat::ALL
            .iter()
            .map(|d| option(d.key(), d.label()))
            .collect(),
    );
    f.choice(
        "ChatTime",
        view::ChatTime::from_key(s.setting(settings::CHAT_TIME)?.as_deref()).key(),
        view::ChatTime::ALL
            .iter()
            .map(|c| option(c.key(), c.label()))
            .collect(),
    );
    f.choice(
        "NoticeKeep",
        s.notice_keep()?.code(),
        NoticeKeep::ALL
            .into_iter()
            .map(|k| option(k.code(), &k.label()))
            .collect(),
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
    f.flag("LockBot", lock::shows_bot(s)?);
    f.choice(
        "LockedNotices",
        lock::locked_notices(s)?.code(),
        lock::LockedNotices::ALL
            .into_iter()
            .map(|x| option(x.code(), x.label()))
            .collect(),
    );
    let mut timeout = vec![option("", say!("しない"))];
    timeout.extend(
        lock::AUTO_CHOICES
            .into_iter()
            .map(|m| option(&m.to_string(), &say!("{n} 分", n = m))),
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

pub fn save(s: &mut Store, v: &Values, old: &Values) -> Result<()> {
    let changed = |id: &str| v[id] != old[id];
    let on = |id: &str| {
        v[id]
            .parse::<bool>()
            .map_err(|_| invalid(say!("選んだものが見つかりません。選び直してください")))
    };
    for row in SWITCHES.map(local) {
        if changed(row.id) {
            row.write(s, on(row.id)?)?;
        }
    }
    if changed(AUTONOMY) {
        let change = serde_json::from_str(&v[AUTONOMY]).map_err(|e| invalid(&e.to_string()))?;
        Autonomy::change_saved(s, &change).map_err(|e| invalid(&e))?;
    }
    if changed("SettingsArrange") {
        let arrange = Arrange::from_code(&v["SettingsArrange"]);
        let code = (arrange != Arrange::default()).then(|| arrange.code());
        s.set_setting(ARRANGE_SETTING, code)?;
    }
    if changed("Download1") {
        let asks = if on("Download1")? { "1" } else { "0" };
        s.set_setting(ASK_WHERE, Some(asks))?;
    }
    if changed("EarlyUpdate") {
        s.set_setting(super::release::EARLY, on("EarlyUpdate")?.then_some("1"))?;
    }
    for &(id, key) in TEXT {
        if changed(id) {
            if id == "AiWatchMinutes"
                && !v[id].trim().is_empty()
                && settings::watch_minutes(&v[id]).is_none()
            {
                return Err(invalid(say!("確認間隔を選んでください")));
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
        s.set_mono_fonts(&parse_fonts(&v["MonoFont"]))?;
    }
    if changed("AppNameShown") {
        settings::NAME_HIDDEN.write(s, !on("AppNameShown")?)?;
    }
    if changed("DueFormat") {
        s.set_setting(
            settings::DUE_FORMAT,
            (v["DueFormat"] == "relative").then_some("relative"),
        )?;
    }
    if changed("ChatTime") {
        s.set_setting(
            settings::CHAT_TIME,
            (v["ChatTime"] == "absolute").then_some("absolute"),
        )?;
    }
    if changed("NoticeKeep") {
        s.set_notice_keep(
            NoticeKeep::parse(&v["NoticeKeep"])
                .ok_or_else(|| invalid(say!("通知の設定を選び直してください")))?,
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
    if changed("AutoLock") {
        lock::set_phone_auto_after(
            s,
            if v["AutoLock"].is_empty() {
                None
            } else {
                Some(
                    v["AutoLock"]
                        .parse()
                        .map_err(|_| invalid(say!("時間を選んでください")))?,
                )
            },
        )?;
    }
    if changed("LockBot") {
        lock::set_shows_bot(s, on("LockBot")?)?;
    }
    if changed("LockedNotices") {
        lock::set_locked_notices(
            s,
            lock::LockedNotices::parse(&v["LockedNotices"])
                .ok_or_else(|| invalid(say!("通知の設定を選び直してください")))?,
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
                .ok_or_else(|| invalid(say!("通知の設定を選び直してください")))?,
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

pub fn save_prefs(s: &mut Store, v: &Values, old: &Values) -> Result<()> {
    let changed = |id: &str| v[id] != old[id];
    let list = |id: &str| v[id].split(',').filter(|x| !x.is_empty());
    let minutes = |id: &str| {
        list(id)
            .map(|entry| {
                entry
                    .parse::<u32>()
                    .map_err(|_| invalid(say!("通知時刻を選んでください")))
            })
            .collect::<Result<Vec<_>>>()
    };
    let on = |id: &str| {
        v[id]
            .parse::<bool>()
            .map_err(|_| invalid(say!("選んだものが見つかりません。選び直してください")))
    };
    if changed("theme") {
        let mode = Mode::ALL.into_iter().find(|mode| mode.key() == v["theme"]);
        let mode = mode.ok_or_else(|| invalid(say!("外観を選んでください")))?;
        s.set_setting(settings::MODE, Some(mode.key()))?;
    }
    if changed("density") {
        let density = v["density"].as_str();
        let density = Density::ALL
            .into_iter()
            .find(|row| row.key().unwrap_or("standard") == density)
            .ok_or_else(|| invalid(say!("外観を選んでください")))?;
        s.set_setting(settings::DENSITY, density.key())?;
    }
    if changed("status") {
        let status =
            Status::parse(&v["status"]).ok_or_else(|| invalid(say!("状態を選び直してください")))?;
        s.set_task_pref(&TaskPref::Status(status))?;
    }
    if changed("priority") {
        let priority = v["priority"]
            .parse()
            .map_err(|_| invalid(say!("数字で入力してください")))?;
        s.set_task_pref(&TaskPref::Priority(priority))?;
    }
    if changed("person") {
        let who = NewAssignee::parse(&v["person"])
            .ok_or_else(|| invalid(say!("担当者を選んでください")))?;
        s.set_task_pref(&TaskPref::Assignee(who))?;
    }
    if changed("due") {
        let due = NewDue::parse(&v["due"]).ok_or_else(|| invalid(say!("期限を選んでください")))?;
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
            .map_err(|_| invalid(say!("数字で入力してください")))?;
        s.set_due_alert_hour(hour)?;
    }
    if changed("basis") {
        let basis =
            Basis::parse(&v["basis"]).ok_or_else(|| invalid(say!("計測方法を選んでください")))?;
        s.set_time_basis_standard(basis)?;
    }
    if changed("week") {
        let week = WeekStart::parse(&v["week"])
            .ok_or_else(|| invalid(say!("週の始まりを選んでください")))?;
        s.set_stats_pref(StatsPref::Week(week))?;
    }
    if changed("period") {
        let period =
            Period::parse(&v["period"]).ok_or_else(|| invalid(say!("集計期間を選んでください")))?;
        s.set_stats_pref(StatsPref::Period(period))?;
    }
    Ok(())
}

pub fn key(id: &str) -> &str {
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
