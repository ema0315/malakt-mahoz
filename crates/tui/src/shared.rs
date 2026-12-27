use malakt_core::Store;
use malakt_screens::{native, screen::View};
use malakt_words::say;
use serde_json::Value;

use crate::head;

pub const DOTS: &str = "tui.dots";
pub const PANE_KEYS: &str = "panes.keys";
pub const AUTO_LOCK: &str = "lock.auto_minutes";
pub const LOCAL_URL: &str = "ai.local.url";

const IN_A_TERMINAL: [&str; 13] = [
    "TaskStatus",
    "TaskPriority",
    "TaskAssignee",
    "TaskDue",
    "TaskWorkspace",
    "TaskAllDone",
    "DueFormat",
    "AiServer",
    "AiAutoRun",
    "AiArrange",
    "AiTrack",
    "AutoLock",
    "PaneKeys",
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
        "AutoLock" => AUTO_LOCK,
        id => id,
    };
    let own = [LOCAL_URL, PANE_KEYS, AUTO_LOCK].contains(&key);
    let mut choices: Vec<(String, String)> = list(&row["choices"])
        .iter()
        .map(|c| (text(&c["id"]), text(&c["name"])))
        .collect();
    if row["look"] == "switch" {
        choices = vec![
            ("false".into(), say!("オフ").into()),
            ("true".into(), say!("オン").into()),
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

fn own(key: &str, name: &str) -> Setting {
    Setting {
        key: key.into(),
        name: name.into(),
        ..Setting::default()
    }
}

pub fn entries(store: &mut Store, bot: Option<&str>) -> malakt_core::Result<Vec<Setting>> {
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
            let mut found = entry(shown.iter().copied().find(|r| r["id"] == id).unwrap_or(row));
            found.name = text(&row["name"]);
            found.heading = name.take().map(|name| match shared.take() {
                Some(shared) => format!("{shared}\n{name}"),
                None => name,
            });
            all.push(found);
        }
    }
    Ok(all)
}

pub fn change(store: &mut Store, field: &str, value: &str) -> malakt_core::Result<()> {
    native::as_desktop(|| native::change_settings(store, field, value.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(store: &mut Store, key: &str) -> Setting {
        let all = entries(store, None).unwrap();
        all.into_iter().find(|e| e.key == key).unwrap()
    }

    #[test]
    fn the_shared_settings_follow_the_names_and_order_of_the_app() {
        let mut s = Store::open_in_memory().unwrap();
        let all = entries(&mut s, None).unwrap();
        let keys: Vec<&str> = all.iter().skip(4).map(|e| e.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "TaskStatus",
                "TaskPriority",
                "TaskAssignee",
                "TaskDue",
                "TaskWorkspace",
                "TaskAllDone",
                "DueFormat",
                LOCAL_URL,
                "AiAutoRun",
                "AiArrange",
                "AiTrack",
                AUTO_LOCK,
                PANE_KEYS
            ]
        );
        let headings: Vec<&str> = all.iter().filter_map(|e| e.heading.as_deref()).collect();
        assert_eq!(
            headings,
            [
                "ターミナル版",
                "AI",
                "アプリと共通\nタスク",
                "AI",
                "セキュリティ",
                "キー操作"
            ]
        );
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
}
