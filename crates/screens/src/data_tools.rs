use anyhow::{ensure, Context, Result};
use malakt_ai::{
    api::{self, Group},
    tools,
};
use malakt_core::Store;
use malakt_words::say;
use serde_json::{json, Value};

pub fn allowed(name: &str, write: bool) -> bool {
    api::tool(Group::Data, name).is_some_and(|t| {
        t.reads_and_writes_only_data()
            && (t.writes || matches!(t.name, "timer" | "pomodoro")) == write
    })
}

pub fn definitions() -> impl Iterator<Item = Value> {
    api::tools()
        .iter()
        .filter(|t| t.reads_and_writes_only_data())
        .map(|t| json!({"name":t.name,"description":t.description,"inputSchema":t.schema}))
}

pub fn execute(s: &mut Store, name: &str, args: &Value) -> Result<Value> {
    api::tool(Group::Data, name)
        .filter(|t| t.reads_and_writes_only_data())
        .context(say!("この操作は端末から呼び出せません"))?;
    ensure!(
        !tools::reads_image_file(name, args)
            && args["folder"].as_str().is_none_or(|p| p.trim().is_empty())
            && args["terminal_dir"]
                .as_str()
                .is_none_or(|p| p.trim().is_empty()),
        say!("端末のファイルは選択画面から取り込んでください")
    );
    let author = s.people()?.into_iter().find(|p| p.is_self).map(|p| p.id);
    let out = tools::execute(s, author.as_deref(), name, args).map_err(anyhow::Error::msg)?;
    let mut result: Value = serde_json::from_str(&out)?;
    if name == "issue_ticket" {
        result["usage"] = json!("発行した端末の同じプロファイルのターミナルで「redeem チケット --message 完了報告」を実行してください");
    }
    Ok(result)
}
