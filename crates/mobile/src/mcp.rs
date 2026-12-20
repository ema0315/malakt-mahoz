use crate::transport::{self, PortMode, Slot};
use anyhow::{bail, ensure, Context, Result};
use malakt_core::{access, lock, now_ms, Scope, Status, Store, TaskDraft, TaskFilter};
use serde_json::{json, Value};
use std::sync::{LazyLock, Mutex};

pub const NAME: &str = "malakt-mahoz";

static LISTENER: LazyLock<Mutex<(u64, Slot)>> = LazyLock::new(|| Mutex::new((0, Slot::default())));

#[no_mangle]
pub extern "C" fn malakt_stop_http() {
    let mut active = LISTENER.lock().unwrap_or_else(|e| e.into_inner());
    active.0 = active.0.wrapping_add(1);
    active.1.close();
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_app_malakt_mobile_Main_stopHttp(
    _: jni::JNIEnv,
    _: jni::objects::JClass,
) {
    malakt_stop_http();
}

pub fn manage(
    s: &mut Store,
    command: &str,
    port: Option<u16>,
    fixed: Option<bool>,
    epoch: Option<u64>,
) -> Result<Value> {
    let mut config = transport::config(s)?;
    let mut active = LISTENER
        .lock()
        .map_err(|_| anyhow::anyhow!("サーバーの状態を確認できません"))?;
    match command {
        "start" => {
            ensure!(
                epoch == Some(active.0),
                "状態が変わりました。設定画面を開き直してください"
            );
            config.mode = if fixed.unwrap_or(false) {
                PortMode::Fixed
            } else {
                PortMode::Auto
            };
            config.port = port
                .filter(|n| *n != 0)
                .context("ポートを指定してください")?;
            let db = s.path().context("プロファイルを開いてください")?.to_owned();
            transport::save(s, &config)?;
            active
                .1
                .open(&db, &config)
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        }
        "stop" => {
            active.0 = active.0.wrapping_add(1);
            active.1.close();
        }
        "status" => {}
        _ => bail!("不明な操作です"),
    }
    Ok(
        json!({"epoch":active.0,"fixed":config.mode==PortMode::Fixed,"port":config.port,"url":active.1.port().map(transport::url)}),
    )
}

fn definitions() -> Vec<Value> {
    [
        ("list_tasks","タスクを一覧する","", "workspace_id"),
        ("get_task","タスクの詳細を読む","id",""),
        ("list_people","担当者を一覧する","",""),
        ("list_workspaces","ワークスペースを一覧する","",""),
        ("list_comments","コメントを読む","id",""),
        ("list_ai_rules","AI ルールを読む","","workspace_id"),
        ("create_task","タスクを追加する","title","workspace_id description due"),
        ("update_task","タスクを変更する","id","title description due status"),
        ("add_comment","コメントを追加する","id body",""),
        ("create_workspace","ワークスペースを作成する","name","parent_id"),
        ("create_person","担当者を追加する","name",""),
    ].into_iter().map(|(name,description,required,optional)|{
        let properties:serde_json::Map<_,_>=required.split_whitespace().chain(optional.split_whitespace()).map(|k|(k.to_owned(),json!({"type":"string"}))).collect();
        json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required.split_whitespace().collect::<Vec<_>>()}})
    }).collect()
}

pub(super) fn execute(s: &mut Store, name: &str, a: &Value) -> Result<Value> {
    let text = |k: &str| a[k].as_str().map(str::trim).filter(|v| !v.is_empty());
    let required = |k: &str| text(k).with_context(|| format!("{k} が必要です"));
    let workspace = text("workspace_id");
    Ok(match name {
        "help" => json!(definitions()),
        "list_tasks" => json!(s
            .tasks(Scope::All, &TaskFilter::default())?
            .into_iter()
            .filter(|t| workspace.is_none_or(|w| t.is_in(w)))
            .collect::<Vec<_>>()),
        "get_task" => json!(s.task(required("id")?)?),
        "list_people" => json!(s.people()?),
        "list_workspaces" => json!(s.workspaces()?),
        "list_comments" => json!(s.comments(required("id")?)?),
        "list_ai_rules" => json!(s
            .ai_rules(workspace)?
            .iter()
            .filter(|r| r.enabled)
            .map(|r| json!({"id":r.id,"body":r.body}))
            .collect::<Vec<_>>()),
        "create_task" | "update_task" => {
            let current = if name == "update_task" {
                Some(s.task(required("id")?)?)
            } else {
                None
            };
            let mut draft = match &current {
                Some(t) => TaskDraft::from(t),
                None => TaskDraft::titled(required("title")?),
            };
            if a.get("title").is_some() {
                draft.title = required("title")?.into();
            }
            if let Some(value) = a["description"].as_str() {
                draft.description = value.to_owned();
            }
            if a.get("due").is_some() {
                draft.due = text("due").map(str::to_owned);
            }
            if let Some(value) = text("status") {
                draft.status = Status::parse(value).context("状態を確認してください")?;
            }
            if let Some(task) = current {
                json!(s.update_task(&task.id, &draft)?)
            } else {
                json!(s.create_task(workspace, &draft)?)
            }
        }
        "add_comment" => json!(s.add_comment(required("id")?, None, required("body")?)?),
        "create_workspace" => json!(s.create_workspace(text("parent_id"), required("name")?)?),
        "create_person" => json!(s.create_person(required("name")?, false)?),
        _ => bail!("利用できるコマンドは help で確認できます"),
    })
}

