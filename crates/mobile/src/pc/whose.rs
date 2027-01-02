use crate::native::settings_key;
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Whose {
    Phone,
    Pc,
    Live,
}

const TWINS: [(&str, &str); 8] = [
    ("Autostart", "PcAutostart"),
    ("AutoUpdate", "PcAutoUpdate"),
    ("EarlyUpdate", "PcEarlyUpdate"),
    ("Download0", "PcDownload0"),
    ("Download1", "PcDownload1"),
    ("Download2", "PcDownload2"),
    ("BrowserData", "PcBrowserData"),
    ("Reminders", "PcReminders"),
];

pub(super) fn row(id: &str) -> Option<Whose> {
    Some(match id {
        "Version" | "AutoUpdate" | "EarlyUpdate" | "ButtonSize" | "Language" | "NewWindow"
        | "Pomodoro" | "Timer" | "Download0" | "Download1" | "Download2" | "BrowserData"
        | "Import" | "Reminders" | "Calendar" | "RemindersApp" | "LockOn" | "AutoLock"
        | "LockNow" | "LockedNotices" | "LockBot" | "Keys" | "AiService" | "AiModel"
        | "AiEffort" | "Devices" | "Pcs" | "Cards" => Whose::Phone,
        "Themes" | "Layouts" | "Scene" | "Clear" | "Blur" | "Font" | "MonoFont" | "Accent"
        | "Light" | "Dark" | "TextZoom" | "Density" | "Feel" | "Float" | "SettingsArrange"
        | "AppNameShown" | "AppName" | "AppIcon" | "Export" | "TaskStatus" | "TaskPriority"
        | "TaskAssignee" | "TaskDue" | "TaskWorkspace" | "TaskRemember" | "TaskAllDone"
        | "DueFormat" | "ChatTime" | "TimeBasis" | "StatsPeriod" | "StatsWeek"
        | "WorkspaceFirst" | "WorkspaceAiIcon" | "WorkspaceSettings" | "AiBots" | "AiAutoRun"
        | "AiAutonomy" | "AiArrange" | "AiTrack" | "AiBrowserLinks" | "AiRules" | "AiRoutines"
        | "AiSchedules" | "AiWatch" | "AiWatchMinutes" | "AiWatchInstruction" | "AiCatchOs"
        | "AiCatchRules" | "AiCatchRecent" | "NoticeKeep" | "AlertTimed" | "AlertDate"
        | "AlertHour" | "DoneOn" | "DoneWhen" | "DoneRoles" | "DonePeople" | "DoneWorkspaces"
        | "People" | "McpKeys" | "McpKeyless" | "CalDav" | "McpHttp" | "Plugins" | "TabsBeside" => {
            Whose::Pc
        }
        "AiCustom" | "AiServer" | "AiChatGpt" | "AiGrokBuild" | "AiKey" | "AiAgentShell"
        | "AiCoordinator" | "AiShell" | "AiAcpShell" | "AiAccount" | "AiUsageShell"
        | "AiClaudeQuota" | "PaneKeys" => Whose::Live,
        _ if TWINS.iter().any(|(_, twin)| *twin == id) => Whose::Live,
        _ => return None,
    })
}

const SEATED: [&str; 9] = [
    "AiCustom",
    "AiServer",
    "AiChatGpt",
    "AiGrokBuild",
    "AiUsageShell",
    "AiKey",
    "AiAgentShell",
    "AiClaudeQuota",
    "AiCoordinator",
];

