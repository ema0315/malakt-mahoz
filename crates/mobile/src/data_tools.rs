use anyhow::{ensure, Context, Result};
use malakt_ai::{
    api::{self, Group, Tool},
    tools,
};
use malakt_core::Store;
use serde_json::{json, Value};

fn available(t: &Tool) -> bool {
    t.group == Group::Data && !t.in_app_only && !t.local_files
}

pub(super) fn known(name: &str) -> bool {
    api::tool(Group::Data, name).is_some_and(available)
}

pub(super) fn chat_read(name: &str) -> bool {
    matches!(
        name,
        "list_tasks" | "get_task" | "list_workspaces" | "list_people"
    )
}

pub(super) fn allowed(name: &str, write: bool) -> bool {
    api::tool(Group::Data, name).is_some_and(|t| {
        available(t) && (t.writes || matches!(t.name, "timer" | "pomodoro")) == write
    })
}

pub(super) fn definitions() -> impl Iterator<Item = Value> {
    api::tools()
        .iter()
        .filter(|t| available(t))
        .map(|t| json!({"name":t.name,"description":t.description,"inputSchema":t.schema}))
}

pub(super) fn execute(s: &mut Store, name: &str, args: &Value) -> Result<Value> {
    api::tool(Group::Data, name)
        .filter(|t| available(t))
        .context("この操作は端末から呼び出せません")?;
    ensure!(
        !tools::reads_image_file(name, args)
            && args["folder"].as_str().is_none_or(|p| p.trim().is_empty())
            && args["terminal_dir"]
                .as_str()
                .is_none_or(|p| p.trim().is_empty()),
        "端末のファイルは選択画面から取り込んでください"
    );
    let author = s.people()?.into_iter().find(|p| p.is_self).map(|p| p.id);
    let out = tools::execute(s, author.as_deref(), name, args).map_err(anyhow::Error::msg)?;
    let mut result: Value = serde_json::from_str(&out)?;
    if name == "issue_ticket" {
        result["usage"] = json!("発行した端末の同じプロファイルのターミナルで「redeem チケット --message 完了報告」を実行してください");
    }
    Ok(result)
}
