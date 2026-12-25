use anyhow::{bail, ensure, Context, Result};
use malakt_ai::{
    api::{self, Group},
    tools::{MAX_CHOICES, MAX_CHOICE_CHARS},
};
use malakt_core::{bots::BotPatch, glyph, icon, Store};
use serde_json::{json, Value};

use crate::native::{appearance_form, change_settings};

pub(super) const CHOICE: &str = "ask_choice";

const READS: [&str; 4] = [
    "find_icons",
    "get_customization",
    "get_ai_settings",
    super::jobs::CHECK,
];
const WRITES: [&str; 13] = [
    "undo",
    "redo",
    "set_workspace_icon",
    "set_bot_icon",
    "apply_theme",
    "save_theme",
    "rename_theme",
    "delete_theme",
    "set_appearance",
    "set_ai_settings",
    "navigate",
    "open_task",
    "close_task",
];

const LOOKS: [(&str, &str); 14] = [
    ("mode", "theme"),
    ("scene", "Scene"),
    ("clear", "Clear"),
    ("blur", "Blur"),
    ("cards", "Cards"),
    ("floating", "Float"),
    ("density", "density"),
    ("text_size", "TextZoom"),
    ("feel", "Feel"),
    ("due_format", "DueFormat"),
    ("accent", "Accent"),
    ("light_background", "Light"),
    ("dark_background", "Dark"),
    ("app_name", "AppName"),
];
const SHOWN: (&str, &str) = ("show_app_name", "AppNameShown");

const MINDS: [(&str, &str); 6] = [
    ("arrange", "AiArrange"),
    ("track", "AiTrack"),
    ("watch_enabled", "AiWatch"),
    ("watch_minutes", "AiWatchMinutes"),
    ("watch_instruction", "AiWatchInstruction"),
    ("auto_run", "AiAutoRun"),
];

pub(super) fn writes(name: &str) -> bool {
    WRITES.contains(&name)
}

pub(super) fn reads(name: &str) -> bool {
    READS.contains(&name)
}

fn kept(name: &str) -> Vec<&'static str> {
    let rows = match name {
        "set_appearance" => LOOKS.iter().chain([&SHOWN]).collect(),
        "set_ai_settings" => MINDS.iter().collect(),
        _ => Vec::new(),
    };
    rows.into_iter().map(|(arg, _)| *arg).collect()
}

fn definitions(names: &[&str]) -> Vec<Value> {
    let known = names.iter().filter_map(|name| api::tool(Group::App, name));
    known
        .map(|tool| {
            let mut schema = json!(tool.schema);
            let kept = kept(tool.name);
            if let Some(fields) = schema["properties"].as_object_mut() {
                fields.retain(|key, _| key != "image_path");
                fields.retain(|key, _| kept.is_empty() || kept.contains(&key.as_str()));
            }
            json!({"name":tool.name,"description":tool.description,"inputSchema":schema})
        })
        .collect()
}

pub(super) fn read_definitions() -> Vec<Value> {
    definitions(&READS)
}

pub(super) fn write_definitions() -> Vec<Value> {
    definitions(&WRITES)
}

pub(super) fn choice_definition() -> Option<Value> {
    definitions(&[CHOICE]).pop()
}

pub(super) fn label(s: &Store, name: &str, args: &Value) -> String {
    match name {
        "find_icons" => format!(
            "アイコンを検索: {}",
            args["query"].as_str().unwrap_or_default()
        ),
        "get_customization" => "カスタマイズを取得".into(),
        "get_ai_settings" => "AI の設定を取得".into(),
        super::jobs::CHECK => "定期チェック".into(),
        "gh" => format!(
            "コマンドを実行: {}",
            crate::gh::line(args).unwrap_or_default()
        ),
        _ => crate::plugins::tool_label(s, name)
            .unwrap_or_else(|| malakt_ai::tools::summary(name, args)),
    }
}

pub(super) fn confirms(name: &str, args: &Value) -> bool {
    name == "delete_theme" || name == "set_ai_settings" && args["auto_run"] == true
}

pub(super) fn target(s: &Store, name: &str, args: &Value) -> Result<String> {
    let text = |key: &str| args[key].as_str().unwrap_or_default().to_owned();
    Ok(match name {
        "set_workspace_icon" => s.workspace(&text("id"))?.name,
        "set_bot_icon" => s.ai_bot(&text("id"))?.name,
        "open_task" => s.task(&text("id"))?.title,
        "navigate" => match text("to").as_str() {
            "home" => "ホーム".into(),
            "all" => "すべてのタスク".into(),
            "unfiled" => "未所属".into(),
            id => s.workspace(id)?.name,
        },
        "apply_theme" | "save_theme" | "rename_theme" | "delete_theme" => text("name"),
        _ => String::new(),
    })
}

