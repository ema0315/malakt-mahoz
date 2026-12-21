use super::{invalid, option, Form, Result, Store, Value, Values};
use malakt_core::{
    done_notice::{DoneNotices, When},
    lock,
    prefs::{TaskPref, WorkspacePref},
    view, Role, Roles,
};
use serde_json::json;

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
const TEXT: &[(&str, &str)] = &[
    ("AppName", "app.name"),
    ("AppIcon", "app.icon"),
    ("Font", "font.family"),
    ("MonoFont", "font.mono"),
    ("AiCoordinator", "mobile.ai.coordinator"),
    ("AiWatchInstruction", "ai.watch.instruction"),
    ("AiWatchMinutes", "ai.watch.minutes"),
    ("Download2", "mobile.download.pattern"),
    ("AiShell", "mobile.ai.shell"),
    ("AiUsageShell", "mobile.ai.usage_shell"),
];
pub(super) fn fields(s: &Store, f: &mut Form) -> Result<()> {
    for &(id, key, default) in FLAGS {
        f.flag(id, id, s.setting(key)?.map_or(default, |v| v == "1"));
    }
    for &(id, key) in TEXT {
        let input = match id {
            "MonoFont" | "Font" => "font",
            "AiCoordinator" => "model",
            "AiWatchMinutes" => "number",
            "AppIcon" => "icon",
            _ => "text",
        };
        f.add(id, id, s.setting(key)?.unwrap_or_default(), input, vec![]);
    }
    f.flag(
        "AppNameShown",
        "アプリ名",
        s.setting("app.name_hidden")?.as_deref() != Some("1"),
    );
    f.flag(
        "TaskRemember",
        "追加行の記憶",
        s.task_prefs()?.remember_quick,
    );
    f.flag(
        "WorkspaceAiIcon",
        "アイコンの自動選択",
        s.workspace_prefs()?.ai_icon && s.setting("mobile.icon.enabled")?.as_deref() == Some("1"),
    );
    f.choice(
        "DueFormat",
        "期限の表示",
        view::DueFormat::from_key(s.setting("due.format")?.as_deref()).key(),
        view::DueFormat::ALL
            .iter()
            .map(|d| option(d.key(), d.label()))
            .collect(),
    );
    f.choice(
        "AiEffort",
        "考える深さ",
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
    let main = s.main_ai_bot()?;
    f.choice(
        "main",
        "メイン bot",
        main.id,
        s.ai_bots()?
            .iter()
            .map(|b| option(&b.id, &b.name))
            .collect(),
    );
    let notices = s.done_notices()?;
    f.flag("DoneOn", "完了を知らせる", notices.enabled);
    f.choice(
        "DoneWhen",
        "知らせるとき",
        notices.when.code(),
        When::ALL
            .iter()
            .map(|w| option(w.code(), w.label()))
            .collect(),
    );
    f.add(
        "DoneRoles",
        "完了にした人の役",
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
        "ロック中の通知",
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
        "自動でロック",
        lock::auto_after(s)?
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
            .map_err(|_| invalid("選択を確認してください"))
    };
    for &(id, key, _) in FLAGS {
        if changed(id) {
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
            s.set_setting(key, super::optional(v[id].trim()).as_deref())?;
        }
    }
    if changed("main") {
        s.set_main_ai_bot(&v["main"])?;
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
        s.set_setting("mobile.icon.enabled", on("WorkspaceAiIcon")?.then_some("1"))?;
    }
    if changed("AiEffort") {
        s.set_setting(
            "mobile.ai.effort",
            super::optional(&v["AiEffort"]).as_deref(),
        )?;
    }
    if changed("AutoLock") {
        lock::set_auto_after(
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
                .ok_or_else(|| invalid("通知を確認してください"))?,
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
            when: When::parse(&v["DoneWhen"]).ok_or_else(|| invalid("通知を確認してください"))?,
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

pub(super) fn navigation(f: &Form) -> Value {
    let mut pages = crate::settings_catalog();
    for page in pages.as_array_mut().unwrap() {
        for section in page["sections"].as_array_mut().unwrap() {
            for row in section["rows"].as_array_mut().unwrap() {
                let id = row["id"].as_str().unwrap();
                let key = match id {
                    "Themes" => "preset",
                    "Mode" => "theme",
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
                };
                if let Some(field) = f.fields.iter().find(|x| x["id"] == key) {
                    let name = row["name"].clone();
                    let mut next = field.clone();
                    next["name"] = name;
                    *row = next;
                } else {
                    row["input"] = json!("action");
                }
            }
        }
    }
    pages
}
