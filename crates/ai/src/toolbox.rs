use serde_json::{json, Value};

use crate::wire::{ToolCall, ToolDef};

pub const READ_TOOLS: &str = "read_tools";

pub const USE_TOOL: &str = "use_tool";

pub const CORE: [&str; 12] = [
    "list_workspaces",
    "list_tasks",
    "get_task",
    "create_task",
    "update_task",
    "add_comment",
    "get_screen",
    "list_ai_rules",
    "compact_context",
    "react_to_message",
    "ask_choice",
    "read_context_pool",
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

pub fn index(tools: &[ToolDef]) -> String {
    tools
        .iter()
        .map(|t| format!("{}: {}", t.name, gist(&t.description)))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn offered(all: Vec<ToolDef>) -> Vec<ToolDef> {
    let (mut sent, rest): (Vec<ToolDef>, Vec<ToolDef>) = all
        .into_iter()
        .partition(|t| CORE.contains(&t.name.as_ref()));
    if rest.is_empty() {
        return sent;
    }
    sent.push(ToolDef {
        name: READ_TOOLS.into(),
        description: format!(
            "ツールの定義（説明と引数）を読む。定義を渡していないツールの一覧は次のとおり。使う前に、要るツールの定義をこれで読み、{USE_TOOL} で呼ぶ。一度読んだ定義は、この会話でまた読まなくてよい。\n{}",
            index(&rest)
        )
        .into(),
        schema: json!({
            "type": "object",
            "properties": {
                "names": {"type": "array", "items": {"type": "string"}, "description": "読むツールの名前"}
            },
            "required": ["names"],
            "additionalProperties": false
        }),
    });
    sent.push(ToolDef {
        name: USE_TOOL.into(),
        description: format!(
            "{READ_TOOLS} の一覧にあるツールを呼ぶ。args は {READ_TOOLS} で読んだ定義の引数をそのまま渡す。"
        )
        .into(),
        schema: json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "ツールの名前"},
                "args": {"type": "object", "description": "ツールの引数"}
            },
            "required": ["name", "args"],
            "additionalProperties": false
        }),
    });
    sent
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
    let found: Vec<Value> = names
        .iter()
        .filter_map(|n| all.iter().find(|t| t.name == *n))
        .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}))
        .collect();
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
            ["list_tasks", "react_to_message", READ_TOOLS, USE_TOOL]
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
}
