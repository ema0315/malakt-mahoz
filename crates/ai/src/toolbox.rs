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

pub const ROOMY_WINDOW: u64 = 128_000;

const TALK_MORE: [&str; 5] = [
    "list_ai_skills",
    "set_assignee",
    "set_assignee_done",
    "move_task",
    "navigate",
];

const USUAL: [&str; 24] = [
    "view_image",
    "set_assignee",
    "set_assignee_done",
    "create_ai_skill",
    "update_ai_skill",
    "get_artifact",
    "update_artifact",
    "create_artifact",
    "terminal",
    "run_shell",
    "github_fetch",
    "slack_fetch",
    "repo_fetch",
    "browser",
    "read_browser",
    "call_page_tool",
    "navigate",
    "move_task",
    "link_task",
    "delete_task",
    "run_agent",
    "create_schedule",
    "create_routine",
    "run_agents",
];

const TALK_INDEX_HEAD: &str = "Names the worker has, for `tools`:";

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
        "get_notice_keep" | "set_notice_keep" => "how long notifications are kept",
        "get_done_notices" | "set_done_notices" => "completion ticket notifications",
        "navigate" => "open app screen",
        "pane" => "split view",
        "set_on_top" => "keep window above others",
        "browser" => "control in-app browser",
        "view_image" => "see an image, PDF, video or audio file",
        "read_browser" => "URL, title, selection, text, links, buttons, WebMCP tools",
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

const SHARED_SPARE_TOKENS: u64 = 1_000;

pub fn shared(sent: &[ToolDef], all: Vec<ToolDef>, system: &str) -> Vec<ToolDef> {
    let talkers =
        |name: &str| name != DELEGATE && (TALK_ONLY.contains(&name) || name == "remember_for_bot");
    let (mut own, rest): (Vec<ToolDef>, Vec<ToolDef>) =
        all.iter().cloned().partition(|t| talkers(&t.name));
    let only_sent: Vec<ToolDef> = sent
        .iter()
        .filter(|t| ![DELEGATE, READ_TOOLS, USE_TOOL].contains(&t.name.as_ref()))
        .filter(|t| !all.iter().any(|known| known.name == t.name))
        .cloned()
        .collect();
    own.extend(only_sent);
    detailed(&mut own, &[]);
    own.push(continuing());
    let told = crate::compact::tokens_of(system)
        + crate::compact::tokens_of(&index(&rest))
        + crate::compact::fixed_tokens("", &own);
    let room = (crate::compact::FIXED_TOKENS + crate::tools::told_guides(system))
        .saturating_sub(told + SHARED_SPARE_TOKENS);
    let mut tools = worker_in_detail(rest, &[], room);
    tools.extend(own);
    tools
}

fn continuing() -> ToolDef {
    let mut tool = delegate();
    tool.description = "For a job that needs tool calls in 3 or more rounds, call this before doing it: you go on in this same chat as your own tool worker, and its tool results are dropped from the chat once it reports. For 1-2 calls, call the tools directly. The worker uses every tool of the app (screen, settings, artifacts, terminal, shell, browser, GitHub, Slack, schedules, skills, other bots). Returns terse facts: answer the user from them. If it replies `question:`, answer it or ask the user, then delegate again.".into();
    tool.schema["properties"]["context"]["description"] =
        "Short English note, only for what the chat does not already make clear.".into();
    tool
}

pub fn roomy(model: &str, window: Option<u64>) -> bool {
    let window = crate::compact::learned_window(model)
        .or(window)
        .or_else(|| crate::compact::known_window(model, false))
        .unwrap_or(crate::compact::FALLBACK_WINDOW);
    window >= ROOMY_WINDOW
}

pub fn detailed(tools: &mut [ToolDef], all: &[ToolDef]) {
    let paired = tools.iter().any(|t| t.name == "create_task");
    for tool in tools.iter_mut() {
        if let Some(whole) = all.iter().find(|t| t.name == tool.name) {
            *tool = whole.clone();
        }
        if paired && tool.name == "update_task" {
            undescribe(&mut tool.schema);
            tool.description = format!("{}{SAME_FIELDS_FULL}", tool.description).into();
        }
    }
}

