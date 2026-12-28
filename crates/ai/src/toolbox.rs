use serde_json::{json, Value};

use crate::wire::{ToolCall, ToolDef};

pub const READ_TOOLS: &str = "read_tools";

pub const USE_TOOL: &str = "use_tool";

pub const DELEGATE: &str = "delegate";

const TALK_ONLY: [&str; 5] = [
    DELEGATE,
    "react_to_message",
    "ask_choice",
    "read_context_pool",
    "compact_context",
];

pub const CORE: [&str; 12] = [
    "list_workspaces",
    "list_tasks",
    "get_task",
    "create_task",
    "update_task",
    "add_comment",
    "get_screen",
    "list_ai_skills",
    "compact_context",
    "react_to_message",
    "ask_choice",
    "read_context_pool",
];

const LIGHT: [&str; 12] = [
    DELEGATE,
    "list_workspaces",
    "list_tasks",
    "get_task",
    "create_task",
    "update_task",
    "add_comment",
    "remember_for_bot",
    "react_to_message",
    "ask_choice",
    "read_context_pool",
    "compact_context",
];

const LINE_CHARS: usize = 60;

pub fn gist(description: &str) -> String {
    let first = description
        .split_inclusive(['。', '\n'])
        .next()
        .unwrap_or(description)
        .trim();
    let count = first.chars().count();
    if count <= LINE_CHARS {
        first.to_owned()
    } else {
        format!("{}…", first.chars().take(LINE_CHARS).collect::<String>())
    }
}

fn index_line(tool: &ToolDef) -> String {
    let name = tool.name.as_ref();
    if !crate::api::tools().iter().any(|t| {
        t.group != crate::api::Group::Mcp && t.name == name && t.description == tool.description
    }) {
        return format!("{name}: {}", gist(&tool.description));
    }
    let hint = match name {
        "update_workspace" => "rename, move, reorder",
        "issue_ticket" | "revoke_tickets" => "task completion",
        "list_categories" => "task labels",
        "get_workspace_settings" | "update_workspace_settings" => "base date, task defaults",
        "update_ai_bot" => "bot profile and instructions",
        "get_time_stats" => "estimated vs actual time",
        "set_time_basis" => "duration start and end",
        "create_catch_rule" => "external notifications",
        "get_done_notices" | "set_done_notices" => "completion ticket notifications",
        "navigate" => "open app screen",
        "pane" => "split view",
        "set_on_top" => "keep window above others",
        "browser" => "control in-app browser",
        "read_browser" => "URL, title, selection, text, WebMCP tools",
        "call_page_tool" => "call a WebMCP tool of the page",
        "terminal" => "interactive CLI",
        "update_now" => "install downloaded update and restart",
        "get_customization" => "themes, layouts, appearance",
        "apply_theme" => "built-in or saved theme",
        "set_appearance" => "colors, fonts, density, background",
        "set_ai_settings" => "bot settings",
        "set_auto_rules" => "what runs without asking",
        "check_github" => "run scheduled check now",
        "plugin_folder" => "add or remove search path",
        _ => return name.to_owned(),
    };
    format!("{name}: {hint}")
}

pub fn index(tools: &[ToolDef]) -> String {
    tools.iter().map(index_line).collect::<Vec<_>>().join("\n")
}

pub fn offered(all: Vec<ToolDef>) -> Vec<ToolDef> {
    let (mut sent, rest): (Vec<ToolDef>, Vec<ToolDef>) = all
        .into_iter()
        .partition(|t| CORE.contains(&t.name.as_ref()));
    brief(&mut sent);
    if rest.is_empty() {
        return sent;
    }
    let mut sent = with_the_rest(sent, &rest);
    sent.push(delegate());
    sent
}

pub fn is_talking(tools: &[ToolDef]) -> bool {
    tools.iter().any(|t| t.name == DELEGATE) && !tools.iter().any(|t| t.name == READ_TOOLS)
}

pub fn talking(sent: &[ToolDef], all: Vec<ToolDef>) -> Option<Vec<ToolDef>> {
    if !sent.iter().any(|t| t.name == DELEGATE) {
        return None;
    }
    let light = |t: &ToolDef| LIGHT.contains(&t.name.as_ref());
    let mut talking: Vec<ToolDef> = sent.iter().filter(|t| light(t)).cloned().collect();
    let known = |name: &str| sent.iter().any(|t| t.name == name);
    let more: Vec<ToolDef> = all
        .into_iter()
        .filter(|t| light(t) && !known(&t.name))
        .collect();
    talking.extend(more);
    Some(talking)
}

