use malakt_core::{autonomy::Autonomy, settings, Store};
use malakt_screens::{native, screen::View};
use malakt_words::say;
use serde_json::{json, Value};

use crate::{
    ai_rows, head,
    manage::{self, Page},
};

pub const DOTS: &str = "tui.dots";
pub const PANE_KEYS: &str = "panes.keys";
pub const AUTO_LOCK: &str = "lock.auto_minutes";
pub const LOCK_ON: &str = "lock.on";
pub const LOCK_NOW: &str = "lock.now";
pub const LOCAL_URL: &str = "ai.local.url";
pub const LANGUAGE: &str = "Language";
pub const AUTONOMY: &str = "AiAutonomy";
pub const NEW_RULE: &str = "autonomy.add";
pub const KEY: &str = "ai.key";
pub const EFFORT: &str = "ai.effort";
pub const COORDINATOR: &str = "ai.coordinator";
pub const WATCH_ASK: &str = "AiWatchInstruction";
pub const AUTO_UPDATE: &str = "update.auto";
const UPDATE_OFF: &str = "off";

const IN_A_TERMINAL: [&str; 52] = [
    LANGUAGE,
    "AutoUpdate",
    "TaskStatus",
    "TaskPriority",
    "TaskAssignee",
    "TaskDue",
    "TaskWorkspace",
    "TaskAllDone",
    "DueFormat",
    "AiServer",
    "AiKey",
    "AiEffort",
    "AiClaudeQuota",
    "AiCoordinator",
    "AiShell",
    "AiAcpShell",
    "AiAutoRun",
    AUTONOMY,
    "AiArrange",
    "AiTrack",
    "AiAccount",
    "AiWatch",
    "AiWatchMinutes",
    WATCH_ASK,
    "AiCatchOs",
    "NoticeKeep",
    "AlertTimed",
    "AlertDate",
    "AlertHour",
    "DoneOn",
    "DoneWhen",
    "DoneRoles",
    "DonePeople",
    "DoneWorkspaces",
    "LockOn",
    "LockedNotices",
    "AutoLock",
    "LockNow",
    "PaneKeys",
    manage::SKILLS,
    manage::ROUTINES,
    manage::SCHEDULES,
    manage::CATCH,
    manage::PEOPLE,
    manage::BOTS,
    manage::PLUGINS,
    manage::EXPORT,
    manage::IMPORT,
    manage::SYNC,
    manage::KEYS,
    manage::RULES,
    manage::HTTP,
];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Setting {
    pub heading: Option<String>,
    pub key: String,
    pub name: String,
    pub field: Option<String>,
    pub value: String,
    pub choices: Vec<(String, String)>,
}

impl Setting {
    pub fn shown(&self) -> String {
        let chosen = self.choices.iter().find(|(id, _)| *id == self.value);
        chosen.map_or_else(|| self.value.clone(), |(_, name)| name.clone())
    }

