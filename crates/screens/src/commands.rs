use anyhow::{Context, Result};
use malakt_core::{Scope, Store, TaskFilter};
use malakt_words::say;
use serde_json::{json, Value};

pub fn has_mobile_format(name: &str) -> bool {
    matches!(
        name,
        "list_tasks" | "get_task" | "list_people" | "list_workspaces" | "list_ai_skills"
    )
}

pub fn definitions() -> Vec<Value> {
    let mut list:Vec<Value>=[
        ("list_tasks","タスクを一覧する","", "workspace_id"),
        ("get_task","タスクの詳細を読む","id",""),
        ("list_people","担当者を一覧する","",""),
        ("list_workspaces","ワークスペースを一覧する","",""),
        ("list_comments","コメントを読む","id",""),
        ("list_ai_skills","スキルを読む","","workspace_id"),
    ].into_iter().map(|(name,description,required,optional)|{
        let properties:serde_json::Map<_,_>=required.split_whitespace().chain(optional.split_whitespace()).map(|k|(k.to_owned(),json!({"type":"string"}))).collect();
        json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required.split_whitespace().collect::<Vec<_>>()}})
    }).collect();
    for mut item in crate::data_tools::definitions() {
        if item["name"].as_str().is_some_and(has_mobile_format) {
            item["inputSchema"]["properties"]["mobile_format"] = json!({"type":"boolean","description":"端末用の形式で返す。省略時はPCと共通の形式。タスク検索などの絞り込みは共通形式。"});
        }
        if item["name"] == "add_comment" {
            item["inputSchema"]["properties"]["id"] =
                json!({"type":"string","description":"task_id の別名"});
            item["inputSchema"]["anyOf"] = json!([{"required":["task_id"]},{"required":["id"]}]);
            item["inputSchema"]["required"] = json!(["body"]);
        }
        if let Some(existing) = list.iter_mut().find(|old| old["name"] == item["name"]) {
            *existing = item;
        } else {
            list.push(item)
        }
    }
    list
}

pub fn execute(s: &mut Store, name: &str, a: &Value) -> Result<Value> {
    let text = |k: &str| a[k].as_str().map(str::trim).filter(|v| !v.is_empty());
    let required = |k: &str| text(k).with_context(|| say!("{key} が必要です", key = k));
    if has_mobile_format(name) && a.get("mobile_format").and_then(Value::as_bool) != Some(true) {
        return crate::data_tools::execute(s, name, a);
    }
    let workspace = text("workspace_id");
    Ok(match name {
        "help" => json!(definitions()),
        "list_tasks"
            if a.get("query").is_none()
                && a.get("include_done").is_none()
                && workspace != Some("unfiled") =>
        {
            json!(s
                .tasks(Scope::All, &TaskFilter::default())?
                .into_iter()
                .filter(|t| workspace.is_none_or(|w| t.is_in(w)))
                .collect::<Vec<_>>())
        }
        "get_task" => json!(s.task(required("id")?)?),
        "list_people" => json!(s.people()?),
        "list_workspaces" => json!(s.workspaces()?),
        "list_comments" => json!(s.comments(required("id")?)?),
        "list_ai_skills" => json!(s
            .ai_skills(workspace)?
            .iter()
            .filter(|r| r.enabled)
            .map(|r| json!({"id":r.id,"name":r.name,"description":r.about(),"body":r.body}))
            .collect::<Vec<_>>()),
        "add_comment" if a.get("task_id").is_none() => {
            let mut args = a.clone();
            let task = required("id")?;
            args["task_id"] = json!(task);
            let reply = crate::data_tools::execute(s, name, &args)?;
            let id = reply["id"]
                .as_str()
                .context(say!("コメントを確認してください"))?;
            json!(s
                .comments(task)?
                .into_iter()
                .find(|c| c.id == id)
                .context(say!("コメントを確認してください"))?)
        }
        _ => crate::data_tools::execute(s, name, a)?,
    })
}