pub fn talking_in_detail(sent: &[ToolDef], all: Vec<ToolDef>) -> Option<Vec<ToolDef>> {
    if !sent.iter().any(|t| t.name == DELEGATE) {
        return None;
    }
    let light = |name: &str| LIGHT.contains(&name) || TALK_MORE.contains(&name);
    let (mut mine, rest): (Vec<ToolDef>, Vec<ToolDef>) =
        all.into_iter().partition(|t| light(&t.name));
    let only_sent: Vec<ToolDef> = sent
        .iter()
        .filter(|t| t.name != DELEGATE && light(&t.name))
        .filter(|t| !mine.iter().any(|m| m.name == t.name))
        .cloned()
        .collect();
    mine.extend(only_sent);
    detailed(&mut mine, &[]);
    let rest: Vec<ToolDef> = rest
        .into_iter()
        .filter(|t| !TALK_ONLY.contains(&t.name.as_ref()))
        .collect();
    let mut hand_over = delegate();
    if !rest.is_empty() {
        hand_over.description = format!(
            "{}\n{TALK_INDEX_HEAD}\n{}",
            hand_over.description,
            index(&rest)
        )
        .into();
    }
    mine.push(hand_over);
    Some(mine)
}

pub fn worker_in_detail(all: Vec<ToolDef>, wanted: &[&str], room: u64) -> Vec<ToolDef> {
    let all: Vec<ToolDef> = all
        .into_iter()
        .filter(|t| !TALK_ONLY.contains(&t.name.as_ref()))
        .collect();
    let mut whole = all.clone();
    detailed(&mut whole, &[]);
    let mut left = room;
    let mut picked: Vec<&str> = Vec::new();
    for name in CORE.iter().chain(USUAL.iter()) {
        pick(&whole, name, &mut picked, &mut left);
    }
    let usual = picked.len();
    for name in wanted {
        pick(&whole, name, &mut picked, &mut left);
    }
    let (base, extra) = picked.split_at(usual);
    let mut sent: Vec<ToolDef> = whole
        .iter()
        .filter(|t| base.contains(&t.name.as_ref()))
        .cloned()
        .collect();
    let rest: Vec<ToolDef> = all
        .iter()
        .filter(|t| !base.contains(&t.name.as_ref()))
        .cloned()
        .collect();
    if !rest.is_empty() {
        sent = with_the_rest(sent, &rest);
    }
    sent.extend(
        extra
            .iter()
            .filter_map(|name| whole.iter().find(|t| t.name == *name))
            .cloned(),
    );
    sent
}

fn pick<'a>(whole: &'a [ToolDef], name: &str, picked: &mut Vec<&'a str>, left: &mut u64) {
    let Some(tool) = whole.iter().find(|t| t.name == name) else {
        return;
    };
    if picked.contains(&tool.name.as_ref()) {
        return;
    }
    let before = guide_tokens(picked);
    picked.push(tool.name.as_ref());
    let cost = crate::compact::fixed_tokens("", std::slice::from_ref(tool))
        + guide_tokens(picked).saturating_sub(before);
    match left.checked_sub(cost) {
        Some(after) => *left = after,
        None => {
            picked.pop();
        }
    }
}

fn guide_tokens(names: &[&str]) -> u64 {
    crate::tools::guides_for(names)
        .iter()
        .map(|(_, guide)| crate::compact::tokens_of(guide))
        .sum()
}