fn all(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn rows(pages: &Value) -> impl Iterator<Item = &Value> {
    all(pages)
        .flat_map(|page| all(&page["sections"]))
        .flat_map(|section| all(&section["rows"]))
}

pub(super) fn key(key: &str) -> Whose {
    if TWINS.iter().any(|(_, twin)| *twin == key) {
        return Whose::Live;
    }
    rows(&crate::settings_catalog())
        .filter_map(|spec| spec["id"].as_str())
        .find(|id| settings_key(id) == key)
        .and_then(row)
        .unwrap_or(Whose::Pc)
}

fn alive(spec: &Value, live: &Value, place: &str) -> Value {
    let mut line = spec.clone();
    line["field"] = spec["id"].clone();
    line["put"] = json!({"kind": "settings", "id": place});
    line["seated"] = json!(line["id"].as_str().is_some_and(|id| SEATED.contains(&id)));
    for (name, value) in live.as_object().into_iter().flatten() {
        line[name] = value.clone();
    }
    line
}

pub(super) fn seated(live: &Value, place: &str) -> Value {
    let catalog = crate::settings_catalog();
    let lines = rows(&catalog).filter_map(|spec| {
        let id = spec["id"].as_str().filter(|id| SEATED.contains(id))?;
        (!live[id].is_null()).then(|| (id.to_owned(), alive(spec, &live[id], place)))
    });
    Value::Object(lines.collect())
}

pub(super) fn merged(phone: &Value, pc: &Value, live: &Value, q: &str) -> Value {
    let catalog = crate::settings_catalog();
    let q = q.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    let find = |places: [&Value; 2], id: &str| {
        let whose = row(id)?;
        let from = match whose {
            Whose::Phone => phone,
            Whose::Pc | Whose::Live => pc,
        };
        let spec = || rows(&catalog).find(|spec| spec["id"] == id && !live[id].is_null());
        let line = rows(&from["pages"]).find(|line| line["id"] == id);
        let added = line.is_none();
        let mut found = line.or_else(spec)?.clone();
        if whose == Whose::Live {
            if live[id].is_null() && !SEATED.contains(&id) {
                return None;
            }
            found = alive(&found, &live[id], "");
            found["away"] = json!(live[id].is_null());
        }
        if found["look"] == "catch_os" {
            found["look"] = json!("switch");
        }
        (!added || malakt_screens::screen::setting_matches(&words, &places, &found))
            .then_some(found)
    };
    let part = |of: &Value, inside: &str, lines: Vec<Value>| {
        let mut part = json!({"id": of["id"], "name": of["name"], "icon": of["icon"]});
        part[inside] = json!(lines);
        (!part[inside].as_array().is_some_and(Vec::is_empty)).then_some(part)
    };
    let own = TWINS.iter().filter_map(|(id, twin)| {
        let spec = rows(&catalog).find(|spec| spec["id"] == *id)?;
        let mut line = json!({
            "id": twin, "field": twin, "name": spec["name"], "note": spec["note"],
            "words": spec["words"], "put": {"kind": "settings", "id": ""},
        });
        for (name, value) in live[twin].as_object()? {
            line[name] = value.clone();
        }
        let pc = json!("PC");
        malakt_screens::screen::setting_matches(&words, &[&pc], &line).then_some(line)
    });
    let own = json!({"id": "Pc", "name": "PC", "icon": "monitor", "rows": own.collect::<Vec<_>>()});
    let pages: Vec<Value> = all(&catalog)
        .filter_map(|page| {
            let sections = all(&page["sections"]).filter_map(|section| {
                let places = [&page["name"], &section["name"]];
                let specs = all(&section["rows"]).filter_map(|spec| spec["id"].as_str());
                let lines = specs.filter_map(|id| find(places, id)).collect();
                part(section, "rows", lines)
            });
            let own = (page["id"] == "General" && all(&own["rows"]).next().is_some())
                .then(|| own.clone());
            part(page, "sections", sections.chain(own).collect())
        })
        .collect();
    json!({"pages": pages})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_says_whether_it_belongs_to_the_phone_or_the_pc() {
        for spec in rows(&crate::settings_catalog()) {
            let id = spec["id"].as_str().unwrap();
            assert_eq!(
                row(id).is_none(),
                ["Autostart", "SmartUpdate", "PhoneAccess", "PluginFolders"].contains(&id),
                "{id}"
            );
        }
    }

    #[test]
    fn a_setting_the_phone_keeps_for_itself_is_one_the_pc_has_no_say_in() {
        let look = [
            "Themes",
            "Layouts",
            "Scene",
            "Clear",
            "Blur",
            "Font",
            "MonoFont",
            "Accent",
            "Light",
            "Dark",
            "TextZoom",
            "Density",
            "Feel",
            "Float",
            "AppNameShown",
            "AppName",
            "AppIcon",
        ];
        let lock = ["LockOn", "AutoLock", "LockNow", "LockedNotices", "LockBot"];
        let phone_only = [
            "Version",
            "ButtonSize",
            "Language",
            "Calendar",
            "RemindersApp",
            "Devices",
            "Pcs",
            "Cards",
        ];
        let done_on_the_spot = ["NewWindow", "Pomodoro", "Timer", "Import", "Keys"];
        let through_mind = ["AiService", "AiModel", "AiEffort"];
        for spec in rows(&crate::settings_catalog()) {
            let id = spec["id"].as_str().unwrap();
            let twin = id != "Autostart" && TWINS.iter().any(|(phone, _)| *phone == id);
            if look.contains(&id) {
                assert_eq!(row(id), Some(Whose::Pc), "{id}");
            }
            let known = lock.contains(&id)
                || phone_only.contains(&id)
                || done_on_the_spot.contains(&id)
                || through_mind.contains(&id);
            assert_eq!(row(id) == Some(Whose::Phone), known || twin, "{id}");
        }
    }

    #[test]
    fn a_change_goes_to_the_side_that_shows_the_setting() {
        for name in ["AutoLock", "LockedNotices", "LockBot"] {
            assert_eq!(key(settings_key(name)), Whose::Phone, "{name}");
        }
        for name in [
            "preset",
            "theme",
            "remove.saved-h6tz3m",
            "density",
            "status",
            "timed",
            "NoticeKeep",
            "AiAutoRun",
            "DoneWhen",
            "first",
        ] {
            assert_eq!(key(name), Whose::Pc, "{name}");
        }
    }
}
