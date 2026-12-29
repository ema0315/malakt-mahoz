use gpui_kit::*;
use malakt_core::panes::Keys;
use malakt_core::view;
use serde_json::{json, Value};

use super::Remote;
use crate::autostart::{self, Launcher};
use crate::download_rules::Rules;
use crate::{browser, db, downloads, panes, reminders, term, update};

pub(super) const ROWS: [&str; 9] = [
    "PcAutostart",
    "PcAutoUpdate",
    "PcEarlyUpdate",
    "PcDownload0",
    "PcDownload1",
    "PcDownload2",
    "PcBrowserData",
    "PcReminders",
    "PaneKeys",
];

fn switch(on: bool) -> Value {
    json!({"look": "switch", "value": on.to_string()})
}

fn text(value: &str, hint: &str, changed: bool) -> Value {
    json!({
        "look": "text", "value": value, "hint": hint, "standard": "", "changed": changed,
    })
}

fn scheme(cx: &App) -> Keys {
    let code = db::shared(cx).read(cx).store.setting(panes::KEYS_SETTING);
    Keys::from_code(&code.ok().flatten().unwrap_or_default())
}

pub(super) fn drawn(id: &str, cx: &App) -> Option<Value> {
    let rules = &downloads::shared(cx).read(cx).rules;
    Some(match id {
        "PcAutostart" if !cx.has_global::<Launcher>() || !autostart::available(cx) => return None,
        "PcAutostart" => switch(autostart::enabled(cx)),
        "PcAutoUpdate" => switch(update::enabled(cx)),
        "PcEarlyUpdate" => switch(update::early(cx)),
        "PcDownload0" => {
            let shown = downloads::root_dir(cx).display().to_string();
            text(&shown, "~/", rules.folder.is_some())
        }
        "PcDownload1" => switch(rules.ask),
        "PcDownload2" => {
            let pattern = rules.subfolder.as_deref().unwrap_or_default();
            text(pattern, "yyyy-mm-dd", rules.subfolder.is_some())
        }
        "PcBrowserData" => {
            let size = term::shared(cx).read(cx).usage;
            json!({"look": "wipe", "text": size.map(view::format_bytes).unwrap_or_default()})
        }
        "PcReminders" => switch(reminders::enabled(cx)),
        "PaneKeys" => {
            let choice = |keys: Keys| json!({"id": keys.code(), "name": keys.label()});
            json!({
                "look": "chips", "value": scheme(cx).code(), "choices": Keys::ALL.map(choice),
            })
        }
        _ => return None,
    })
}

fn rules(id: &str, value: &str, cx: &App) -> Rules {
    let rules = downloads::shared(cx).read(cx).rules.clone();
    let typed = (!value.is_empty()).then(|| value.to_owned());
    match id {
        "PcDownload0" => Rules {
            folder: typed.map(|path| malakt_ai::tools::expand_dir(&path)),
            ..rules
        },
        "PcDownload1" => Rules {
            ask: value == "true",
            ..rules
        },
        _ => Rules {
            subfolder: typed,
            ..rules
        },
    }
}

impl Remote {
    pub(super) fn set_own(&mut self, id: &str, value: &str, cx: &mut App) -> Result<(), String> {
        let on = value == "true";
        match id {
            "PcAutostart" => autostart::set_enabled(on, cx)?,
            "PcAutoUpdate" => update::set_enabled(on, cx)?,
            "PcEarlyUpdate" => update::set_early(on, cx)?,
            "PcReminders" => reminders::set_enabled(on, cx).map_err(|e| e.to_string())?,
            "PcBrowserData" => {
                term::shared(cx).update(cx, |terms, cx| terms.clear_browser_data(cx))?;
                browser::count_usage(cx);
            }
            "PaneKeys" => db::shared(cx).update(cx, |db, cx| {
                let code = Keys::from_code(value).code();
                cx.notify();
                let saved = db.store.set_setting(panes::KEYS_SETTING, Some(code));
                saved.map_err(|e| e.to_string())
            })?,
            _ => {
                let rules = rules(id, value, cx);
                downloads::shared(cx).update(cx, |d, cx| d.set_rules(rules, cx))?;
            }
        }
        cx.refresh_windows();
        Ok(())
    }
}
