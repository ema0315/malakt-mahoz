use anyhow::{bail, ensure, Context, Result};
use malakt_ai::{
    api::{self, Group},
    app_summary,
    settings_patch::SettingsPatch,
    tools::{MAX_CHOICES, MAX_CHOICE_CHARS},
    view_args::{arrange_columns, columns_json},
};
use malakt_core::{bots::BotPatch, columns, glyph, icon, Store};
use serde_json::{json, Value};

use crate::native::{appearance_form, change_settings};

pub(super) const CHOICE: &str = "ask_choice";

mod screens;

const READS: [&str; 5] = [
    "find_icons",
    "get_customization",
    "get_ai_settings",
    "list_plugins",
    super::jobs::CHECK,
];
const WRITES: [&str; 21] = [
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
    "set_list_view",
    "set_columns",
    "open_dialog",
    "lock",
    "set_app_icon",
    "run_plugin_command",
    "set_plugin_enabled",
    "set_plugin_setting",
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

const ROUTING: (&str, &str) = ("routing_model", "AiCoordinator");
const MINDS: [(&str, &str); 7] = [
    ("arrange", "AiArrange"),
    ("track", "AiTrack"),
    ("watch_enabled", "AiWatch"),
    ("watch_minutes", "AiWatchMinutes"),
    ("watch_instruction", "AiWatchInstruction"),
    ("auto_run", "AiAutoRun"),
    ROUTING,
];
const SEAT: [&str; 3] = ["provider", "model", "effort"];
const FACE: [(&str, &str); 2] = [("icon", "app.icon"), ("color", "app.icon_color")];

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
    let seat = SEAT.iter().filter(|_| name == "set_ai_settings");
    rows.into_iter()
        .map(|(arg, _)| *arg)
        .chain(seat.copied())
        .collect()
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
        "gh" => format!(
            "コマンドを実行: {}",
            crate::gh::line(args).unwrap_or_default()
        ),
        _ => app_summary::summary(name, args)
            .or_else(|| crate::plugins::tool_label(s, name))
            .unwrap_or_else(|| malakt_ai::tools::summary(name, args)),
    }
}

pub(super) const PLUGINS: [&str; 3] = [
    "run_plugin_command",
    "set_plugin_enabled",
    "set_plugin_setting",
];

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
        name if PLUGINS.contains(&name) => crate::plugins::target(s, args)?,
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
        "set_app_icon" => face(s)?,
        "set_columns" => columns_json(&columns::saved(s)?),
        "lock" => values(s, &screens::LOCKS)?,
        "run_plugin_command" | "set_plugin_enabled" | "set_plugin_setting" => {
            crate::plugins::stamp(s, args)?
        }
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
    let (saved, stock): (Vec<_>, Vec<_>) = themes(s)?
        .into_iter()
        .partition(|(id, _)| id.starts_with("saved-"));
    let stock = stock.into_iter().filter(|_| !own);
    let mut themes = saved.into_iter().chain(stock);
    themes
        .find(|(_, title)| title == name)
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