    pub fn next(&self) -> Option<&str> {
        let at = self.choices.iter().position(|(id, _)| *id == self.value);
        let next = at.map_or(0, |at| (at + 1) % self.choices.len());
        self.choices.get(next).map(|(id, _)| id.as_str())
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn entry(row: &Value) -> Setting {
    let key = match row["id"].as_str().unwrap_or_default() {
        "AiServer" => LOCAL_URL,
        "PaneKeys" => PANE_KEYS,
        "LockOn" => LOCK_ON,
        "AutoLock" => AUTO_LOCK,
        "LockNow" => LOCK_NOW,
        "AutoUpdate" => AUTO_UPDATE,
        "AiKey" => KEY,
        "AiEffort" => EFFORT,
        "AiAccount" => ai_rows::ACCOUNT,
        "AiCoordinator" => COORDINATOR,
        "AiShell" => ai_rows::SHELL,
        "AiAcpShell" => ai_rows::ACP_SHELL,
        id => id,
    };
    let own =
        [LOCAL_URL, PANE_KEYS, LOCK_ON, LOCK_NOW, AUTO_LOCK].contains(&key) || ai_rows::owns(key);
    let mut choices: Vec<(String, String)> = list(&row["choices"])
        .iter()
        .map(|c| {
            let name = c["tip"]
                .as_str()
                .map_or_else(|| text(&c["name"]), str::to_owned);
            (text(&c["id"]), name)
        })
        .collect();
    let switches = ["switch", "watch", "catch_os"];
    if switches.iter().any(|look| row["look"] == *look) {
        choices = vec![
            ("false".into(), say!("オフ").into()),
            ("true".into(), say!("オン").into()),
        ];
    }
    if key == AUTO_UPDATE {
        choices = vec![
            (String::new(), say!("オン").into()),
            (UPDATE_OFF.into(), say!("オフ").into()),
        ];
    }
    Setting {
        heading: None,
        key: key.into(),
        name: text(&row["name"]),
        field: row["field"].as_str().filter(|_| !own).map(str::to_owned),
        value: text(&row["value"]),
        choices,
    }
}

fn each_of(found: Setting, off: &[String]) -> Vec<Setting> {
    let held: Vec<&str> = found.value.split(',').filter(|v| !v.is_empty()).collect();
    let rows = found.choices.iter().map(|(id, name)| {
        let kept = held.contains(&id.as_str());
        let covered = off.contains(id);
        let mut other: Vec<&str> = held.iter().copied().filter(|v| v != id).collect();
        if !kept {
            other.push(id);
        }
        let (word, turned) = match (kept, covered) {
            (true, false) => (say!("オン"), say!("オフ")),
            (true, true) => (say!("オフ"), say!("オフ")),
            (false, _) => (say!("オフ"), say!("オン")),
        };
        let other = other.join(",");
        Setting {
            key: format!("{}.{id}", found.key),
            name: format!("  {name}"),
            field: found.field.clone(),
            value: found.value.clone(),
            choices: vec![(found.value.clone(), word.into()), (other, turned.into())],
            ..Setting::default()
        }
    });
    let header = Setting {
        heading: found.heading.clone(),
        key: found.key.clone(),
        name: found.name.clone(),
        ..Setting::default()
    };
    std::iter::once(header).chain(rows).collect()
}

fn own(key: &str, name: &str) -> Setting {
    Setting {
        key: key.into(),
        name: name.into(),
        ..Setting::default()
    }
}

fn language(found: &mut Setting) {
    found.field = Some(LANGUAGE.into());
    found.value = malakt_words::shown().code().into();
    found.choices = malakt_words::languages()
        .into_iter()
        .map(|l| (l.code, l.name))
        .collect();
}

fn rules(store: &Store) -> malakt_core::Result<Vec<Setting>> {
    let view = Autonomy::load(store)?.view();
    let rule = |kind: &str, target: &str, name: String, level: &str| {
        let args = |level: &str| json!({ kind: target, "level": level }).to_string();
        Setting {
            key: format!("{AUTONOMY}.{kind}.{target}"),
            name: format!("  {name}"),
            field: Some(AUTONOMY.into()),
            value: args(level),
            choices: list(&view["levels"])
                .iter()
                .map(|l| (args(&text(&l["id"])), text(&l["name"])))
                .collect(),
            ..Setting::default()
        }
    };
    let mut all: Vec<Setting> = list(&view["operations"])
        .iter()
        .map(|o| {
            let (id, level) = (text(&o["id"]), text(&o["level"]));
            rule("operation", &id, text(&o["name"]), &level)
        })
        .collect();
    all.extend(list(&view["commands"]).iter().map(|c| {
        let (prefix, level) = (text(&c["prefix"]), text(&c["level"]));
        rule("command", &prefix, prefix.clone(), &level)
    }));
    all.push(own(NEW_RULE, &format!("  {}", say!("コマンドを追加"))));
    Ok(all)
}

pub fn entries(
    store: &mut Store,
    bot: Option<&str>,
    unfolded: bool,
) -> malakt_core::Result<Vec<Setting>> {
    let whole = native::as_desktop(|| View::Settings { q: String::new() }.read(store))
        .map_err(|e| malakt_core::Error::Invalid(format!("{e:#}")))?;
    let ai = bot.map_or("AI".into(), |name| say!("{name} の AI", name));
    let mut all = vec![
        own(DOTS, say!("ドット絵")),
        own(head::SETTING, say!("プレフィックスキー")),
        own("ai.provider", say!("サービス")),
        own("ai.model", say!("モデル")),
    ];
    all[0].heading = Some(say!("ターミナル版").into());
    all[2].heading = Some(ai);
    let shown: Vec<&Value> = list(&whole["pages"])
        .iter()
        .flat_map(|page| list(&page["sections"]))
        .flat_map(|section| list(&section["rows"]))
        .collect();
    let mut shared = Some(say!("アプリと共通"));
    let lockable = malakt_core::lock::is_enabled(store)?;
    for page in list(&malakt_screens::settings_catalog()) {
        let mut name = Some(text(&page["name"]));
        let rows = list(&page["sections"])
            .iter()
            .flat_map(|s| list(&s["rows"]));
        for row in rows {
            let id = row["id"].as_str().unwrap_or_default();
            if !IN_A_TERMINAL.contains(&id) {
                continue;
            }
            let seen = shown.iter().copied().find(|r| r["id"] == id);
            if id == "LockNow" && !lockable {
                continue;
            }
            let unlisted =
                ["PaneKeys", "LockOn", "LockNow"].contains(&id) || Page::from_setting(id).is_some();
            let Some(seen) = seen.or(unlisted.then_some(row)) else {
                continue;
            };
            let mut found = entry(seen);
            found.name = match id {
                manage::CATCH => Page::Catch.title().into(),
                _ => text(&row["name"]),
            };
            found.heading = name.take().map(|name| match shared.take() {
                Some(shared) => format!("{shared}\n{name}"),
                None => name,
            });
            if id == LANGUAGE {
                language(&mut found);
            }
            if id == AUTONOMY {
                found.field = Some(AUTONOMY.into());
                found.value = if unfolded { "▾" } else { "▸" }.into();
                found.choices = Vec::new();
            }
            if Page::from_setting(id).is_some() {
                found.field = Some(id.into());
                found.value = "▸".into();
                found.choices = Vec::new();
            }
            if id == "AutoUpdate" {
                found.value = store.setting(AUTO_UPDATE)?.unwrap_or_default();
            }
            if seen["multi"] == true {
                let off: Vec<String> = list(&seen["choices"])
                    .iter()
                    .filter(|c| c["on"] == false)
                    .map(|c| text(&c["id"]))
                    .collect();
                all.extend(each_of(found, &off));
                continue;
            }
            all.push(found);
            if id == AUTONOMY && unfolded {
                all.extend(rules(store)?);
            }
        }
    }
    Ok(all)
}

pub fn add_rule(store: &mut Store, command: &str) -> malakt_core::Result<()> {
    let args = json!({"command": command, "level": "ask"}).to_string();
    change(store, AUTONOMY, &args)
}

pub fn change(store: &mut Store, field: &str, value: &str) -> malakt_core::Result<()> {
    if field == LANGUAGE {
        return store.set_setting(settings::LANGUAGE, Some(value));
    }
    native::as_desktop(|| native::change_settings(store, field, value.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(store: &mut Store, key: &str) -> Setting {
        let all = entries(store, None, false).unwrap();
        all.into_iter().find(|e| e.key == key).unwrap()
    }

    #[test]
    fn the_shared_settings_follow_the_names_and_order_of_the_app() {
        let mut s = Store::open_in_memory().unwrap();
        let all = entries(&mut s, None, false).unwrap();
        let keys: Vec<&str> = all
            .iter()
            .skip(4)
            .map(|e| e.key.as_str())
            .filter(|key| {
                let own = [LOCAL_URL, PANE_KEYS, LOCK_ON, AUTO_LOCK, AUTO_UPDATE];
                !key.contains('.') || own.contains(key) || ai_rows::owns(key)
            })
            .collect();
        assert_eq!(
            keys,
            [
                LANGUAGE,
                AUTO_UPDATE,
                manage::EXPORT,
                manage::IMPORT,
                "TaskStatus",
                "TaskPriority",
                "TaskAssignee",
                "TaskDue",
                "TaskWorkspace",
                "TaskAllDone",
                "DueFormat",
                manage::BOTS,
                LOCAL_URL,
                KEY,
                EFFORT,
                "AiClaudeQuota",
                COORDINATOR,
                "AiAutoRun",
                AUTONOMY,
                "AiArrange",
                "AiTrack",
                ai_rows::SHELL,
                ai_rows::ACP_SHELL,
                manage::SKILLS,
                manage::ROUTINES,
                manage::SCHEDULES,
                ai_rows::ACCOUNT,
                "AiWatch",
                "AiWatchMinutes",
                WATCH_ASK,
                "AiCatchOs",
                manage::CATCH,
                "NoticeKeep",
                "AlertTimed",
                "AlertDate",
                "AlertHour",
                "DoneOn",
                "DoneWhen",
                "DoneRoles",
                "DonePeople",
                "DoneWorkspaces",
                manage::PEOPLE,
                manage::SYNC,
                LOCK_ON,
                AUTO_LOCK,
                "LockedNotices",
                manage::KEYS,
                manage::RULES,
                manage::HTTP,
                PANE_KEYS,
                manage::PLUGINS
            ]
        );
        let headings: Vec<&str> = all.iter().filter_map(|e| e.heading.as_deref()).collect();
        assert_eq!(
            headings,
            [
                "ターミナル版",
                "AI",
                "アプリと共通\n言語・Language",
                "一般",
                "タスク",
                "AI",
                "通知",
                "担当者",
                "連携と同期",
                "セキュリティ",
                "キー操作",
                "プラグイン"
            ]
        );
    }

    #[test]
    fn the_notices_of_others_and_of_the_lock_are_kept_for_the_app() {
        let mut s = Store::open_in_memory().unwrap();
        for key in ["DoneOn", "LockedNotices"] {
            let row = named(&mut s, key);
            change(&mut s, row.field.as_deref().unwrap(), row.next().unwrap()).unwrap();
        }
        assert!(!s.done_notices().unwrap().enabled);
        let kept = malakt_core::lock::locked_notices(&s).unwrap();
        assert_ne!(kept, Default::default());
    }

    #[test]
    fn a_workspace_under_a_muted_one_is_shown_as_off() {
        let mut s = Store::open_in_memory().unwrap();
        let above = s.create_workspace(None, "q7xk2mvp").unwrap().id;
        let below = s.create_workspace(Some(&above), "w3hn9tzc").unwrap().id;
        let mut notices = s.done_notices().unwrap();
        notices.muted_workspaces = vec![above];
        s.set_done_notices(&notices).unwrap();
        let row = named(&mut s, &format!("DoneWorkspaces.{below}"));
        assert_eq!(row.shown(), "オフ");
    }

    #[test]
    fn locking_now_is_offered_only_while_the_lock_is_on() {
        let mut s = Store::open_in_memory().unwrap();
        let has = |s: &mut Store| {
            let all = entries(s, None, false).unwrap();
            all.iter().any(|e| e.key == LOCK_NOW)
        };
        assert!(!has(&mut s));
        malakt_core::lock::enable(&mut s).unwrap();
        assert_eq!(named(&mut s, LOCK_NOW).name, "今すぐロック");
    }

    #[test]
    fn choosing_the_next_value_keeps_it_for_the_app() {
        let mut s = Store::open_in_memory().unwrap();
        for (key, shown) in [("AiAutoRun", "オン"), ("TaskAllDone", "変更なし")] {
            let row = named(&mut s, key);
            change(&mut s, row.field.as_deref().unwrap(), row.next().unwrap()).unwrap();
            assert_eq!(named(&mut s, key).shown(), shown, "{key}");
        }
        assert!(malakt_core::settings::AUTO_RUN.read(&s).unwrap());
        assert!(!s.task_prefs().unwrap().all_done_completes);
    }

    #[test]
    fn a_rule_of_the_autonomy_is_added_and_goes_round_the_levels() {
        let mut s = Store::open_in_memory().unwrap();
        add_rule(&mut s, "q7xk2mvp").unwrap();
        let key = "AiAutonomy.command.q7xk2mvp";
        let find = |s: &mut Store| {
            let all = entries(s, None, true).unwrap();
            all.into_iter().find(|e| e.key == key)
        };
        for shown in ["毎回確認", "拒否"] {
            let row = find(&mut s).unwrap();
            assert_eq!(row.shown(), shown);
            change(&mut s, AUTONOMY, row.next().unwrap()).unwrap();
        }
        assert_eq!(find(&mut s), None);
    }

    #[test]
    fn the_language_chosen_here_is_the_one_of_the_app() {
        let mut s = Store::open_in_memory().unwrap();
        let row = named(&mut s, LANGUAGE);
        assert_eq!(row.shown(), "日本語");
        change(&mut s, LANGUAGE, row.next().unwrap()).unwrap();
        let kept = s.setting(settings::LANGUAGE).unwrap();
        assert_eq!(kept.as_deref(), Some("en"));
    }

    #[test]
    fn the_keep_of_the_notices_is_chosen_here_for_the_app() {
        let mut s = Store::open_in_memory().unwrap();
        let row = named(&mut s, "NoticeKeep");
        assert_eq!(row.shown(), "1 週間");
        change(&mut s, row.field.as_deref().unwrap(), row.next().unwrap()).unwrap();
        assert_eq!(named(&mut s, "NoticeKeep").shown(), "1 か月");
        assert_eq!(
            s.notice_keep().unwrap(),
            malakt_core::notice::NoticeKeep::Month
        );
    }

    #[test]
    fn each_time_of_a_due_alert_is_turned_on_and_off() {
        let mut s = Store::open_in_memory().unwrap();
        let held = s.due_alert_standard().unwrap().timed;
        let row = entries(&mut s, None, false).unwrap().into_iter();
        let row = row
            .filter(|e| e.key.starts_with("AlertTimed."))
            .find(|e| e.shown() == "オフ")
            .unwrap();
        change(&mut s, row.field.as_deref().unwrap(), row.next().unwrap()).unwrap();
        assert_eq!(named(&mut s, &row.key).shown(), "オン");
        assert_eq!(s.due_alert_standard().unwrap().timed.len(), held.len() + 1);
    }
}
