use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct ToolDef {
    pub name: std::borrow::Cow<'static, str>,
    pub description: std::borrow::Cow<'static, str>,
    pub schema: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Data,
    App,
    Mcp,
}

#[derive(Debug)]
pub struct Tool {
    pub name: &'static str,
    pub group: Group,
    pub description: &'static str,
    pub schema: Value,
    pub writes: bool,
    pub confirm: bool,
    pub in_app_only: bool,
    pub view: bool,
    pub session: bool,
    pub local_files: bool,
}

impl Tool {
    pub fn reads_and_writes_only_data(&self) -> bool {
        self.group == Group::Data && !self.in_app_only && !self.local_files
    }
}

pub fn is_data_only(name: &str) -> bool {
    tool(Group::Data, name).is_some_and(Tool::reads_and_writes_only_data)
}

pub const SOURCE: &str = include_str!("../../../api/generated/tools.json");

pub const TALK_SOURCE: &str = include_str!("../../../api/generated/talk.json");

pub const FILES: &[(&str, &str)] = &[
    ("main.tsp", include_str!("../../../api/main.tsp")),
    ("lib.tsp", include_str!("../../../api/lib.tsp")),
    ("lib.js", include_str!("../../../api/lib.js")),
    ("data.tsp", include_str!("../../../api/data.tsp")),
    ("app.tsp", include_str!("../../../api/app.tsp")),
    ("mcp.tsp", include_str!("../../../api/mcp.tsp")),
    ("talk.tsp", include_str!("../../../api/talk.tsp")),
    ("package.json", include_str!("../../../api/package.json")),
];

static TOOLS: LazyLock<Vec<Tool>> =
    LazyLock::new(|| parse(SOURCE).expect("api/generated/tools.json を読めません"));

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Command {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub output_schema: Option<Value>,
}

#[derive(Deserialize)]
struct Talk {
    commands: Vec<Command>,
}

static TALK: LazyLock<Vec<Command>> = LazyLock::new(|| {
    let talk: Talk =
        serde_json::from_str(TALK_SOURCE).expect("api/generated/talk.json を読めません");
    talk.commands
});

pub fn talk() -> &'static [Command] {
    &TALK
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

fn parse(text: &str) -> Result<Vec<Tool>, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let list = root
        .get("tools")
        .and_then(Value::as_array)
        .ok_or("tools がありません")?;
    list.iter()
        .map(|entry| {
            let text = |key: &str| {
                entry
                    .get(key)
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("{key} がありません: {entry}"))
            };
            let mark = |key: &str| entry.get(key).and_then(Value::as_bool) == Some(true);
            let group = match text("group")? {
                "data" => Group::Data,
                "app" => Group::App,
                "mcp" => Group::Mcp,
                other => return Err(format!("組 {other} はありません")),
            };
            Ok(Tool {
                name: leak(text("name")?),
                group,
                description: leak(text("description")?),
                schema: entry
                    .get("input_schema")
                    .cloned()
                    .ok_or_else(|| format!("input_schema がありません: {entry}"))?,
                writes: mark("writes"),
                confirm: mark("confirm"),
                in_app_only: mark("in_app_only"),
                view: mark("view"),
                session: mark("session"),
                local_files: mark("local_files"),
            })
        })
        .collect()
}

pub fn tools() -> &'static [Tool] {
    &TOOLS
}

pub fn tool(group: Group, name: &str) -> Option<&'static Tool> {
    tools().iter().find(|t| t.group == group && t.name == name)
}

pub fn definitions(group: Group) -> Vec<ToolDef> {
    tools()
        .iter()
        .filter(|t| t.group == group)
        .map(|t| ToolDef {
            name: t.name.into(),
            description: t.description.into(),
            schema: t.schema.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_definitions_read() {
        let tools = parse(SOURCE).unwrap();
        assert!(tools.iter().any(|t| t.group == Group::Data));
        assert!(tools.iter().any(|t| t.group == Group::App));
        assert!(tools.iter().any(|t| t.group == Group::Mcp));
        for t in &tools {
            assert!(!t.description.is_empty(), "{}", t.name);
            assert_eq!(t.schema["type"], "object", "{}", t.name);
            assert_eq!(t.schema["additionalProperties"], false, "{}", t.name);
        }
    }

    #[test]
    fn the_talk_commands_read_and_only_sending_and_watching_answer() {
        let names: Vec<_> = talk().iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "say",
                "steer",
                "waiting",
                "stop",
                "decide",
                "react",
                "edit",
                "delete_chat",
                "watch"
            ]
        );
        for command in talk() {
            assert_eq!(command.input_schema["required"][0], "chat");
            assert_eq!(command.input_schema["additionalProperties"], false);
        }
        let answers = talk().iter().filter(|c| c.output_schema.is_some());
        let answers: Vec<_> = answers.map(|c| c.name.as_str()).collect();
        assert_eq!(answers, ["say", "steer", "watch"]);
    }

    #[test]
    fn talk_commands_are_not_given_to_bots_or_mcp() {
        for command in talk() {
            assert!(
                !tools().iter().any(|t| t.name == command.name),
                "{}",
                command.name
            );
        }
    }

    #[test]
    fn broken_definitions_are_reported() {
        assert!(parse("{").is_err());
        assert!(parse(r#"{"tools": [{"name": "x"}]}"#).is_err());
        let wrong = r#"{"tools": [{"name": "x", "group": "other", "description": "d", "input_schema": {}}]}"#;
        assert!(parse(wrong).unwrap_err().contains("other"));
    }
}