fn minds(s: &Store) -> Result<Value> {
    let form = crate::native::settings_values(s)?;
    let watch = crate::native::watch(s)?;
    let mut now = SettingsPatch {
        minutes: Some(watch.minutes),
        instruction: Some(watch.instruction),
        ..Default::default()
    };
    for (_, row) in MINDS {
        let patch = form
            .get(row)
            .and_then(|value| SettingsPatch::from_row(row, &json!(value)));
        now.switches
            .extend(patch.into_iter().flat_map(|patch| patch.switches));
    }
    let mut now = now.to_json();
    now[ROUTING.0] = json!(form.get(ROUTING.1));
    Ok(now)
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

fn put_minds(s: &mut Store, args: &Value) -> Result<()> {
    for arg in args
        .as_object()
        .context("変えるものを選んでください")?
        .keys()
    {
        ensure!(
            MINDS.iter().any(|(name, _)| name == arg),
            "{arg} は、この端末では変えられません"
        );
    }
    let patch = SettingsPatch::from_args(args).map_err(anyhow::Error::msg)?;
    if let Some(model) = args.get(ROUTING.0) {
        change(s, &[ROUTING], &json!({ROUTING.0: model}))?;
    }
    Ok(patch.write(s)?)
}

fn face(s: &Store) -> Result<Value> {
    let mut face = json!({});
    for (arg, key) in FACE {
        face[arg] = json!(s.setting(key)?);
    }
    Ok(face)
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
        "get_ai_settings" => minds(s)?,
        "list_plugins" => crate::plugins::listed(s)?,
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
            let seat = screens::seat(s, args)?;
            let mut rest = args.clone();
            if let Some(rest) = rest.as_object_mut() {
                rest.retain(|key, _| !SEAT.contains(&key.as_str()));
            }
            put_minds(s, &rest)?;
            let mut now = read(s, "get_ai_settings", args)?;
            if let Some(seat) = seat {
                for key in SEAT.iter().filter(|key| !seat[**key].is_null()) {
                    now[*key] = seat[*key].clone();
                }
                now["go"] = seat;
            }
            now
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
        "set_list_view" => screens::list(s, args)?,
        "set_columns" => {
            let mut now = columns::saved(s)?;
            arrange_columns(&mut now, args).map_err(anyhow::Error::msg)?;
            columns::save(s, &now)?;
            columns_json(&now)
        }
        "open_dialog" => screens::dialog(s, args)?,
        "lock" => screens::lock(s, args)?,
        "set_app_icon" => {
            let now = |key: &str| s.setting(key);
            let mut icon = picked(args, "icon", now(FACE[0].1)?);
            let color = picked(args, "color", now(FACE[1].1)?);
            known_icon(&icon)?;
            if icon.is_none() && args["color"].is_string() {
                icon = Some(screens::STOCK_ICON.to_owned());
            }
            s.set_setting(FACE[0].1, icon.as_deref())?;
            s.set_setting(FACE[1].1, color.as_deref())?;
            json!({"app_icon":icon,"app_icon_color":color,"go":{"go":"app_icon"}})
        }
        "run_plugin_command" => {
            let mut told = crate::plugins::command(s, args)?;
            if let Some(text) = told["copied"].as_str() {
                told["go"] = json!({"go":"copy","text":text,"notice":told["notice"]});
            }
            told
        }
        "set_plugin_enabled" => crate::plugins::switch(s, args)?,
        "set_plugin_setting" => crate::plugins::set(s, args)?,
        _ => bail!("「{name}」というツールはありません"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_core::columns::Column;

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
        write(&mut s, "save_theme", &json!({"name":"標準"})).unwrap();
        s.set_fonts(&["r7qk2m".into()]).unwrap();
        write(&mut s, "set_appearance", &json!({"accent":"#3727aa"})).unwrap();
        write(&mut s, "apply_theme", &json!({"name":"標準"})).unwrap();
        let now = read(&s, "get_customization", &json!({})).unwrap();
        assert_eq!(now["accent"], "#128ba8");
        write(&mut s, "delete_theme", &json!({"name":"標準"})).unwrap();
        s.set_fonts(&["r7qk2m".into()]).unwrap();
        write(&mut s, "apply_theme", &json!({"name":"標準"})).unwrap();
        assert!(s.fonts().unwrap().is_empty());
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
            (&json!(true), &json!(180))
        );
        assert!(confirms("set_ai_settings", &json!({"auto_run":true})));
        let space = s.create_workspace(None, "w5c8hz").unwrap();
        let shown = write(&mut s, "navigate", &json!({"to":space.id})).unwrap();
        assert_eq!(shown["go"], json!({"go":"list","scope":space.id}));
        assert_eq!(write(&mut s, "undo", &json!({})).unwrap()["done"], true);
        assert!(s.workspace(&space.id).is_err());
        assert_eq!(write(&mut s, "redo", &json!({})).unwrap()["done"], true);
    }

    #[test]
    fn a_bot_narrows_the_list_and_only_the_chosen_filters_change() {
        let mut s = Store::open_in_memory().unwrap();
        let person = s.create_person("k3vn8rtc", false).unwrap().id;
        let asked = json!({"assignee":person,"priority":"high","sort":"priority","tab":"closed"});
        let set = write(&mut s, "set_list_view", &asked).unwrap()["go"]["set"].take();
        assert_eq!(
            set,
            json!({"assignee":person,"priority":1,"sort":1,"tab":"closed"})
        );
        let cleared = json!({"clear_filters":true,"query":"q7xk2m","home_mine_only":true});
        let go = write(&mut s, "set_list_view", &cleared).unwrap()["go"].take();
        assert_eq!(go["mine"], true);
        assert_eq!(
            go["set"],
            json!({"q":"q7xk2m","status":"","assignee":"","priority":null,"label":null,"time":null,"role":""})
        );
    }

    #[test]
    fn what_a_bot_did_to_the_app_is_told_in_the_words_of_the_desktop() {
        let s = Store::open_in_memory().unwrap();
        for name in READS.iter().chain(&WRITES).chain([&CHOICE]) {
            let told = app_summary::summary(name, &json!({}));
            assert_eq!(Some(label(&s, name, &json!({}))), told, "{name}");
        }
        assert_eq!(
            label(&s, "set_list_view", &json!({"tab":"open"})),
            "一覧の表示を変更"
        );
        assert_eq!(
            label(&s, "open_dialog", &json!({"name":"notices"})),
            "ダイアログを開く"
        );
    }

    #[test]
    fn a_bot_hides_shows_and_moves_the_columns_of_the_list() {
        let mut s = Store::open_in_memory().unwrap();
        let asked = json!({
            "columns": [{"column":"due","shown":false}, {"column":"estimate","shown":true}],
            "order": ["comments", "status"],
        });
        let told = write(&mut s, "set_columns", &asked).unwrap();
        assert_eq!(told[0]["column"], "comments");
        let shown = columns::shown(&s).unwrap();
        assert_eq!(shown[..2], [Column::Comments, Column::Status]);
        assert!(shown.contains(&Column::Estimate) && !shown.contains(&Column::Due));
    }

    #[test]
    fn a_bot_opens_dialogs_and_the_lock_of_the_phone() {
        let mut s = Store::open_in_memory().unwrap();
        let space = s.create_workspace(None, "w5c8hz").unwrap().id;
        let task = s.add_task_in(None, "吾輩は猫である").unwrap().id;
        for (name, args, id) in [
            ("people", json!({}), ""),
            ("workspace_icon", json!({"workspace_id":space}), &*space),
            ("ticket", json!({"task_id":task}), &*task),
        ] {
            let mut asked = args;
            asked["name"] = json!(name);
            let opened = write(&mut s, "open_dialog", &asked).unwrap();
            assert_eq!(opened["go"], json!({"go":"dialog","name":name,"id":id}));
        }
        let now = write(&mut s, "lock", &json!({"action":"lock_now"})).unwrap();
        assert_eq!(now["go"], json!({"go":"lock"}));
        let on = write(&mut s, "lock", &json!({"action":"enable"})).unwrap();
        assert_eq!(on["go"], json!({"go":"lock_switch","on":true}));
        let chosen =
            json!({"action":"set_options","auto_lock_minutes":15,"locked_notices":"hidden"});
        let kept = write(&mut s, "lock", &chosen).unwrap();
        assert_eq!(
            kept,
            json!({"auto_lock_minutes":"15","locked_notices":"hidden"})
        );
        let never = json!({"action":"set_options","auto_lock_minutes":0});
        assert_eq!(
            write(&mut s, "lock", &never).unwrap()["auto_lock_minutes"],
            ""
        );
    }

    #[test]
    fn a_bot_changes_the_icon_of_the_app_and_its_own_model() {
        let mut s = Store::open_in_memory().unwrap();
        let worn = write(&mut s, "set_app_icon", &json!({"color":"teal"})).unwrap();
        assert_eq!(worn["go"], json!({"go":"app_icon"}));
        assert_eq!(s.setting("app.icon").unwrap().as_deref(), Some("folder"));
        assert_eq!(
            s.setting("app.icon_color").unwrap().as_deref(),
            Some("teal")
        );
        write(&mut s, "set_app_icon", &json!({"icon":null,"color":null})).unwrap();
        assert_eq!(s.setting("app.icon").unwrap(), None);
        let chosen = json!({"provider":"claude","model":"y9fz3wqd","effort":"high","routing_model":"t4hz9w"});
        let now = write(&mut s, "set_ai_settings", &chosen).unwrap();
        assert_eq!(
            now["go"],
            json!({"go":"mind","provider":"claude","model":"y9fz3wqd","effort":"high"})
        );
        assert_eq!(now["routing_model"], "t4hz9w");
        assert!(write(&mut s, "set_ai_settings", &json!({"provider":"q7xk2m"})).is_err());
    }

    #[test]
    fn a_bot_runs_and_sets_a_plugin_after_the_user_enables_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("k3vn8rtc")).unwrap();
        let task = s.add_task_in(None, "吾輩は猫である").unwrap().id;
        let listed = read(&s, "list_plugins", &json!({})).unwrap()["plugins"][0].take();
        assert_eq!(listed["state"], "off");
        let id = listed["id"].clone();
        let run = json!({"plugin_id":id,"command_id":listed["commands"][0]["id"],"task_id":task});
        assert!(write(&mut s, "run_plugin_command", &run).is_err());
        let asked = json!({"plugin_id":id,"enabled":true});
        let asked = write(&mut s, "set_plugin_enabled", &asked).unwrap();
        assert_eq!(asked["go"], json!({"go":"approve_plugin","id":"bundled"}));
        let hash = [("id".to_owned(), "bundled".to_owned())];
        crate::plugins::manage(&mut s, "enable", hash.into()).unwrap();
        let told = write(&mut s, "run_plugin_command", &run).unwrap();
        assert!(told["copied"].as_str().unwrap().contains("吾輩は猫である"));
        assert_eq!(told["go"]["text"], told["copied"]);
        let fields = listed["settings"].as_array().unwrap();
        let toggle = fields.iter().find(|f| f["type"] == "toggle").unwrap();
        let turned = toggle["value"] != true;
        let set = json!({"plugin_id":id,"setting_id":toggle["id"],"value":turned.to_string()});
        let now = write(&mut s, "set_plugin_setting", &set).unwrap()["plugins"][0].take();
        let mut fields = now["settings"].as_array().unwrap().iter();
        let kept = fields.find(|f| f["id"] == toggle["id"]).unwrap();
        assert_eq!(
            (&now["state"], &kept["value"]),
            (&json!("on"), &json!(turned))
        );
        let off = json!({"plugin_id":id,"enabled":false});
        write(&mut s, "set_plugin_enabled", &off).unwrap();
        let now = read(&s, "list_plugins", &json!({})).unwrap();
        assert_eq!(now["plugins"][0]["state"], "off");
    }
}