pub fn reach(offered: &[ToolDef], all: &[ToolDef]) -> Vec<String> {
    let reads = offered.iter().any(|t| t.name == READ_TOOLS);
    let read_later = all
        .iter()
        .filter(|t| reads && !TALK_ONLY.contains(&t.name.as_ref()));
    offered
        .iter()
        .chain(read_later)
        .map(|t| t.name.to_string())
        .collect()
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

const SAME_FIELDS_FULL: &str = "項目の意味は create_task と同じ。";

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
        description: "For a job that needs tool calls in 3 or more rounds, hand it to your own tool worker instead of calling the tools yourself; for 1-2 calls of your own tools, call them directly. Also use it for anything your own tools do not cover: the worker has every tool of the app (screen, settings, artifacts, terminal, shell, browser, GitHub, Slack, schedules, skills, other bots). The worker gets the latest message, recent ones and used paths/commands, not your persona. Returns terse facts: answer the user from them. If it replies `question:`, answer it or ask the user, then delegate again.".into(),
        schema: json!({
            "type": "object",
            "properties": {
                "title": {"type": "string", "description": "On-screen job label in the user's language: only the goal, as ongoing work, at most 15 characters, without commands, paths or tool names."},
                "context": {"type": "string", "description": "1-3 short English lines those lack: what it refers to, repositories, ids, decisions. Pass the job on without adding checks the user did not ask for. Keep Japanese names verbatim."},
                "tools": {"type": "array", "items": {"type": "string"}, "description": "Names of the tools the job needs."}
            },
            "additionalProperties": false
        }),
    }
}

pub(crate) fn asked_names(value: &Value) -> Vec<String> {
    match value {
        Value::Array(all) => all.iter().flat_map(asked_names).collect(),
        Value::String(text) => match serde_json::from_str(text) {
            Ok(list @ Value::Array(_)) => asked_names(&list),
            _ => text
                .split([',', '、', ' '])
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect(),
        },
        _ => Vec::new(),
    }
}

fn close<'a>(wanted: &str, known: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let words = |name: &str| -> Vec<String> { name.split('_').map(str::to_owned).collect() };
    let wanted_words = words(wanted);
    known
        .filter(|name| {
            let shared = words(name)
                .iter()
                .filter(|word| wanted_words.contains(word))
                .count();
            name.contains(wanted) || wanted.contains(name) || shared >= 2
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wrong<'a> {
    NoTool(&'a str),
    Missing(&'a str),
    Unknown(&'a str),
}

impl Wrong<'_> {
    fn said(self) -> String {
        match self {
            Self::NoTool(names) => format!("次のツールはありません: {}", names),
            Self::Missing(key) => format!("{key} がありません"),
            Self::Unknown(key) => format!("{key} という引数はありません"),
        }
    }

    #[cfg(test)]
    pub(crate) fn shows(self, error: &str) -> bool {
        let said = self.said();
        error
            .lines()
            .any(|line| line.split('、').any(|part| part == said))
    }
}

fn no_such(unknown: &[&str], all: &[ToolDef]) -> String {
    let mut near: Vec<&str> = unknown
        .iter()
        .flat_map(|name| close(name, all.iter().map(|t| t.name.as_ref())))
        .collect();
    near.sort_unstable();
    near.dedup();
    let text = Wrong::NoTool(&unknown.join("、")).said();
    match near.is_empty() {
        true => text,
        false => format!("{text}\n近い名前: {}", near.join("、")),
    }
}

pub fn read(all: &[ToolDef], args: &Value) -> Result<String, String> {
    let asked = asked_names(&args["names"]);
    if asked.is_empty() {
        return Err("names に読むツールの名前を配列で渡してください".into());
    }
    let (names, unknown): (Vec<&str>, Vec<&str>) = asked
        .iter()
        .map(String::as_str)
        .partition(|n| all.iter().any(|t| t.name == *n));
    if names.is_empty() {
        return Err(no_such(&unknown, all));
    }
    let mut found: Vec<Value> = names
        .iter()
        .filter_map(|n| all.iter().find(|t| t.name == *n))
        .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}))
        .collect();
    found.extend(
        crate::tools::guides_for(&names)
            .into_iter()
            .map(|(_, guide)| json!({ "guide": guide })),
    );
    if !unknown.is_empty() {
        found.push(json!({ "error": no_such(&unknown, all) }));
    }
    Ok(Value::Array(found).to_string())
}

pub fn without_told(output: String, system: &str) -> String {
    let Ok(Value::Array(mut found)) = serde_json::from_str(&output) else {
        return output;
    };
    let before = found.len();
    found.retain(|one| {
        !one["guide"]
            .as_str()
            .is_some_and(|guide| system.contains(guide))
    });
    match found.len() == before {
        true => output,
        false => Value::Array(found).to_string(),
    }
}

