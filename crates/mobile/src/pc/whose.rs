use crate::native::settings_key;
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Whose {
    Phone,
    Pc,
    Live,
}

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
        | "AiShell" | "AiAccount" | "AiUsageShell" => Whose::Live,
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
    rows(&crate::settings_catalog())
        .filter_map(|spec| spec["id"].as_str())
        .find(|id| settings_key(id) == key)
        .and_then(row)
        .unwrap_or(Whose::Phone)
}

pub(super) fn merged(phone: &Value, pc: &Value, live: &Value) -> Value {
    let find = |id: &str| {
        let whose = row(id)?;
        let from = match whose {
            Whose::Phone => phone,
            Whose::Pc | Whose::Live => pc,
        };
        let mut found = rows(&from["pages"]).find(|line| line["id"] == id)?.clone();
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
    let catalog = crate::settings_catalog();
    let pages: Vec<Value> = all(&catalog)
        .filter_map(|page| {
            let sections = all(&page["sections"]).filter_map(|section| {
                let specs = all(&section["rows"]).filter_map(|spec| spec["id"].as_str());
                part(section, "rows", specs.filter_map(find).collect())
            });
            part(page, "sections", sections.collect())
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
                spec["phoneHidden"] == true && id != "AiUsageShell",
                "{id}"
            );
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