pub struct Server<F> {
    open: Option<F>,
    store: Option<Store>,
    key: Option<String>,
}

impl<F: FnOnce() -> malakt_core::Result<Store>> Server<F> {
    pub fn new(open: F) -> Self {
        Self {
            open: Some(open),
            store: None,
            key: None,
        }
    }
    pub fn set_key(&mut self, key: Option<String>) {
        self.key = key;
    }
    fn call(&mut self, params: &Value) -> Result<Value> {
        if let Some(open) = self.open.take() {
            self.store = Some(open()?);
        }
        let s = self
            .store
            .as_mut()
            .context("プロファイルに接続できません")?;
        let now = now_ms() / 1000;
        ensure!(lock::allows_outside(s, now)?, "ロック中です");
        let grant = access::check(s, self.key.as_deref(), now)?
            .map_err(|d| anyhow::anyhow!(d.to_string()))?;
        let name = params["name"]
            .as_str()
            .context("コマンド名を指定してください")?;
        let args = &params["arguments"];
        if grant.read_only {
            ensure!(
                name.starts_with("get_") || name.starts_with("list_"),
                "読み取り専用です"
            );
            s.read_only(|s| execute(s, name, args))?
        } else {
            execute(s, name, args)
        }
    }
    pub fn handle(&mut self, line: &str) -> Option<String> {
        let msg: Value = serde_json::from_str(line).ok()?;
        let id = msg.get("id")?;
        let params = &msg["params"];
        let result=match msg["method"].as_str()?{
            "initialize"=>json!({"protocolVersion":params["protocolVersion"].as_str().filter(|v|matches!(*v,"2024-11-05"|"2025-03-26")).unwrap_or("2025-06-18"),"capabilities":{"tools":{}},"serverInfo":{"name":NAME,"version":env!("CARGO_PKG_VERSION")}}),
            "ping"=>json!({}),
            "tools/list"=>json!({"tools":definitions()}),
            "tools/call"=>{
                let (error,text)=match self.call(params){Ok(v)=>(false,v.to_string()),Err(e)=>(true,e.to_string())};
                json!({"isError":error,"content":[{"type":"text","text":text}]})
            }
            _=>return Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}}).to_string()),
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    #[test]
    fn loopback_requires_a_grant_checks_each_write_and_closes_on_lock() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("w4a33q")).unwrap();
        let read = s.issue_access_key("m4k8xa", true, false).unwrap();
        let write = s.issue_access_key("u794p5", false, false).unwrap();
        let state = manage(&mut s, "start", Some(39217), Some(false), Some(0)).unwrap();
        let endpoint = state["url"].as_str().unwrap();
        let addr = endpoint
            .trim_start_matches("http://")
            .trim_end_matches("/mcp");
        let call = |key: &str, method: &str, params: Value| {
            let body = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string();
            let mut socket = TcpStream::connect(addr).unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            write!(socket,"POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            let mut out = String::new();
            socket.read_to_string(&mut out).unwrap();
            let data: Value = serde_json::from_str(out.split_once("\r\n\r\n").unwrap().1).unwrap();
            data["result"].clone()
        };
        let add = json!({"name":"create_task","arguments":{"title":"wq2w46"}});
        let list = json!({"name":"list_tasks"});
        assert_eq!(
            call(&read.secret, "initialize", json!({}))["serverInfo"]["name"],
            NAME
        );
        assert_eq!(call("e6c7r4", "tools/call", list.clone())["isError"], true);
        assert_eq!(
            call(&read.secret, "tools/call", add.clone())["isError"],
            true
        );
        assert_eq!(call(&write.secret, "tools/call", add)["isError"], false);
        assert!(call(&read.secret, "tools/call", list.clone())
            .to_string()
            .contains("wq2w46"));
        s.revoke_access_key(&read.key.id).unwrap();
        assert_eq!(call(&read.secret, "tools/call", list)["isError"], true);
        assert_eq!(
            s.tasks(Scope::All, &TaskFilter::default()).unwrap().len(),
            1
        );
        malakt_stop_http();
        assert!(TcpStream::connect(addr).is_err());
        assert!(manage(&mut s, "start", Some(39217), Some(false), Some(0)).is_err());
    }
}
