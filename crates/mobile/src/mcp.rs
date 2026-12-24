use crate::transport::{self, PortMode, Slot};
use anyhow::{bail, ensure, Context, Result};
use malakt_core::{access, lock, now_ms, Scope, Store, TaskFilter};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

pub const NAME: &str = "malakt-mahoz";

static LISTENER: LazyLock<Mutex<(u64, Slot)>> = LazyLock::new(|| Mutex::new((0, Slot::default())));
static HELD: AtomicBool = AtomicBool::new(false);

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

#[no_mangle]
pub extern "C" fn malakt_hold_http(on: bool) {
    HELD.store(on, Ordering::Release);
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_app_malakt_mobile_Main_holdHttp(
    _: jni::JNIEnv,
    _: jni::objects::JClass,
    on: jni::sys::jboolean,
) {
    malakt_hold_http(on != 0);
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

fn has_mobile_format(name: &str) -> bool {
    matches!(
        name,
        "list_tasks" | "get_task" | "list_people" | "list_workspaces" | "list_ai_skills"
    )
}

fn definitions() -> Vec<Value> {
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

pub(super) fn execute(s: &mut Store, name: &str, a: &Value) -> Result<Value> {
    let text = |k: &str| a[k].as_str().map(str::trim).filter(|v| !v.is_empty());
    let required = |k: &str| text(k).with_context(|| format!("{k} が必要です"));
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
            .map(|r| json!({"id":r.id,"name":r.name,"description":r.about(),"apply":r.apply.as_str(),"body":r.body}))
            .collect::<Vec<_>>()),
        "add_comment" if a.get("task_id").is_none() => {
            let mut args = a.clone();
            let task = required("id")?;
            args["task_id"] = json!(task);
            let reply = crate::data_tools::execute(s, name, &args)?;
            let id = reply["id"].as_str().context("コメントを確認してください")?;
            json!(s
                .comments(task)?
                .into_iter()
                .find(|c| c.id == id)
                .context("コメントを確認してください")?)
        }
        _ => crate::data_tools::execute(s, name, a)?,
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
        self.answer(params, HELD.load(Ordering::Acquire))
    }
    fn answer(&mut self, params: &Value, held: bool) -> Result<Value> {
        if let Some(open) = self.open.take() {
            self.store = Some(open()?);
        }
        let s = self
            .store
            .as_mut()
            .context("プロファイルに接続できません")?;
        let now = now_ms() / 1000;
        let unlocked = !held && lock::allows_outside(s, now)?;
        let grant = access::check_while(s, self.key.as_deref(), now, unlocked)?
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
    fn task_fields_and_reviews_work_with_desktop_and_mobile_arguments() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let tools = definitions();
        let task = tools.iter().find(|t| t["name"] == "create_task").unwrap();
        assert!(task["inputSchema"]["properties"]["percent"].is_object());
        let made = execute(
            &mut s,
            "create_task",
            &json!({"title":"p3am7q","percent":25}),
        )
        .unwrap();
        let id = made["id"].as_str().unwrap();
        assert_eq!(s.task(id).unwrap().percent, 25);
        execute(&mut s, "update_task", &json!({"id":id,"percent":75})).unwrap();
        let tasks = execute(&mut s, "list_tasks", &json!({"query":"p3am7q"})).unwrap();
        assert_eq!(tasks["tasks"][0]["id"], id);
        assert_eq!(s.task(id).unwrap().percent, 75);
        execute(
            &mut s,
            "add_comment",
            &json!({"task_id":id,"body":"f45hq8","review":true}),
        )
        .unwrap();
        let reply = execute(&mut s, "add_comment", &json!({"id":id,"body":"r3c4ma"})).unwrap();
        assert_eq!(reply["body"], "r3c4ma");
        assert!(s.comments(id).unwrap().iter().any(|c| c.review));
    }

    #[test]
    fn default_data_views_match_desktop_while_explicit_mobile_views_keep_local_fields() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let t = execute(&mut s, "create_task", &json!({"title":"l3y8g"})).unwrap();
        let definitions = definitions();
        for name in [
            "list_tasks",
            "get_task",
            "list_people",
            "list_workspaces",
            "list_ai_skills",
        ] {
            let item = definitions.iter().find(|d| d["name"] == name).unwrap();
            assert_eq!(
                item["inputSchema"]["properties"]["mobile_format"]["type"],
                "boolean"
            );
            let mut args = if name == "get_task" {
                json!({"id":t["id"]})
            } else {
                json!({})
            };
            let desktop = crate::data_tools::execute(&mut s, name, &args).unwrap();
            let standard = execute(&mut s, name, &args).unwrap();
            assert_eq!(desktop, standard);
            args["mobile_format"] = json!(true);
            let local = execute(&mut s, name, &args).unwrap();
            if name == "get_task" {
                assert!(standard["comments"].is_array());
                assert!(local["updated_at"].is_number());
            } else {
                assert!(local.is_array());
            }
        }
        let list = execute(&mut s, "list_tasks", &Value::Null).unwrap();
        assert_eq!(list["tasks"][0]["id"], t["id"]);
    }

    #[test]
    fn a_locked_screen_answers_only_the_keys_allowed_while_locked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h6tz3m");
        let mut s = Store::open(&path).unwrap();
        s.ensure_self().unwrap();
        let shut = s.issue_access_key("x8vd2k", false, false).unwrap();
        let open = s.issue_access_key("b3nq7w", false, true).unwrap();
        let answers = |key: Option<&str>, held: bool| {
            let mut server = Server::new(|| Store::open(&path));
            server.set_key(key.map(str::to_owned));
            server
                .answer(&json!({"name":"list_tasks","arguments":{}}), held)
                .is_ok()
        };
        assert!(answers(Some(&shut.secret), false));
        assert!(!answers(Some(&shut.secret), true));
        assert!(answers(Some(&open.secret), true));

        let rule = s.add_keyless_rule(false).unwrap();
        assert!(answers(None, false));
        assert!(!answers(None, true));
        let patch = access::KeyPatch {
            while_locked: Some(true),
            ..Default::default()
        };
        s.update_access_key(&rule.id, &patch).unwrap();
        assert!(answers(None, true));
    }

    #[test]
    fn loopback_requires_a_grant_checks_each_write_and_closes_on_lock() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("w4a33q")).unwrap();
        let read = s.issue_access_key("m4k8xa", true, false).unwrap();
        let write = s.issue_access_key("u794p5", false, false).unwrap();
        let state = manage(&mut s, "start", Some(39217), Some(false), Some(0)).unwrap();
        let endpoint = state["url"].as_str().unwrap();
        assert!(endpoint.starts_with("http://127.0.0.1:"));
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
        let stopped = manage(&mut s, "status", None, None, None).unwrap();
        assert_eq!(stopped["url"], Value::Null);
        let before = stopped["epoch"].as_u64();
        let after = manage(&mut s, "stop", None, None, None).unwrap()["epoch"].as_u64();
        assert!(after > before);
    }

    #[test]
    fn mobile_lists_stay_searchable_and_workspaces_are_listed_in_the_local_form() {
        let mut s = Store::open_in_memory().unwrap();
        let ws = s.create_workspace(None, "q7xk2mvp").unwrap();
        for title in ["吾輩は", "猫である"] {
            execute(&mut s, "create_task", &json!({"title":title})).unwrap();
        }
        let found = execute(
            &mut s,
            "list_tasks",
            &json!({"mobile_format":true,"query":"猫"}),
        )
        .unwrap();
        assert_eq!(found["tasks"].as_array().unwrap().len(), 1, "{found}");
        let spaces = execute(&mut s, "list_workspaces", &json!({"mobile_format":true})).unwrap();
        assert_eq!(spaces, json!(s.workspaces().unwrap()));
        assert_eq!(spaces[0]["id"], ws.id);
        let names: Vec<_> = definitions()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        for tool in malakt_ai::api::tools().iter().filter(|t| t.in_app_only) {
            assert!(!names.contains(&tool.name.to_string()), "{}", tool.name);
        }
    }

    #[test]
    fn a_call_from_outside_works_while_the_locked_app_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k3vn8rtc");
        let mut s = Store::open(&path).unwrap();
        s.ensure_self().unwrap();
        lock::enable(&mut s).unwrap();
        lock::mark_open(&mut s, now_ms() / 1000).unwrap();
        s.add_keyless_rule(false).unwrap();
        let mut server = Server::new(|| Store::open(&path));
        let reply = server
            .handle(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_people","arguments":{}}}"#)
            .unwrap();
        assert!(reply.contains("\"isError\":false"), "{reply}");
    }
}