pub(super) fn state(s: &Store, name: &str, args: &Value) -> Result<Option<Value>> {
    let id = args["id"].as_str().unwrap_or_default();
    Ok(Some(match name {
        "set_workspace_icon" => {
            let now = s.workspace(id)?;
            json!([now.icon, now.color])
        }
        "set_bot_icon" => {
            let now = s.ai_bot(id)?;
            json!([now.icon, now.color])
        }
        "apply_theme" | "save_theme" | "rename_theme" | "delete_theme" | "set_appearance" => {
            json!([
                values(s, &LOOKS)?,
                values(s, &[SHOWN])?,
                appearance_form(s)?["choices"]
            ])
        }
        "set_ai_settings" => values(s, &MINDS)?,
        _ => return Ok(None),
    }))
}

pub(super) fn options(args: &Value) -> Result<Vec<String>> {
    let options = args["options"].as_array().context("options が必要です")?;
    let options: Vec<String> = options
        .iter()
        .filter_map(|option| Some(option.as_str()?.trim().to_owned()))
        .filter(|option| !option.is_empty())
        .collect();
    ensure!(
        (2..=MAX_CHOICES).contains(&options.len()),
        "選択肢は 2〜{MAX_CHOICES} 個にしてください"
    );
    ensure!(
        options
            .iter()
            .all(|o| o.chars().count() <= MAX_CHOICE_CHARS),
        "選択肢は 1 つ {MAX_CHOICE_CHARS} 文字までにしてください"
    );
    Ok(options)
}

fn themes(s: &Store) -> Result<Vec<(String, String)>> {
    let form = appearance_form(s)?;
    let choices = form["choices"].as_array().cloned().unwrap_or_default();
    let named = choices.iter().filter(|choice| choice["id"] != "custom");
    Ok(named
        .filter_map(|c| Some((c["id"].as_str()?.to_owned(), c["name"].as_str()?.to_owned())))
        .collect())
}

fn theme(s: &Store, name: &str, own: bool) -> Result<String> {
    let mut themes = themes(s)?.into_iter();
    let found = themes.find(|(id, title)| title == name && (!own || id.starts_with("saved-")));
    found
        .map(|(id, _)| id)
        .with_context(|| format!("テーマに「{name}」はありません"))
}

fn values(s: &Store, rows: &[(&str, &str)]) -> Result<Value> {
    let form = crate::native::settings_values(s)?;
    let rows = rows
        .iter()
        .map(|(arg, key)| ((*arg).to_owned(), json!(form.get(*key))));
    Ok(Value::Object(rows.collect()))
}

fn change(s: &mut Store, rows: &[(&str, &str)], args: &Value) -> Result<()> {
    for (arg, value) in args.as_object().context("変えるものを選んでください")? {
        let (_, key) = rows
            .iter()
            .find(|(name, _)| name == arg)
            .with_context(|| format!("{arg} は、この端末では変えられません"))?;
        let value = match value {
            Value::Null => String::new(),
            Value::String(text) if matches!(text.as_str(), "none" | "standard") => {
                match arg.as_str() {
                    "scene" | "feel" => String::new(),
                    _ => text.clone(),
                }
            }
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        change_settings(s, key, value)?;
    }
    Ok(())
}

fn picked(args: &Value, key: &str, now: Option<String>) -> Option<String> {
    match args.get(key) {
        None => now,
        Some(value) => value
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned),
    }
}

fn known_icon(icon: &Option<String>) -> Result<()> {
    if let Some(name) = icon {
        ensure!(
            icon::is_custom(name) || glyph::svg(name).is_some(),
            "アイコン「{name}」はありません。find_icons で探してください"
        );
    }
    Ok(())
}

pub(super) fn read(s: &Store, name: &str, args: &Value) -> Result<Value> {
    Ok(match name {
        "find_icons" => {
            let limit = args["limit"].as_u64().unwrap_or(30).clamp(1, 100) as usize;
            let query = args["query"].as_str().context("query が必要です")?;
            json!(glyph::search(query, None, &[], limit))
        }
        "get_customization" => {
            let mut now = values(s, &LOOKS)?;
            now[SHOWN.0] = values(s, &[SHOWN])?[SHOWN.0].take();
            let themes = themes(s)?.into_iter();
            now["themes"] = themes.map(|(_, name)| name).collect();
            now
        }
        "get_ai_settings" => values(s, &MINDS)?,
        _ => bail!("「{name}」というツールはありません"),
    })
}

