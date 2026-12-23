use crate::native::settings_key;
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Whose {
    Phone,
    Pc,
    Live,
}

const TWINS: [(&str, &str); 7] = [
    ("Autostart", "PcAutostart"),
    ("AutoUpdate", "PcAutoUpdate"),
    ("Download0", "PcDownload0"),
    ("Download1", "PcDownload1"),
    ("Download2", "PcDownload2"),
    ("BrowserData", "PcBrowserData"),
    ("Reminders", "PcReminders"),
];

pub(super) fn row(id: &str) -> Option<Whose> {
    Some(match id {
        "Themes" | "Layouts" | "Scene" | "Clear" | "Blur" | "Font" | "MonoFont" | "Accent"
        | "Light" | "Dark" | "TextZoom" | "Density" | "Feel" | "Cards" | "Float"
        | "AppNameShown" | "AppName" | "AppIcon" | "Autostart" | "AutoUpdate" | "NewWindow"
        | "Pomodoro" | "Timer" | "Download0" | "Download1" | "Download2" | "BrowserData"
        | "Import" | "Reminders" | "BootAlerts" | "Calendar" | "RemindersApp" | "LockOn"
        | "AutoLock" | "LockNow" | "LockedNotices" | "Keys" | "Background" | "Resident"
        | "AiService" | "AiModel" | "AiEffort" | "Devices" | "Pcs" => Whose::Phone,
        "Export" | "TaskStatus" | "TaskPriority" | "TaskAssignee" | "TaskDue" | "TaskWorkspace"
        | "TaskRemember" | "TaskAllDone" | "DueFormat" | "TimeBasis" | "StatsPeriod"
        | "StatsWeek" | "WorkspaceFirst" | "WorkspaceAiIcon" | "WorkspaceSettings" | "AiBots"
        | "AiAutoRun" | "AiArrange" | "AiTrack" | "AiBrowserLinks" | "AiSlackBrowser"
        | "AiRules" | "AiRoutines" | "AiSchedules" | "AiWatch" | "AiWatchMinutes"
        | "AiWatchInstruction" | "AiCatchOs" | "AiCatchBrowser" | "AiCatchRules"
        | "AiCatchRecent" | "AlertTimed" | "AlertDate" | "AlertHour" | "DoneOn" | "DoneWhen"
        | "DoneRoles" | "DonePeople" | "DoneWorkspaces" | "People" | "McpKeys" | "McpKeyless"
        | "CalDav" | "McpHttp" | "Plugins" => Whose::Pc,
        "AiCustom" | "AiServer" | "AiChatGpt" | "AiKey" | "AiAgentShell" | "AiCoordinator"
        | "AiShell" | "AiAccount" | "AiUsageShell" | "PaneKeys" => Whose::Live,
        _ if TWINS.iter().any(|(_, twin)| *twin == id) => Whose::Live,
        _ => return None,
    })
}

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
        .unwrap_or(Whose::Phone)
}

pub(super) fn merged(phone: &Value, pc: &Value, live: &Value) -> Value {
    let catalog = crate::settings_catalog();
    let find = |id: &str| {
        let whose = row(id)?;
        let from = match whose {
            Whose::Phone => phone,
            Whose::Pc | Whose::Live => pc,
        };
        let spec = || rows(&catalog).find(|spec| spec["id"] == id && !live[id].is_null());
        let line = rows(&from["pages"]).find(|line| line["id"] == id);
        let mut found = line.or_else(spec)?.clone();
        if whose == Whose::Live {
            found["field"] = json!(id);
            found["put"] = json!({"kind": "settings", "id": ""});
            for (name, value) in live[id].as_object()? {
                found[name] = value.clone();
            }
        }
        if found["look"] == "catch_os" {
            found["look"] = json!("switch");
        }
        Some(found)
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
        Some(line)
    });
    let own = json!({"id": "Pc", "name": "PC", "icon": "monitor", "rows": own.collect::<Vec<_>>()});
    let pages: Vec<Value> = all(&catalog)
        .filter_map(|page| {
            let sections = all(&page["sections"]).filter_map(|section| {
                let specs = all(&section["rows"]).filter_map(|spec| spec["id"].as_str());
                part(section, "rows", specs.filter_map(find).collect())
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
                ["PhoneAccess", "PluginFolders"].contains(&id),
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
            "Cards",
            "Float",
            "AppNameShown",
            "AppName",
            "AppIcon",
        ];
        let lock = ["LockOn", "AutoLock", "LockNow", "LockedNotices"];
        let phone_only = [
            "Background",
            "Resident",
            "BootAlerts",
            "Calendar",
            "RemindersApp",
            "Devices",
            "Pcs",
        ];
        let done_on_the_spot = ["NewWindow", "Pomodoro", "Timer", "Import", "Keys"];
        let through_mind = ["AiService", "AiModel", "AiEffort"];
        for spec in rows(&crate::settings_catalog()) {
            let id = spec["id"].as_str().unwrap();
            let twin = TWINS.iter().any(|(phone, _)| *phone == id);
            let known = look.contains(&id)
                || lock.contains(&id)
                || phone_only.contains(&id)
                || done_on_the_spot.contains(&id)
                || through_mind.contains(&id);
            assert_eq!(row(id) == Some(Whose::Phone), known || twin, "{id}");
        }
    }

    #[test]
    fn a_change_goes_to_the_side_that_shows_the_setting() {
        for name in [
            "preset",
            "theme",
            "remove.saved-h6tz3m",
            "density",
            "AutoLock",
        ] {
            assert_eq!(key(name), Whose::Phone, "{name}");
        }
        for name in ["status", "timed", "AiAutoRun", "DoneWhen", "first"] {
            assert_eq!(key(name), Whose::Pc, "{name}");
        }
    }
}