pub fn alone(sent: &[ToolDef], all: Vec<ToolDef>) -> Option<Vec<ToolDef>> {
    let light = talking(sent, all)?;
    let mut alone: Vec<ToolDef> = sent
        .iter()
        .filter(|t| t.name != DELEGATE)
        .cloned()
        .collect();
    let more: Vec<ToolDef> = light
        .into_iter()
        .filter(|t| t.name != DELEGATE && !sent.iter().any(|s| s.name == t.name))
        .collect();
    alone.extend(more);
    Some(alone)
}

pub fn worker(all: Vec<ToolDef>, wanted: &[&str]) -> Vec<ToolDef> {
    let named: &[&str] = if wanted.is_empty() { &CORE } else { wanted };
    let (mut sent, rest): (Vec<ToolDef>, Vec<ToolDef>) = all
        .into_iter()
        .filter(|t| !TALK_ONLY.contains(&t.name.as_ref()))
        .partition(|t| named.contains(&t.name.as_ref()));
    brief(&mut sent);
    if rest.is_empty() {
        return sent;
    }
    with_the_rest(sent, &rest)
}

fn with_the_rest(mut sent: Vec<ToolDef>, rest: &[ToolDef]) -> Vec<ToolDef> {
    sent.push(ToolDef {
        name: READ_TOOLS.into(),
        description: format!(
            "Read definitions once per chat before calling these tools via {USE_TOOL}. Request only the names you need, all of them in one call: every extra round resends the conversation.\n{}",
            index(rest)
        )
        .into(),
        schema: json!({
            "type": "object",
            "properties": {
                "names": {"type": "array", "items": {"type": "string"}}
            },
            "required": ["names"],
            "additionalProperties": false
        }),
    });
    sent.push(ToolDef {
        name: USE_TOOL.into(),
        description: format!(
            "Call a tool by name with args matching its schema from {READ_TOOLS}."
        )
        .into(),
        schema: json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "args": {"type": "object"}
            },
            "required": ["name", "args"],
            "additionalProperties": false
        }),
    });
    sent
}

const BRIEFS: &str = include_str!("core_tools.json");

const SAME_FIELDS: &str = "Field meanings are the same as create_task.";

fn brief(sent: &mut [ToolDef]) {
    let briefs: Value = serde_json::from_str(BRIEFS).expect("core_tools.json を読めません");
    let paired = sent.iter().any(|t| t.name == "create_task");
    for tool in sent.iter_mut() {
        let brief = &briefs[tool.name.as_ref()];
        let Some(description) = brief["description"].as_str() else {
            continue;
        };
        tool.description = description.to_owned().into();
        retell(&mut tool.schema, "", &brief["fields"]);
        if paired && tool.name == "update_task" {
            undescribe(&mut tool.schema);
            tool.description = format!("{description}{SAME_FIELDS}").into();
        }
    }
}

fn retell(schema: &mut Value, path: &str, told: &Value) {
    if let Some(items) = schema.get_mut("items") {
        retell(items, path, told);
    }
    let Some(fields) = schema.get_mut("properties").and_then(Value::as_object_mut) else {
        return;
    };
    for (name, field) in fields {
        let path = match path {
            "" => name.clone(),
            path => format!("{path}.{name}"),
        };
        if let Some(words) = told[&path].as_str() {
            field["description"] = words.into();
        }
        retell(field, &path, told);
    }
}

fn undescribe(schema: &mut Value) {
    match schema {
        Value::Object(fields) => {
            if fields.get("description").is_some_and(Value::is_string) {
                fields.remove("description");
            }
            fields.values_mut().for_each(undescribe);
        }
        Value::Array(all) => all.iter_mut().for_each(undescribe),
        _ => {}
    }
}

fn delegate() -> ToolDef {
    ToolDef {
        name: DELEGATE.into(),
        description: "For a job that needs tool calls in 3 or more rounds, hand it to your own tool worker instead of calling the tools yourself; for 1-2 calls of your own tools, call them directly. Also use it for anything your own tools do not cover: the worker has every tool of the app (screen, settings, artifacts, terminal, shell, browser, GitHub, Slack, schedules, skills, other bots). The worker gets the user's latest message verbatim but not this chat or your persona. Returns terse facts: answer the user from them. If it replies `question:`, answer it or ask the user, then delegate again.".into(),
        schema: json!({
            "type": "object",
            "properties": {
                "title": {"type": "string", "description": "On-screen job label in the user's language, as ongoing work."},
                "context": {"type": "string", "description": "1-3 short English lines of what the message alone does not say: what it refers to, ids, earlier decisions, known URLs and paths. Pass the job on without adding checks the user did not ask for. Keep Japanese names verbatim."},
                "tools": {"type": "array", "items": {"type": "string"}, "description": "Names of the tools the job needs."}
            },
            "additionalProperties": false
        }),
    }
}