pub(super) fn write(s: &mut Store, name: &str, args: &Value) -> Result<Value> {
    let text = |key: &str| -> Result<String> {
        let text = args[key].as_str().map(str::trim).unwrap_or_default();
        ensure!(!text.is_empty(), "{key} が必要です");
        Ok(text.to_owned())
    };
    Ok(match name {
        "undo" => json!({"done":s.undo()?}),
        "redo" => json!({"done":s.redo()?}),
        "set_workspace_icon" => {
            let now = s.workspace(&text("id")?)?;
            let (icon, color) = (
                picked(args, "icon", now.icon),
                picked(args, "color", now.color),
            );
            known_icon(&icon)?;
            let saved = s.set_workspace_icon(&now.id, icon.as_deref(), color.as_deref())?;
            json!({"id":saved.id,"icon":saved.icon,"color":saved.color})
        }
        "set_bot_icon" => {
            let now = s.ai_bot(&text("id")?)?;
            let (icon, color) = (
                picked(args, "icon", now.icon),
                picked(args, "color", now.color),
            );
            known_icon(&icon)?;
            let patch = BotPatch {
                icon: Some(icon),
                color: Some(color),
                ..Default::default()
            };
            let saved = s.update_ai_bot(&now.id, &patch)?;
            json!({"id":saved.id,"icon":saved.icon,"color":saved.color})
        }
        "apply_theme" => {
            let id = theme(s, &text("name")?, false)?;
            change_settings(s, "preset", id)?;
            json!({"applied":args["name"]})
        }
        "save_theme" => {
            change_settings(s, "presetName", text("name")?)?;
            json!({"saved":args["name"]})
        }
        "rename_theme" => {
            let id = theme(s, &text("name")?, true)?;
            change_settings(s, &format!("rename.{id}"), text("new_name")?)?;
            json!({"renamed":args["new_name"]})
        }
        "delete_theme" => {
            let id = theme(s, &text("name")?, true)?;
            change_settings(s, &format!("remove.{id}"), text("name")?)?;
            json!({"deleted":args["name"]})
        }
        "set_appearance" => {
            let rows: Vec<_> = LOOKS.into_iter().chain([SHOWN]).collect();
            change(s, &rows, args)?;
            read(s, "get_customization", args)?
        }
        "set_ai_settings" => {
            change(s, &MINDS, args)?;
            read(s, "get_ai_settings", args)?
        }
        "navigate" => {
            let to = text("to")?;
            target(s, name, args)?;
            let go = match to.as_str() {
                "home" => json!({"go":"home"}),
                _ => json!({"go":"list","scope":to}),
            };
            json!({"shown":to,"go":go})
        }
        "open_task" => {
            let task = s.task(&text("id")?)?;
            json!({"opened":task.title,"go":{"go":"task","id":task.id}})
        }
        "close_task" => json!({"closed":true,"go":{"go":"close_task"}}),
        _ => bail!("「{name}」というツールはありません"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_defined_for_the_phone_without_files_of_the_pc() {
        assert_eq!(read_definitions().len(), READS.len());
        assert_eq!(write_definitions().len(), WRITES.len());
        let all = json!(write_definitions()).to_string();
        assert!(!all.contains("\"image_path\":") && !all.contains("\"mono_fonts\":"));
    }

    #[test]
    fn a_bot_changes_the_look_and_its_icon_and_keeps_themes() {
        let mut s = Store::open_in_memory().unwrap();
        let look = json!({"mode":"dark","accent":"#128ba8","density":"compact","scene":"sky","cards":true});
        let now = write(&mut s, "set_appearance", &look).unwrap();
        assert_eq!(
            (&now["mode"], &now["scene"]),
            (&json!("dark"), &json!("sky"))
        );
        write(&mut s, "save_theme", &json!({"name":"q7xk2m"})).unwrap();
        write(
            &mut s,
            "set_appearance",
            &json!({"scene":"none","accent":null}),
        )
        .unwrap();
        let named = json!({"name":"q7xk2m","new_name":"t4hz9w"});
        write(&mut s, "rename_theme", &named).unwrap();
        write(&mut s, "apply_theme", &json!({"name":"t4hz9w"})).unwrap();
        let now = read(&s, "get_customization", &json!({})).unwrap();
        assert_eq!(
            (&now["accent"], &now["scene"]),
            (&json!("#128ba8"), &json!("sky"))
        );
        write(&mut s, "delete_theme", &json!({"name":"t4hz9w"})).unwrap();
        let now = read(&s, "get_customization", &json!({})).unwrap();
        assert!(!now["themes"].to_string().contains("t4hz9w"));
        let found = read(&s, "find_icons", &json!({"query":"cat"})).unwrap();
        let bot = s.create_ai_bot("b3nq8r", "").unwrap();
        let icon = json!({"id":bot.id,"icon":found[0],"color":"teal"});
        write(&mut s, "set_bot_icon", &icon).unwrap();
        assert_eq!(
            s.ai_bot(&bot.id).unwrap().icon,
            found[0].as_str().map(str::to_owned)
        );
    }

    #[test]
    fn a_bot_changes_what_the_ai_does_by_itself_and_undoes() {
        let mut s = Store::open_in_memory().unwrap();
        let chosen = json!({"arrange":true,"watch_minutes":180});
        let now = write(&mut s, "set_ai_settings", &chosen).unwrap();
        assert_eq!(
            (&now["arrange"], &now["watch_minutes"]),
            (&json!("true"), &json!("180"))
        );
        assert!(confirms("set_ai_settings", &json!({"auto_run":true})));
        let space = s.create_workspace(None, "w5c8hz").unwrap();
        let shown = write(&mut s, "navigate", &json!({"to":space.id})).unwrap();
        assert_eq!(shown["go"], json!({"go":"list","scope":space.id}));
        assert_eq!(write(&mut s, "undo", &json!({})).unwrap()["done"], true);
        assert!(s.workspace(&space.id).is_err());
        assert_eq!(write(&mut s, "redo", &json!({})).unwrap()["done"], true);
    }
}