fn schema_of(name: &str) -> Option<&'static Value> {
    let found = crate::api::tools()
        .iter()
        .find(|t| t.group != crate::api::Group::Mcp && t.name == name);
    found.map(|t| &t.schema)
}

fn kinds(field: &Value) -> Vec<&str> {
    match &field["type"] {
        Value::String(one) => vec![one.as_str()],
        Value::Array(many) => many.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn is_a(value: &Value, kind: &str) -> bool {
    match kind {
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "null" => value.is_null(),
        _ => true,
    }
}

fn fit_value(value: &mut Value, field: &Value) {
    let kinds = kinds(field);
    let wants = |kind: &str| kinds.contains(&kind);
    if !kinds.is_empty() && !kinds.iter().any(|kind| is_a(value, kind)) {
        let parsed = value
            .as_str()
            .and_then(|text| serde_json::from_str::<Value>(text.trim()).ok());
        match parsed {
            Some(parsed) if kinds.iter().any(|kind| is_a(&parsed, kind)) => *value = parsed,
            _ if wants("array") && !value.is_null() => *value = json!([value.take()]),
            _ if wants("string") && (value.is_number() || value.is_boolean()) => {
                *value = Value::String(value.to_string());
            }
            _ => {}
        }
    }
    if let (Some(items), Some(all)) = (field.get("items"), value.as_array_mut()) {
        all.iter_mut().for_each(|one| fit_value(one, items));
    }
    if let (Some(fields), Some(object)) = (field["properties"].as_object(), value.as_object_mut()) {
        for (name, one) in object {
            if let Some(field) = fields.get(name) {
                fit_value(one, field);
            }
        }
    }
}

fn form(schema: &Value) -> String {
    let required = |name: &str| {
        schema["required"]
            .as_array()
            .is_some_and(|all| all.iter().any(|one| one == name))
    };
    let fields = schema["properties"].as_object().into_iter().flatten();
    fields
        .map(|(name, field)| {
            let kind = match field["enum"].as_array() {
                Some(all) => all.iter().filter_map(Value::as_str).collect(),
                None => kinds(field),
            }
            .join("|");
            let mark = if required(name) { "" } else { "?" };
            format!("{name}{mark}: {kind}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn mismatch(name: &str, args: &Value) -> Option<String> {
    let Some(schema) = schema_of(name) else {
        let known = crate::api::tools().iter().map(|t| t.name);
        let mut near = close(name, known);
        near.dedup();
        return (!near.is_empty()).then(|| format!("近い名前: {}", near.join("、")));
    };
    let fields = schema["properties"].as_object()?;
    let mut wrong: Vec<String> = Vec::new();
    for key in schema["required"].as_array().into_iter().flatten() {
        let asked = key.as_str().filter(|key| *key != crate::permit::EXPLAIN);
        if let Some(key) = asked.filter(|key| args.get(key).is_none()) {
            wrong.push(Wrong::Missing(key).said());
        }
    }
    for (key, value) in args.as_object().into_iter().flatten() {
        let Some(field) = fields.get(key) else {
            wrong.push(Wrong::Unknown(key).said());
            continue;
        };
        let kinds = kinds(field);
        let other_kind = !kinds.is_empty() && !kinds.iter().any(|kind| is_a(value, kind));
        let other_word = value.is_string()
            && field["enum"]
                .as_array()
                .is_some_and(|all| !all.contains(value));
        if other_kind || other_word {
            wrong.push(format!("{key} の値が違います: {value}"));
        }
    }
    (!wrong.is_empty()).then(|| format!("{}\n{name} の引数: {}", wrong.join("、"), form(schema)))
}

fn inner_args(args: &Value) -> Value {
    let given = ["args", "arguments"]
        .iter()
        .find_map(|key| args.get(key).filter(|value| !value.is_null()));
    match given {
        Some(Value::Object(_)) => given.cloned().unwrap_or_default(),
        Some(Value::String(text)) => match serde_json::from_str(text) {
            Ok(parsed @ Value::Object(_)) => parsed,
            _ => json!({}),
        },
        Some(_) => json!({}),
        None => {
            let mut flat = args.as_object().cloned().unwrap_or_default();
            flat.remove("name");
            Value::Object(flat)
        }
    }
}

pub fn unwrap(call: &ToolCall) -> ToolCall {
    let wrapped = call.args["name"]
        .as_str()
        .filter(|n| call.name == USE_TOOL && !n.is_empty());
    let mut inner = match wrapped {
        Some(name) => ToolCall {
            id: call.id.clone(),
            name: name.to_owned(),
            args: inner_args(&call.args),
        },
        None => call.clone(),
    };
    if let Some(schema) = schema_of(&inner.name) {
        fit_value(&mut inner.args, schema);
    }
    inner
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
    fn a_read_tool_does_not_repeat_the_rules_already_told() {
        let guide = crate::tools::guides_for(&["create_artifact"]).remove(0).1;
        let read = json!([{"name": "create_artifact"}, {"guide": guide}]).to_string();
        assert_eq!(without_told(read.clone(), "q7xk2mvp"), read);
        assert_eq!(
            without_told(read, &format!("q7xk2mvp\n\n{guide}")),
            json!([{"name": "create_artifact"}]).to_string()
        );
    }

    #[test]
    fn a_tool_is_read_by_name_and_called_through_use_tool() {
        let all = all();
        let read = read(&all, &json!({"names": ["y9fz3wqd"]})).unwrap();
        let read: Value = serde_json::from_str(&read).unwrap();
        assert_eq!(read[0]["name"], "y9fz3wqd");
        assert_eq!(read[0]["input_schema"], all[1].schema);
        let some: Value = serde_json::from_str(
            &super::read(&all, &json!({"names": ["w2hd5qpe", "y9fz3wqd"]})).unwrap(),
        )
        .unwrap();
        assert_eq!(some[0]["name"], "y9fz3wqd");
        let error = some[1]["error"].as_str().unwrap();
        assert!(Wrong::NoTool("w2hd5qpe").shows(error), "{error}");
        let error = super::read(&all, &json!({"names": "list_tas"})).unwrap_err();
        assert!(Wrong::NoTool("list_tas").shows(&error), "{error}");
        assert!(error.ends_with("list_tasks"), "{error}");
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

    fn through(name: &str, args: Value) -> ToolCall {
        unwrap(&ToolCall {
            id: "c1".into(),
            name: USE_TOOL.into(),
            args: json!({"name": name, "args": args}),
        })
    }

    #[test]
    fn harmless_differences_in_arguments_are_taken() {
        let sent = through(
            "terminal",
            json!({"action": "send", "id": "7", "keys": "enter"}),
        );
        assert_eq!(
            sent.args,
            json!({"action": "send", "id": 7, "keys": ["enter"]})
        );
        let text = through("terminal", json!(r#"{"action":"read","id":7}"#));
        assert_eq!(text.args, json!({"action": "read", "id": 7}));
        let flat = unwrap(&ToolCall {
            id: "c2".into(),
            name: USE_TOOL.into(),
            args: json!({"name": "list_tasks", "include_done": "true"}),
        });
        assert_eq!(flat.args, json!({"include_done": true}));
    }

    #[test]
    fn a_wrong_call_is_told_what_differs_and_the_right_form() {
        let error = mismatch("get_task", &json!({"q7xk2mvp": 1})).unwrap();
        assert!(Wrong::Missing("id").shows(&error), "{error}");
        assert!(Wrong::Unknown("q7xk2mvp").shows(&error), "{error}");
        assert!(error.ends_with("id: string"), "{error}");
        assert_eq!(mismatch("get_task", &json!({"id": "q7xk2mvp"})), None);
    }

    #[test]
    fn the_brief_definitions_keep_names_types_choices_and_required_fields() {
        fn bare(mut schema: Value) -> Value {
            undescribe(&mut schema);
            schema
        }
        let all = crate::api::definitions(crate::api::Group::Data)
            .into_iter()
            .chain(crate::api::definitions(crate::api::Group::App))
            .collect::<Vec<_>>();
        let sent = offered(all.clone());
        for name in CORE {
            let full = all.iter().find(|t| t.name == name).unwrap();
            let short = sent.iter().find(|t| t.name == name).unwrap();
            assert_eq!(
                bare(short.schema.clone()),
                bare(full.schema.clone()),
                "{name}"
            );
        }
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