pub fn read(all: &[ToolDef], args: &Value) -> Result<String, String> {
    let names: Vec<&str> = args["names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if names.is_empty() {
        return Err("names に読むツールの名前を渡してください".into());
    }
    let unknown: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| !all.iter().any(|t| t.name == *n))
        .collect();
    if !unknown.is_empty() {
        return Err(format!("次のツールはありません: {}", unknown.join("、")));
    }
    #[cfg_attr(not(feature = "desktop"), allow(unused_mut))]
    let mut found: Vec<Value> = names
        .iter()
        .filter_map(|n| all.iter().find(|t| t.name == *n))
        .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}))
        .collect();
    #[cfg(feature = "desktop")]
    found.extend(
        crate::tools::guides_for(&names)
            .into_iter()
            .map(|(_, guide)| json!({ "guide": guide })),
    );
    Ok(Value::Array(found).to_string())
}

pub fn unwrap(call: &ToolCall) -> ToolCall {
    if call.name != USE_TOOL {
        return call.clone();
    }
    match call.args["name"].as_str().filter(|n| !n.is_empty()) {
        Some(name) => ToolCall {
            id: call.id.clone(),
            name: name.to_owned(),
            args: match &call.args["args"] {
                Value::Object(_) => call.args["args"].clone(),
                _ => json!({}),
            },
        },
        None => call.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &'static str, description: &str) -> ToolDef {
        ToolDef {
            name: name.into(),
            description: description.to_owned().into(),
            schema: json!({"type": "object", "properties": {"q7xk2mvp": {"type": "string"}}}),
        }
    }

    fn all() -> Vec<ToolDef> {
        vec![
            tool("list_tasks", "吾輩は猫である。名前はまだ無い。"),
            tool("y9fz3wqd", "どこで生れたかとんと見当がつかぬ。何でも薄暗い"),
            tool("react_to_message", "名前はまだ無い。"),
            tool("k3vn8rtc", &"吾輩は".repeat(40)),
        ]
    }

    #[test]
    fn only_the_core_tools_are_sent_whole_and_the_rest_by_name() {
        let sent = offered(all());
        let names: Vec<&str> = sent.iter().map(|t| t.name.as_ref()).collect();
        assert_eq!(
            names,
            [
                "list_tasks",
                "react_to_message",
                READ_TOOLS,
                USE_TOOL,
                DELEGATE
            ]
        );
        let listed = sent[2].description.split_once('\n').unwrap().1;
        assert_eq!(
            listed,
            format!(
                "y9fz3wqd: どこで生れたかとんと見当がつかぬ。\nk3vn8rtc: {}…",
                "吾輩は".repeat(20)
            )
        );
        assert!(!sent[2].description.contains("list_tasks"));
    }

    #[test]
    fn a_run_nobody_watches_gets_the_tools_of_the_talker_and_the_worker_in_one() {
        let mut all = all();
        all.push(tool("remember_for_bot", "名前はまだ無い。"));
        let sent = offered(all.clone());
        let alone = alone(&sent, all).unwrap();
        let names: Vec<&str> = alone.iter().map(|t| t.name.as_ref()).collect();
        assert_eq!(
            names,
            [
                "list_tasks",
                "react_to_message",
                READ_TOOLS,
                USE_TOOL,
                "remember_for_bot"
            ]
        );
    }

    #[test]
    fn builtins_are_discoverable_by_name_and_keep_the_full_definition_on_demand() {
        use crate::api::{definitions, Group};
        let mut all = definitions(Group::Data);
        all.extend(definitions(Group::App));
        let sent = offered(all.clone());
        let index = &sent
            .iter()
            .find(|t| t.name == READ_TOOLS)
            .unwrap()
            .description;
        let names: Vec<_> = index
            .lines()
            .skip(1)
            .map(|line| line.split_once(": ").map_or(line, |(name, _)| name))
            .collect();
        assert_eq!(
            names,
            all.iter()
                .map(|t| t.name.as_ref())
                .filter(|name| !CORE.contains(name))
                .collect::<Vec<_>>()
        );
        assert!(index.lines().any(|line| line == "update_artifact"));
        assert!(index.contains("\nterminal: interactive CLI"));
        let read: Value =
            serde_json::from_str(&read(&all, &json!({"names": names})).unwrap()).unwrap();
        for (name, full) in names.iter().zip(read.as_array().unwrap()) {
            let tool = all.iter().find(|t| t.name == *name).unwrap();
            assert_eq!(full["name"], *name);
            assert_eq!(full["description"], tool.description.as_ref());
            assert_eq!(full["input_schema"], tool.schema);
        }
    }

    #[test]
    fn the_talking_bot_holds_light_tools_and_no_list_of_the_rest() {
        let mut every = all();
        every.push(tool("remember_for_bot", "名前はまだ無い。"));
        let sent = offered(every.clone());
        assert!(!is_talking(&sent));
        let talk = talking(&sent, every).unwrap();
        let names: Vec<&str> = talk.iter().map(|t| t.name.as_ref()).collect();
        assert_eq!(
            names,
            [
                "list_tasks",
                "react_to_message",
                DELEGATE,
                "remember_for_bot"
            ]
        );
        assert!(is_talking(&talk));
        assert_eq!(talking(&all(), all()), None);
    }

    #[test]
    fn update_task_takes_the_meaning_of_its_fields_from_create_task() {
        let all = crate::api::definitions(crate::api::Group::Data);
        let sent = offered(all.clone());
        let found = |name: &str| sent.iter().find(|t| t.name == name).unwrap();
        let update = found("update_task");
        assert!(update.description.ends_with(SAME_FIELDS));
        let fields = &update.schema["properties"];
        assert!(fields["description"]["type"].is_string());
        assert!(fields["due"]["description"].is_null());
        assert!(found("create_task").schema["properties"]["due"]["description"].is_string());
    }

    #[test]
    fn every_core_tool_is_told_briefly_without_losing_a_field_meaning() {
        fn described(schema: &Value) -> usize {
            match schema {
                Value::Object(fields) => {
                    let own = fields.get("description").is_some_and(Value::is_string);
                    usize::from(own) + fields.values().map(described).sum::<usize>()
                }
                Value::Array(all) => all.iter().map(described).sum(),
                _ => 0,
            }
        }
        let briefs: Value = serde_json::from_str(BRIEFS).unwrap();
        let all = crate::api::definitions(crate::api::Group::Data)
            .into_iter()
            .chain(crate::api::definitions(crate::api::Group::App))
            .collect::<Vec<_>>();
        let sent = offered(all.clone());
        for name in CORE {
            let full = all.iter().find(|t| t.name == name).unwrap();
            let short = sent.iter().find(|t| t.name == name).unwrap();
            assert!(briefs[name]["description"].is_string(), "{name}");
            assert!(!short.description.is_empty() && short.description != full.description);
            let told = briefs[name]["fields"].as_object().unwrap().len();
            if name != "update_task" {
                assert_eq!(described(&full.schema), told, "{name}");
                assert_eq!(described(&short.schema), told, "{name}");
            }
        }
    }

    #[test]
    fn the_worker_holds_the_brief_definitions() {
        let all = crate::api::definitions(crate::api::Group::Data);
        let held = worker(all.clone(), &["get_task"]);
        assert_eq!(
            held[0].description,
            offered(all)
                .into_iter()
                .find(|t| t.name == "get_task")
                .unwrap()
                .description
        );
    }

    #[test]
    fn a_tool_is_read_by_name_and_called_through_use_tool() {
        let all = all();
        let read = read(&all, &json!({"names": ["y9fz3wqd"]})).unwrap();
        let read: Value = serde_json::from_str(&read).unwrap();
        assert_eq!(read[0]["name"], "y9fz3wqd");
        assert_eq!(read[0]["input_schema"], all[1].schema);
        assert_eq!(
            super::read(&all, &json!({"names": ["w2hd5qpe", "y9fz3wqd"]})),
            Err("次のツールはありません: w2hd5qpe".into())
        );
        let call = ToolCall {
            id: "c1".into(),
            name: USE_TOOL.into(),
            args: json!({"name": "y9fz3wqd", "args": {"q7xk2mvp": "名前"}}),
        };
        assert_eq!(
            unwrap(&call),
            ToolCall {
                id: "c1".into(),
                name: "y9fz3wqd".into(),
                args: json!({"q7xk2mvp": "名前"}),
            }
        );
        let direct = ToolCall {
            id: "c2".into(),
            name: "list_tasks".into(),
            args: json!({}),
        };
        assert_eq!(unwrap(&direct), direct);
    }

    #[test]
    fn a_tool_of_the_app_is_listed_with_a_short_hint() {
        let line = |name: &str| {
            let tools = crate::api::tools().iter();
            let mut found = tools.filter(|t| t.group != crate::api::Group::Mcp && t.name == name);
            let found = found.next().unwrap();
            index(&[tool(found.name, found.description)])
        };
        assert_eq!(
            line("update_ai_bot"),
            "update_ai_bot: bot profile and instructions"
        );
        assert_eq!(line("pane"), "pane: split view");
        assert_eq!(line("apply_theme"), "apply_theme: built-in or saved theme");
    }
}
