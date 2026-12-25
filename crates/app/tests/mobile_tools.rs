use std::collections::{BTreeMap, BTreeSet};

use malakt_ai::api::{tools, Group};
use malakt_core::Store;
use serde_json::Value;

const FOR_WINDOWS_AND_PANES_OF_THE_PC: &[&str] = &[
    "get_screen",
    "set_panels",
    "pane",
    "open_window",
    "set_on_top",
    "open_terminal",
    "browser",
    "tab_groups",
    "read_browser",
    "apply_layout",
    "set_appearance.overlay",
    "terminal.group",
];

const CHOSEN_IN_THE_SETTINGS_OF_THE_PHONE: &[&str] = &["terminal.shell"];

const FOR_FILES_OF_THE_PC: &[&str] = &[
    "import_tasks",
    "add_attachment",
    "add_schedule_attachment",
    "stage_files",
    "import_staged_artifacts",
    "export_data",
    "import_data",
    "set_workspace_icon.image_path",
    "set_bot_icon.image_path",
    "plugin_folder",
    "set_plugin_default_folder",
];

const FOR_THE_OS_OF_THE_PC: &[&str] = &[
    "set_app_options",
    "update_now",
    "list_fonts",
    "set_appearance.font",
    "set_appearance.fonts",
    "set_appearance.mono_fonts",
    "set_ai_settings.catch_os",
    "set_ai_settings.catch_browser",
];

const DONE_BY_ANOTHER_TOOL_ON_THE_PHONE: &[(&str, &str)] = &[
    ("github_fetch", "gh"),
    ("repo_fetch", "gh"),
    ("run_agent", "run_shell"),
    ("run_agents", "run_shell"),
];

const STILL_MISSING_ON_THE_PHONE: &[&str] = &[
    "ask_bot",
    "slack_fetch",
    "set_list_view",
    "set_columns",
    "open_dialog",
    "lock",
    "set_app_icon",
    "set_ai_settings.provider",
    "set_ai_settings.model",
    "set_ai_settings.effort",
    "set_ai_settings.routing_model",
    "set_ai_settings.browser_links",
    "set_ai_settings.slack_browser",
    "read_context_pool",
    "compact_context",
    "check_github",
    "list_plugins",
    "run_plugin_command",
    "set_plugin_enabled",
    "set_plugin_setting",
    "terminal.resume",
    "terminal.session",
];

fn args(schema: &Value) -> BTreeSet<String> {
    let fields = schema["properties"].as_object();
    fields.into_iter().flat_map(|f| f.keys().cloned()).collect()
}

fn phone_tools() -> BTreeMap<String, BTreeSet<String>> {
    let mut s = Store::open_in_memory().unwrap();
    s.ensure_self().unwrap();
    let mut phone: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for tool in malakt_mobile::bot_tools(&s).unwrap() {
        let name = tool["name"].as_str().unwrap().to_owned();
        let own = phone.entry(name).or_default();
        for schema in ["inputSchema", "input_schema"] {
            own.extend(args(&tool[schema]));
        }
    }
    phone
}

#[test]
fn a_bot_on_the_phone_has_every_tool_of_the_desktop_but_the_listed_ones() {
    let phone = phone_tools();
    let mut absent = BTreeSet::new();
    for tool in tools().iter().filter(|t| t.group != Group::Mcp) {
        let Some(has) = phone.get(tool.name) else {
            absent.insert(tool.name.to_owned());
            continue;
        };
        let lacks = args(&tool.schema).into_iter().filter(|a| !has.contains(a));
        absent.extend(lacks.map(|arg| format!("{}.{arg}", tool.name)));
    }
    let replaced = DONE_BY_ANOTHER_TOOL_ON_THE_PHONE;
    let listed: BTreeSet<String> = [
        FOR_WINDOWS_AND_PANES_OF_THE_PC,
        FOR_FILES_OF_THE_PC,
        FOR_THE_OS_OF_THE_PC,
        CHOSEN_IN_THE_SETTINGS_OF_THE_PHONE,
        STILL_MISSING_ON_THE_PHONE,
    ]
    .concat()
    .into_iter()
    .chain(replaced.iter().map(|(name, _)| *name))
    .map(str::to_owned)
    .collect();
    let new: Vec<_> = absent.difference(&listed).collect();
    assert!(new.is_empty(), "スマホの bot にない道具: {new:?}");
    let stale: Vec<_> = listed.difference(&absent).collect();
    assert!(stale.is_empty(), "一覧から外す道具: {stale:?}");
    for (name, other) in replaced {
        assert!(phone.contains_key(*other), "{name} の代わりの {other}");
    }
}
