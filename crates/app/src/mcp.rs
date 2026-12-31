use malakt_words::say;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use malakt_ai::tools;
use malakt_core::access::{self, Denied};
use malakt_core::Store;
pub use malakt_plugins::permit::reads;
use serde_json::{json, Value};

pub const NAME: &str = "malakt-mahoz";
pub const ENV_BIN: &str = "MALAKT_MAHOZ_BIN";
pub const ENV_DB: &str = "MALAKT_MAHOZ_DB";
pub const ENV_KEY: &str = "MALAKT_MAHOZ_KEY";
pub const ENV_BOT: &str = "MALAKT_MAHOZ_BOT";
pub const ENV_CONFIG: &str = "MALAKT_MAHOZ_MCP_CONFIG";

pub const GET_AUTOSTART: &str = "get_autostart";
pub const SET_AUTOSTART: &str = "set_autostart";

pub const GET_ON_TOP: &str = "get_on_top";
pub const SET_ON_TOP: &str = "set_on_top";

const PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

pub const LOCKED: &str =
    "malakt-mahoz はロックされています。アプリを開いて、ロックを解除してください。";
pub const NEEDS_KEY: &str = "malakt-mahoz にはアクセスキーが必要です。アプリの設定の「アクセスキー」でキーを発行して、環境変数 MALAKT_MAHOZ_KEY（HTTP では Authorization: Bearer）で渡してください。";
pub const BAD_KEY: &str =
    "アクセスキーが違うか、失効しています。アプリの設定の「アクセスキー」でキーを発行し直してください。";

pub fn denied_text(denied: &Denied) -> String {
    denied.to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Denied(String),
    Failed(String),
}

impl Refused {
    pub fn text(self) -> String {
        match self {
            Refused::Denied(text) | Refused::Failed(text) => text,
        }
    }
}

const INSTRUCTIONS_HEAD: &str = "\
タスク管理アプリ malakt-mahoz のタスク、ワークスペース、担当者、コメントを読み書きします。\
ID は list_workspaces、list_people、list_tasks で調べてから使ってください。\
日付は YYYY-MM-DD、時刻つきなら YYYY-MM-DD HH:MM で渡します。\
変更は undo で 1 つずつ元に戻せます（このサーバーが動いている間）。\
ユーザーが決めたスキルは list_ai_skills で一覧できます。enabled が true のスキルが description に合う作業では、ids を渡して中身を読み、従ってください。\
ワークスペースのスキルは、そのワークスペースとサブワークスペースのタスクを扱うときに従ってください。";

pub const FOR_MIND: &str =
    "malakt-mahoz の bot の返事を書いているときは、MCP のツールはありません。指示にあるツールを使ってください。";

fn instructions() -> String {
    format!("{INSTRUCTIONS_HEAD}{}", tools::COMMENT_RULE)
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn tool_list() -> Vec<Value> {
    use malakt_ai::api::{self, Group};
    let data = api::tools()
        .iter()
        .filter(|t| t.group == Group::Data && !t.in_app_only)
        .map(|t| {
            let description = t
                .description
                .replace("元に戻せない。", "undo で元に戻せる。");
            json!({"name": t.name, "description": description, "inputSchema": t.schema})
        });
    let own = api::tools()
        .iter()
        .filter(|t| t.group == Group::Mcp)
        .map(|t| json!({"name": t.name, "description": t.description, "inputSchema": t.schema}));
    data.chain(own).collect()
}

pub fn call_tool(
    store: &mut Store,
    now: i64,
    key: Option<&str>,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    call_tool_checked(store, now, key, name, args).map_err(Refused::text)
}

pub fn call_tool_checked(
    store: &mut Store,
    now: i64,
    key: Option<&str>,
    name: &str,
    args: &Value,
) -> Result<String, Refused> {
    malakt_words::built_in(|| call_tool_checked_built_in(store, now, key, name, args))
}

pub(crate) fn write_refused(key: Option<&str>, name: &str) -> String {
    match key {
        Some(key) => say!(
            "アクセスキー「{key}」は読み取りのみです。{name} は使えません。",
            key,
            name
        ),
        None => say!(
            "アクセスキーなしの接続は読み取りのみです。{name} は使えません。",
            name
        ),
    }
}

fn plugin_write_refused(key: Option<&str>, name: &str) -> String {
    match key {
        Some(key) => say!("アクセスキー「{key}」は読み取りのみです。{name} は書き込みの権限があるプラグインのツールなので使えません。", key, name),
        None => say!("アクセスキーなしの接続は読み取りのみです。{name} は書き込みの権限があるプラグインのツールなので使えません。", name),
    }
}

fn call_tool_checked_built_in(
    store: &mut Store,
    now: i64,
    key: Option<&str>,
    name: &str,
    args: &Value,
) -> Result<String, Refused> {
    let core = |e: malakt_core::Error| Refused::Failed(e.to_string());
    let grant = access::check(store, key, now)
        .map_err(core)?
        .map_err(|denied| Refused::Denied(denied_text(&denied)))?;
    if let Some(result) = crate::plugins::mcp_call(store, name, args, grant.read_only) {
        use crate::plugins::McpRefused;
        return result.map_err(|refused| match refused {
            McpRefused::ReadOnly => Refused::Denied(plugin_write_refused(
                grant.key.as_ref().map(|key| key.name.as_str()),
                name,
            )),
            McpRefused::Failed(text) => Refused::Failed(text),
        });
    }
    if grant.read_only {
        if !reads(name) {
            return Err(Refused::Denied(write_refused(
                grant.key.as_ref().map(|key| key.name.as_str()),
                name,
            )));
        }
        return store
            .read_only(|store| run_tool(store, name, args))
            .map_err(core)?
            .map_err(Refused::Failed);
    }
    run_tool(store, name, args).map_err(Refused::Failed)
}

fn run_tool(store: &mut Store, name: &str, args: &Value) -> Result<String, String> {
    let core = |e: malakt_core::Error| e.to_string();
    match name {
        "undo" => {
            let done = store.undo().map_err(core)?;
            Ok(json!({"undone": done}).to_string())
        }
        "redo" => {
            let done = store.redo().map_err(core)?;
            Ok(json!({"redone": done}).to_string())
        }
        _ if tools::in_app_only(name) => Err(say!("{name} というツールはありません", name)),
        GET_AUTOSTART | SET_AUTOSTART => autostart(&crate::autostart::process(), name, args),
        GET_ON_TOP | SET_ON_TOP => on_top(store, name, args),
        _ => {
            let author = store
                .people()
                .map_err(core)?
                .into_iter()
                .find(|p| p.is_self)
                .map(|p| p.id);
            let write = tools::writes(name);
            if write {
                store.undo_mark().map_err(core)?;
            }
            let result = tools::execute(store, author.as_deref(), name, args);
            if write {
                store.undo_mark().map_err(core)?;
            }
            result
        }
    }
}

fn on_top(store: &mut Store, name: &str, args: &Value) -> Result<String, String> {
    use crate::on_top::{self, Kind};
    if name == SET_ON_TOP {
        let on = args
            .get("on")
            .and_then(Value::as_bool)
            .ok_or(say!("on（true か false）が必要です"))?;
        let kind = Kind::parse(args.get("window").and_then(Value::as_str).unwrap_or("task"))?;
        on_top::ask(store, kind, on)?;
        return Ok(
            json!({"window": kind.key(), "on_top": on, "applies_within_seconds": 2}).to_string(),
        );
    }
    Ok(Value::Object(on_top::stored(store)?).to_string())
}

fn autostart(
    launcher: &crate::autostart::Launcher,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    if name == SET_AUTOSTART {
        let on = args
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or(say!("enabled（true か false）が必要です"))?;
        if !launcher.available {
            return Err(say!("この OS ではスタートアップに登録できません").into());
        }
        (launcher.write)(on)?;
    }
    let on = launcher.available && (launcher.read)()?;
    Ok(json!({"autostart": on, "available": launcher.available}).to_string())
}

pub fn config_json(exe: &Path, db: Option<&Path>, key: Option<&str>) -> Value {
    let mut server = json!({
        "type": "stdio",
        "command": exe.to_string_lossy(),
        "args": ["mcp"],
    });
    let mut env = serde_json::Map::new();
    if let Some(db) = db {
        env.insert(ENV_DB.to_owned(), db.to_string_lossy().into());
    }
    if let Some(key) = key {
        env.insert(ENV_KEY.to_owned(), key.into());
    }
    if !env.is_empty() {
        server["env"] = Value::Object(env);
    }
    json!({"mcpServers": {NAME: server}})
}

pub fn profile_config_json(exe: &Path, db: Option<&Path>, key: Option<&str>) -> Value {
    with_env(config_json(exe, db, key), &crate::profiles::export_env())
}

fn with_env(mut config: Value, env: &[(String, String)]) -> Value {
    let server = &mut config["mcpServers"][NAME];
    for (name, value) in env {
        if !server.get("env").is_some_and(Value::is_object) {
            server["env"] = json!({});
        }
        server["env"][name.as_str()] = value.as_str().into();
    }
    config
}

pub fn claude_add_command(exe: &Path, key: &str, env: &[(String, String)]) -> String {
    let quote = |text: &str| {
        if text.contains(' ') {
            format!("\"{text}\"")
        } else {
            text.to_owned()
        }
    };
    let exe = quote(&exe.to_string_lossy());
    let mut command = format!("claude mcp add --scope user {NAME} -e {ENV_KEY}={key}");
    for (name, value) in env {
        command += &format!(" -e {}", quote(&format!("{name}={value}")));
    }
    command + &format!(" -- {exe} mcp")
}

pub fn terminal_env(exe: &Path, db: &Path, config: Option<&Path>) -> Vec<(String, String)> {
    let mut env = vec![
        (ENV_BIN.to_owned(), exe.to_string_lossy().into_owned()),
        (ENV_DB.to_owned(), db.to_string_lossy().into_owned()),
    ];
    if let Some(config) = config {
        env.push((ENV_CONFIG.to_owned(), config.to_string_lossy().into_owned()));
    }
    env
}

pub fn shell_env() -> Vec<(String, String)> {
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    let mut env = terminal_env(&exe, &crate::database_path(), None);
    env.push((
        crate::profiles::ENV_DATA.to_owned(),
        crate::profiles::base_dir().to_string_lossy().into_owned(),
    ));
    env.push((
        crate::profiles::ENV.to_owned(),
        crate::profiles::current_id(),
    ));
    env
}

pub fn write_config(path: &Path, exe: &Path, db: Option<&Path>) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(&config_json(exe, db, None))? + "\n";
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text)
}

pub use malakt_core::home::running_file;

pub struct Running(#[allow(dead_code)] std::fs::File);

pub fn mark_running(db: &Path) -> std::io::Result<Running> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(running_file(db))?;
    for _ in 0..50 {
        match file.try_lock() {
            Ok(()) => return Ok(Running(file)),
            Err(std::fs::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
    }
    Err(std::io::Error::other(say!(
        "ほかのアプリがロックしています"
    )))
}

pub fn app_running(db: &Path) -> bool {
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .open(running_file(db))
    else {
        return false;
    };
    match file.try_lock_shared() {
        Ok(()) => false,
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(std::fs::TryLockError::Error(_)) => true,
    }
}

pub const ENV_PID_FILE: &str = "MALAKT_MAHOZ_PID_FILE";

static PID_FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn note_pid() {
    let Some(file) = std::env::var_os(ENV_PID_FILE).map(PathBuf::from) else {
        return;
    };
    if let Err(error) = std::fs::write(&file, std::process::id().to_string()) {
        eprintln!(
            "MCP サーバーの番号を {} に書けませんでした: {error}",
            file.display()
        );
        return;
    }
    let _ = PID_FILE.set(file);
}

pub fn forget_pid() {
    let Some(file) = PID_FILE.get() else {
        return;
    };
    if let Ok(open) = std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(file)
    {
        drop(open);
    }
}

pub fn exit_when_app_closes(db: PathBuf) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(300));
        if !app_running(&db) {
            forget_pid();
            std::process::exit(0);
        }
    });
}

static RUNNING: std::sync::Mutex<Option<Running>> = std::sync::Mutex::new(None);
static RUNNING_DB: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn hold_running(db: &Path) -> std::io::Result<()> {
    let running = mark_running(db)?;
    *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = Some(running);
    let _ = RUNNING_DB.set(db.to_owned());
    Ok(())
}

pub fn quitting() -> bool {
    RUNNING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .is_some()
}

pub fn release_for_install() -> bool {
    let held = quitting();
    if held {
        std::thread::sleep(std::time::Duration::from_millis(800));
    }
    held
}

pub fn resume() -> std::io::Result<()> {
    match RUNNING_DB.get() {
        Some(db) => hold_running(db),
        None => Ok(()),
    }
}

pub fn by_bot(store: &Store, actor: malakt_core::Actor, bot: Option<&str>) -> malakt_core::Actor {
    let Some(id) = bot.map(str::trim).filter(|id| !id.is_empty()) else {
        return actor;
    };
    match store.ai_bot(id) {
        Ok(bot) => actor.by_bot(&bot.id, &bot.name),
        Err(_) => actor,
    }
}

pub struct Server<F> {
    open: Option<F>,
    store: Option<Store>,
    key: Option<String>,
    now: fn() -> i64,
    actor: malakt_core::Actor,
    bot: Option<String>,
    mind: bool,
}

impl<F: FnOnce() -> malakt_core::Result<Store>> Server<F> {
    pub fn new(open: F) -> Self {
        Self {
            open: Some(open),
            store: None,
            key: None,
            now: unix_now,
            actor: malakt_core::Actor::agent(""),
            bot: None,
            mind: false,
        }
    }

    pub fn with_mind(mut self, mind: bool) -> Self {
        self.mind = mind;
        self
    }

    pub fn with_bot(mut self, bot: Option<String>) -> Self {
        self.bot = bot;
        self
    }

    pub fn with_key(mut self, key: Option<String>) -> Self {
        self.key = key;
        self
    }

    pub fn set_key(&mut self, key: Option<String>) {
        self.key = key;
    }

    pub fn with_clock(mut self, now: fn() -> i64) -> Self {
        self.now = now;
        self
    }

    fn store(&mut self) -> Result<&mut Store, String> {
        if self.store.is_none() {
            let open = self.open.take().ok_or(say!(
                "データベースを開けませんでした。malakt-mahoz mcp を起動し直してください。"
            ))?;
            self.store = Some(open().map_err(|e| say!("データベースを開けませんでした: {e}", e))?);
        }
        Ok(self.store.as_mut().expect("直前に開いた"))
    }

    fn call(&mut self, params: &Value) -> Result<String, String> {
        if self.mind {
            return Err(FOR_MIND.to_owned());
        }
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or(say!("name が必要です"))?;
        let empty = json!({});
        let args = match params.get("arguments") {
            None | Some(Value::Null) => &empty,
            Some(args) => args,
        };
        let now = (self.now)();
        let actor = self.actor.clone();
        let (key, bot) = (self.key.clone(), self.bot.clone());
        let store = self.store()?;
        let actor = by_bot(store, actor, bot.as_deref());
        store.set_actor(actor);
        call_tool(store, now, key.as_deref(), name, args)
    }

    pub fn handle(&mut self, line: &str) -> Option<String> {
        let message: Value = match serde_json::from_str(line) {
            Ok(message) => message,
            Err(error) => {
                return Some(
                    json!({"jsonrpc": "2.0", "id": null,
                           "error": {"code": -32700, "message": error.to_string()}})
                    .to_string(),
                )
            }
        };
        let id = message.get("id").filter(|id| !id.is_null())?.clone();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let null = Value::Null;
        let params = message.get("params").unwrap_or(&null);
        let result = match method {
            "initialize" => {
                if let Some(name) = params.pointer("/clientInfo/name").and_then(Value::as_str) {
                    self.actor = malakt_core::Actor::agent(name);
                }
                let asked = params.get("protocolVersion").and_then(Value::as_str);
                let version = asked
                    .filter(|v| PROTOCOLS.contains(v))
                    .unwrap_or(PROTOCOLS[0]);
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": NAME, "version": env!("CARGO_PKG_VERSION")},
                    "instructions": if self.mind { FOR_MIND.to_owned() } else { instructions() },
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" if self.mind => Ok(json!({"tools": []})),
            "tools/list" => {
                let mut list = tool_list();
                if let Ok(store) = self.store() {
                    list.extend(crate::plugins::mcp_tools(store));
                }
                Ok(json!({"tools": list}))
            }
            "tools/call" => {
                let (text, failed) = match self.call(params) {
                    Ok(text) => (text, false),
                    Err(text) => (text, true),
                };
                Ok(json!({"content": [{"type": "text", "text": text}], "isError": failed}))
            }
            other => Err(
                json!({"code": -32601, "message": say!("知らないメソッドです: {other}", other)}),
            ),
        };
        let mut reply = json!({"jsonrpc": "2.0", "id": id});
        match result {
            Ok(result) => reply["result"] = result,
            Err(error) => reply["error"] = error,
        }
        Some(reply.to_string())
    }

    pub fn serve(&mut self, input: &mut dyn BufRead, out: &mut dyn Write) -> std::io::Result<()> {
        let mut line = String::new();
        loop {
            line.clear();
            if input.read_line(&mut line)? == 0 {
                return Ok(());
            }
            if line.trim().is_empty() {
                continue;
            }
            if let Some(reply) = self.handle(line.trim()) {
                writeln!(out, "{reply}")?;
                out.flush()?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_core::{lock, Status, TaskDraft};

    fn server(path: &Path) -> Server<impl FnOnce() -> malakt_core::Result<Store> + '_> {
        Server::new(move || Store::open(path)).with_clock(|| 1_000)
    }

    fn ask<F: FnOnce() -> malakt_core::Result<Store>>(
        server: &mut Server<F>,
        method: &str,
        params: Value,
    ) -> Value {
        let line = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params});
        let reply: Value =
            serde_json::from_str(&server.handle(&line.to_string()).unwrap()).unwrap();
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], 7);
        reply
    }

    fn tool<F: FnOnce() -> malakt_core::Result<Store>>(
        server: &mut Server<F>,
        name: &str,
        args: Value,
    ) -> Value {
        let reply = ask(
            server,
            "tools/call",
            json!({"name": name, "arguments": args}),
        );
        let result = &reply["result"];
        let text = result["content"][0]["text"].as_str().unwrap();
        assert_eq!(result["isError"], false, "{text}");
        serde_json::from_str(text).unwrap()
    }

    fn failure<F: FnOnce() -> malakt_core::Result<Store>>(
        server: &mut Server<F>,
        name: &str,
        args: Value,
    ) -> String {
        let reply = ask(
            server,
            "tools/call",
            json!({"name": name, "arguments": args}),
        );
        assert_eq!(reply["result"]["isError"], true);
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn handshake_and_tool_list() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("none").join("data.sqlite3");
        let mut s = server(&missing);
        let reply = ask(
            &mut s,
            "initialize",
            json!({"protocolVersion": "2025-03-26", "capabilities": {},
                   "clientInfo": {"name": "test", "version": "0"}}),
        );
        assert_eq!(reply["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(reply["result"]["serverInfo"]["name"], NAME);
        assert!(reply["result"]["capabilities"]["tools"].is_object());
        let reply = ask(
            &mut s,
            "initialize",
            json!({"protocolVersion": "2099-01-01"}),
        );
        assert_eq!(reply["result"]["protocolVersion"], PROTOCOLS[0]);
        assert_eq!(
            s.handle(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
            None
        );
        assert_eq!(ask(&mut s, "ping", json!({}))["result"], json!({}));

        let reply = ask(&mut s, "tools/list", json!({}));
        let tools = reply["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        for name in [
            "list_tasks",
            "get_task",
            "create_task",
            "add_comment",
            "undo",
            "redo",
        ] {
            assert!(names.contains(&name), "{name}");
        }
        assert!(!names.contains(&tools::RUN_SHELL));
        assert!(!names.contains(&tools::GITHUB_FETCH));
        assert!(!names.contains(&tools::REPO_FETCH));
        assert!(!names.contains(&tools::SLACK_FETCH));
        for t in tools {
            assert_eq!(t["inputSchema"]["type"], "object", "{t}");
            assert!(!t["description"].as_str().unwrap().is_empty());
            assert!(!t["description"].as_str().unwrap().contains("元に戻せない"));
            if t["name"] == "add_comment" {
                assert!(t["description"].as_str().unwrap().contains("事実だけ"));
                assert!(instructions().contains(tools::COMMENT_RULE));
                assert!(instructions().contains("list_ai_skills"));
            }
        }
        let writes = malakt_ai::api::tools()
            .iter()
            .filter(|t| t.group == malakt_ai::api::Group::Data && t.writes);
        for tool in writes {
            assert!(names.contains(&tool.name), "{}", tool.name);
        }
        assert!(!missing.exists());

        let reply = ask(&mut s, "resources/list", json!({}));
        assert_eq!(reply["error"]["code"], -32601);
        let broken: Value = serde_json::from_str(&s.handle("{oops").unwrap()).unwrap();
        assert_eq!(broken["error"]["code"], -32700);
    }

    #[test]
    fn changes_from_a_bot_agent_are_by_the_bot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let (bot, task) = {
            let mut store = Store::open(&path).unwrap();
            let bot = store.create_ai_bot("w4ksd8qe", "").unwrap();
            let draft = TaskDraft::titled("x2mnc7bt");
            (bot, store.create_task(None, &draft).unwrap().id)
        };
        let connect = |bot: Option<&str>| {
            let mut s = server(&path).with_bot(bot.map(str::to_owned));
            ask(
                &mut s,
                "initialize",
                json!({"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": "h7rq2ytp", "version": "1"}}),
            );
            s
        };
        let agent = malakt_core::Actor::agent("h7rq2ytp");
        let mut s = connect(Some(&bot.id));
        tool(
            &mut s,
            "add_comment",
            json!({"task_id": task, "body": "p9vz3lua"}),
        );
        drop(s);
        let store = Store::open(&path).unwrap();
        let comment = store.comments(&task).unwrap().remove(0);
        assert_eq!(comment.actor, agent.clone().by_bot(&bot.id, "w4ksd8qe"));
        assert_eq!(comment.actor.badge().as_deref(), Some("h7rq2ytp"));
        drop(store);

        for id in ["", "zz0bq1ny"] {
            let mut s = connect(Some(id));
            tool(
                &mut s,
                "add_comment",
                json!({"task_id": task, "body": "d4ow8jxk"}),
            );
            drop(s);
            let store = Store::open(&path).unwrap();
            let last = store.comments(&task).unwrap().pop().unwrap();
            assert_eq!(last.actor, agent, "{id}");
        }
    }

    #[test]
    fn changes_are_by_the_connected_agent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        drop(Store::open(&path).unwrap());
        let mut s = server(&path);
        ask(
            &mut s,
            "initialize",
            json!({"protocolVersion": "2025-03-26", "capabilities": {},
                   "clientInfo": {"name": "claude-code", "version": "2"}}),
        );
        let made = tool(&mut s, "create_task", json!({"title": "ここで始め"}));
        let id = made["id"].as_str().unwrap().to_owned();
        drop(s);
        let store = Store::open(&path).unwrap();
        let task = store.task(&id).unwrap();
        assert_eq!(task.created_by, malakt_core::Actor::agent("claude-code"));
        assert_eq!(
            store.changes(&id).unwrap()[0].actor,
            malakt_core::Actor::agent("claude-code")
        );
        drop(store);

        let mut s = server(&path);
        tool(
            &mut s,
            "update_task",
            json!({"id": id, "status": "in_process"}),
        );
        drop(s);
        let task = Store::open(&path).unwrap().task(&id).unwrap();
        assert_eq!(task.updated_by, malakt_core::Actor::agent(""));
    }

    #[test]
    fn reads_writes_and_undo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        {
            let mut store = Store::open(&path).unwrap();
            store.ensure_self().unwrap();
            let w = store.create_workspace(None, "族であったそ").unwrap();
            let draft = TaskDraft::titled("食うという話で");
            store.create_task(Some(&w.id), &draft).unwrap();
        }
        let mut s = server(&path);
        let workspaces = tool(&mut s, "list_workspaces", json!({}));
        assert_eq!(workspaces[0]["name"], "族であったそ");
        let workspace = workspaces[0]["id"].as_str().unwrap().to_owned();
        let listed = tool(&mut s, "list_tasks", json!({"workspace_id": workspace}));
        assert_eq!(listed["total"], 1);
        let first = listed["tasks"][0]["id"].as_str().unwrap().to_owned();

        let made = tool(
            &mut s,
            "create_task",
            json!({"title": "ここで始め", "workspace_id": workspace, "due": "2026-12-01"}),
        );
        let id = made["id"].as_str().unwrap().to_owned();
        tool(
            &mut s,
            "update_task",
            json!({"id": id, "status": "in_process"}),
        );
        tool(
            &mut s,
            "add_comment",
            json!({"task_id": id, "body": "ら別段恐ろしい"}),
        );
        let got = tool(&mut s, "get_task", json!({"id": id}));
        assert_eq!(got["status"], "in_process");
        assert_eq!(got["comments"][0]["body"], "ら別段恐ろしい");
        assert!(got["comments"][0]["author_id"].is_string());

        let app = Store::open(&path).unwrap();
        assert_eq!(app.task(&id).unwrap().status, Status::InProcess);

        assert_eq!(tool(&mut s, "undo", json!({}))["undone"], true);
        assert!(app.comments(&id).unwrap().is_empty());
        assert_eq!(tool(&mut s, "undo", json!({}))["undone"], true);
        assert_eq!(app.task(&id).unwrap().status, Status::NeedsAction);
        assert_eq!(tool(&mut s, "redo", json!({}))["redone"], true);
        assert_eq!(app.task(&id).unwrap().status, Status::InProcess);

        tool(&mut s, "delete_task", json!({"id": first}));
        assert!(app.task(&first).is_err());
        assert_eq!(tool(&mut s, "undo", json!({}))["undone"], true);
        assert_eq!(app.task(&first).unwrap().title, "食うという話で");

        tool(&mut s, "list_tasks", json!({}));
        for _ in 0..2 {
            assert_eq!(tool(&mut s, "undo", json!({}))["undone"], true);
        }
        assert!(app.task(&id).is_err());
        assert_eq!(tool(&mut s, "undo", json!({}))["undone"], false);

        let text = failure(&mut s, "get_task", json!({"id": "nope"}));
        assert!(text.contains("見つかりません"), "{text}");
        let text = failure(&mut s, "run_shell", json!({"command": "echo"}));
        assert!(text.contains("ありません"), "{text}");
        let reply = ask(&mut s, "tools/call", json!({}));
        assert_eq!(reply["result"]["isError"], true);
        assert_eq!(tool(&mut s, "list_tasks", json!({}))["total"], 1);
    }

    #[test]
    fn nothing_is_readable_while_the_app_is_locked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut app = Store::open(&path).unwrap();
        let draft = TaskDraft::titled("名前は");
        app.create_task(None, &draft).unwrap();
        lock::enable(&mut app).unwrap();

        let mut s = server(&path);
        for (name, args) in [
            ("list_tasks", json!({})),
            ("list_workspaces", json!({})),
            ("create_task", json!({"title": "x"})),
            ("undo", json!({})),
        ] {
            let text = failure(&mut s, name, args);
            assert_eq!(text, LOCKED);
            assert!(!text.contains("名前は"));
        }
        assert_eq!(
            app.tasks(malakt_core::Scope::All, &Default::default())
                .unwrap()
                .len(),
            1
        );

        lock::mark_open(&mut app, 1_000).unwrap();
        assert_eq!(tool(&mut s, "list_tasks", json!({}))["total"], 1);
        lock::mark_closed(&mut app).unwrap();
        assert_eq!(failure(&mut s, "list_tasks", json!({})), LOCKED);
        lock::mark_open(&mut app, 1_000 - lock::OPEN_FOR - 1).unwrap();
        assert_eq!(failure(&mut s, "list_tasks", json!({})), LOCKED);
    }

    #[test]
    fn on_top_is_read_and_asked() {
        let mut store = Store::open_in_memory().unwrap();
        let call = |store: &mut Store, name, args| -> Value {
            serde_json::from_str(&on_top(store, name, &args).unwrap()).unwrap()
        };
        assert_eq!(
            call(&mut store, GET_ON_TOP, json!({})),
            json!({"task": false, "pomodoro": false, "timer": false, "chat": false, "shell": false})
        );
        let reply = call(&mut store, SET_ON_TOP, json!({"on": true}));
        assert_eq!(reply["window"], "task");
        assert_eq!(
            store.setting("window.on_top.ask.task").unwrap().as_deref(),
            Some("1")
        );
        call(
            &mut store,
            SET_ON_TOP,
            json!({"on": false, "window": "shell"}),
        );
        assert_eq!(
            store.setting("window.on_top.ask.shell").unwrap().as_deref(),
            Some("0")
        );
        assert!(on_top(&mut store, SET_ON_TOP, &json!({"window": "task"})).is_err());
        assert!(on_top(&mut store, SET_ON_TOP, &json!({"on": true, "window": "x"})).is_err());
    }

    #[test]
    fn autostart_is_read_and_switched() {
        use std::sync::{Arc, Mutex};
        let on = Arc::new(Mutex::new(false));
        let (read, write) = (on.clone(), on.clone());
        let launcher = crate::autostart::Launcher {
            available: true,
            read: Arc::new(move || Ok(*read.lock().unwrap())),
            write: Arc::new(move |value| {
                *write.lock().unwrap() = value;
                Ok(())
            }),
        };
        let call = |name, args| -> Value {
            serde_json::from_str(&autostart(&launcher, name, &args).unwrap()).unwrap()
        };
        assert_eq!(call(GET_AUTOSTART, json!({}))["autostart"], false);
        assert_eq!(
            call(SET_AUTOSTART, json!({"enabled": true}))["autostart"],
            true
        );
        assert!(*on.lock().unwrap());
        assert_eq!(call(GET_AUTOSTART, json!({}))["autostart"], true);
        assert_eq!(
            call(SET_AUTOSTART, json!({"enabled": false}))["autostart"],
            false
        );
        assert!(autostart(&launcher, SET_AUTOSTART, &json!({})).is_err());

        let none = crate::autostart::Launcher::none();
        let text = autostart(&none, GET_AUTOSTART, &json!({})).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap(),
            json!({"autostart": false, "available": false})
        );
        assert_eq!(
            autostart(&none, SET_AUTOSTART, &json!({"enabled": true})),
            Err("この OS ではスタートアップに登録できません".into())
        );
        let broken = crate::autostart::Launcher {
            available: true,
            read: Arc::new(|| Ok(false)),
            write: Arc::new(|_| Err("スタートアップに登録できませんでした: 拒否".into())),
        };
        assert_eq!(
            autostart(&broken, SET_AUTOSTART, &json!({"enabled": true})),
            Err("スタートアップに登録できませんでした: 拒否".into())
        );
    }

    fn keyed<'a>(
        path: &'a Path,
        key: &str,
    ) -> Server<impl FnOnce() -> malakt_core::Result<Store> + 'a> {
        server(path).with_key(Some(key.to_owned()))
    }

    #[test]
    fn a_read_only_key_reads_everything_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut app = Store::open(&path).unwrap();
        app.ensure_self().unwrap();
        let w = app.create_workspace(None, "族であったそ").unwrap();
        let draft = TaskDraft::titled("食うという話で");
        let task = app.create_task(Some(&w.id), &draft).unwrap();
        let page = app
            .create_artifact(
                Some(&task.id),
                "生という人",
                malakt_core::artifact::Kind::Markdown,
                "# 会場",
            )
            .unwrap();
        let key = app.issue_access_key("られてぷ", true, false).unwrap();

        let mut s = keyed(&path, &key.secret);
        let names: Vec<String> = tool_list()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        let mut read = 0;
        for name in &names {
            let args = match name.as_str() {
                "get_task" => json!({"id": task.id}),
                "get_artifact" | "list_artifact_versions" => json!({"id": page.id}),
                "get_due_alerts" => json!({"task_id": task.id}),
                "get_workspace" | "get_workspace_settings" => json!({"id": w.id}),
                _ => json!({}),
            };
            if reads(name) {
                tool(&mut s, name, args);
                read += 1;
            } else {
                let text = failure(&mut s, name, args);
                assert!(
                    text.contains(&write_refused(Some("られてぷ"), name)),
                    "{name}: {text}"
                );
            }
        }
        assert!(read >= 10, "{read}");
        let writes = malakt_ai::api::tools()
            .iter()
            .filter(|t| t.group == malakt_ai::api::Group::Data && t.writes);
        for tool in writes {
            assert!(!reads(tool.name), "{}", tool.name);
        }
        assert_eq!(
            app.tasks(malakt_core::Scope::All, &Default::default())
                .unwrap()
                .len(),
            1
        );
        let patch = malakt_core::access::KeyPatch {
            read_only: Some(false),
            ..Default::default()
        };
        app.update_access_key(&key.key.id, &patch).unwrap();
        tool(&mut s, "create_task", json!({"title": "ここで始め"}));
        app.revoke_access_key(&key.key.id).unwrap();
        assert_eq!(failure(&mut s, "list_tasks", json!({})), BAD_KEY);
    }

    fn copy_example_plugin(root: &Path, write: bool) {
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/task-markdown");
        let id = if write {
            "task-markdown-w"
        } else {
            "task-markdown"
        };
        let dir = root.join(id);
        std::fs::create_dir(&dir).unwrap();
        std::fs::copy(example.join("plugin.wasm"), dir.join("plugin.wasm")).unwrap();
        let mut toml = std::fs::read_to_string(example.join("plugin.toml")).unwrap();
        if write {
            toml = toml
                .replace("id = \"task-markdown\"", "id = \"task-markdown-w\"")
                .replace(
                    "permissions = [\"read\"]",
                    "permissions = [\"read\", \"write\"]",
                );
        }
        std::fs::write(dir.join("plugin.toml"), toml).unwrap();
    }

    #[test]
    fn plugin_tools_are_listed_and_called() {
        use crate::plugins::{SETTING_APPROVED, SETTING_DEFAULT, SETTING_DIRS};
        let dir = tempfile::tempdir().unwrap();
        let plugins = tempfile::tempdir().unwrap();
        copy_example_plugin(plugins.path(), false);
        copy_example_plugin(plugins.path(), true);
        let path = dir.path().join("data.sqlite3");
        let mut app = Store::open(&path).unwrap();
        let folders = json!([plugins.path().display().to_string()]).to_string();
        app.set_setting(SETTING_DEFAULT, Some("off")).unwrap();
        app.set_setting(SETTING_DIRS, Some(&folders)).unwrap();
        let task = app
            .create_task(None, &TaskDraft::titled("ここで始め"))
            .unwrap();
        app.set_setting(
            &crate::plugin_views::values_key("task-markdown"),
            Some(r#"{"heading": "たしかも"}"#),
        )
        .unwrap();
        fn names<F: FnOnce() -> malakt_core::Result<Store>>(s: &mut Server<F>) -> Vec<String> {
            ask(s, "tools/list", json!({}))["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_owned())
                .collect()
        }
        let key = app.issue_access_key("られてぷ", true, false).unwrap();
        let mut s = keyed(&path, &key.secret);
        assert!(!names(&mut s).iter().any(|n| n.contains("__")));
        let off = failure(
            &mut s,
            "task-markdown__checklist",
            json!({"task_id": task.id}),
        );
        assert_eq!(off, "プラグイン「Markdown でコピー」は無効です");

        let found = crate::plugins::load(&app);
        let approved: serde_json::Map<String, Value> = found
            .found
            .plugins
            .iter()
            .map(|p| {
                let permissions: Vec<&str> =
                    p.manifest.permissions.iter().map(|p| p.code()).collect();
                (
                    p.manifest.id.clone(),
                    json!({"hash": p.hash, "permissions": permissions}),
                )
            })
            .collect();
        assert_eq!(approved.len(), 2);
        app.set_setting(SETTING_APPROVED, Some(&Value::Object(approved).to_string()))
            .unwrap();
        let listed = names(&mut s);
        assert!(
            listed.contains(&"task-markdown__checklist".to_owned()),
            "{listed:?}"
        );
        assert!(listed.contains(&"task-markdown-w__checklist".to_owned()));
        let result = tool(
            &mut s,
            "task-markdown__checklist",
            json!({"task_id": task.id}),
        );
        assert_eq!(result["markdown"], "## たしかも\n- [ ] ここで始め");
        let denied = failure(
            &mut s,
            "task-markdown-w__checklist",
            json!({"task_id": task.id}),
        );
        let refused = plugin_write_refused(Some("られてぷ"), "task-markdown-w__checklist");
        assert!(denied.contains(&refused), "{denied}");
        let mut full = server(&path);
        let result = tool(
            &mut full,
            "task-markdown-w__checklist",
            json!({"task_id": task.id}),
        );
        assert_eq!(result["markdown"], "- [ ] ここで始め");
        let error = failure(&mut full, "task-markdown__checklist", json!({}));
        assert!(error.contains("task_id が必要です"), "{error}");
        std::fs::write(
            plugins.path().join("task-markdown/plugin.wasm"),
            b"\0asm\x01\0\0\0",
        )
        .unwrap();
        let changed = failure(
            &mut full,
            "task-markdown__checklist",
            json!({"task_id": task.id}),
        );
        assert!(changed.contains("もう一度有効に"), "{changed}");
        assert!(!names(&mut full).contains(&"task-markdown__checklist".to_owned()));
    }

    #[test]
    fn denials_read_the_same_everywhere() {
        assert_eq!(denied_text(&Denied::Locked), LOCKED);
        assert_eq!(denied_text(&Denied::NeedsKey), NEEDS_KEY);
        assert_eq!(denied_text(&Denied::BadKey), BAD_KEY);
    }

    #[test]
    fn keys_and_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut app = Store::open(&path).unwrap();
        lock::enable(&mut app).unwrap();
        let plain = app.issue_access_key("始めて", false, false).unwrap();
        let always = app.issue_access_key("いつでも", false, true).unwrap();

        let mut s = keyed(&path, &plain.secret);
        assert_eq!(failure(&mut s, "list_tasks", json!({})), LOCKED);
        let mut s = keyed(&path, &always.secret);
        tool(&mut s, "create_task", json!({"title": "何だかフ"}));
        assert_eq!(tool(&mut s, "undo", json!({}))["undone"], true);
        let mut s = server(&path);
        assert_eq!(failure(&mut s, "list_tasks", json!({})), LOCKED);

        lock::mark_open(&mut app, 1_000).unwrap();
        tool(&mut s, "list_tasks", json!({}));
        let rule = app.keyless_rules().unwrap().remove(0);
        app.remove_keyless_rule(&rule.id).unwrap();
        assert_eq!(failure(&mut s, "list_tasks", json!({})), NEEDS_KEY);
        let mut s = keyed(&path, &plain.secret);
        tool(&mut s, "list_tasks", json!({}));
        app.add_keyless_rule(true).unwrap();
        let mut s = server(&path);
        tool(&mut s, "list_tasks", json!({}));
        let text = failure(&mut s, "create_task", json!({"title": "x"}));
        assert!(text.contains(&write_refused(None, "create_task")), "{text}");
        let mut s = keyed(&path, "mmak_nope");
        assert_eq!(failure(&mut s, "list_tasks", json!({})), BAD_KEY);
    }

    #[test]
    fn the_server_of_the_agent_that_writes_a_bot_s_reply_has_no_tools() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mm.db");
        let mut server = server(&path).with_mind(true);
        let asked = |server: &mut Server<_>, method: &str, params: Value| -> Value {
            let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
            serde_json::from_str(&server.handle(&line.to_string()).unwrap()).unwrap()
        };
        let listed = asked(&mut server, "tools/list", json!({}));
        assert_eq!(listed["result"]["tools"], json!([]));
        let started = asked(&mut server, "initialize", json!({}));
        assert_eq!(started["result"]["instructions"], FOR_MIND);
        let called = asked(
            &mut server,
            "tools/call",
            json!({"name": "create_task", "arguments": {"title": "q7xk2mvp"}}),
        );
        assert_eq!(called["result"]["isError"], true);
        assert!(!path.exists());
    }

    #[test]
    fn serve_answers_line_by_line_and_reports_a_database_that_cannot_open() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = server(dir.path());
        let input = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_tasks"}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_tasks"}}"#,
        ]
        .join("\n");
        let mut out = Vec::new();
        s.serve(&mut input.as_bytes(), &mut out).unwrap();
        let lines: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["id"], 1);
        for (line, id) in lines[1..].iter().zip([2, 3]) {
            assert_eq!(line["id"], id);
            assert_eq!(line["result"]["isError"], true);
            let text = line["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains("データベースを開けませんでした"), "{text}");
        }
    }

    #[test]
    fn the_running_mark_is_kept_beside_the_database() {
        let db = Path::new("k3vn8rtc").join("data.sqlite3");
        let mark = Path::new("k3vn8rtc").join("data.sqlite3.running");
        assert_eq!(running_file(&db), mark);
    }

    #[test]
    fn config_and_environment() {
        let exe = Path::new("/opt/malakt-mahoz/malakt-mahoz");
        let config = config_json(exe, None, None);
        let server = &config["mcpServers"][NAME];
        assert_eq!(server["command"], "/opt/malakt-mahoz/malakt-mahoz");
        assert_eq!(server["args"], json!(["mcp"]));
        assert!(server.get("env").is_none());
        let db = Path::new("/data/タスク.sqlite3");
        let config = config_json(exe, Some(db), None);
        assert_eq!(
            config["mcpServers"][NAME]["env"][ENV_DB],
            "/data/タスク.sqlite3"
        );

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("deep").join("mcp.json");
        write_config(&file, exe, Some(db)).unwrap();
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(written, config);
        write_config(&file, exe, Some(db)).unwrap();

        let config = config_json(exe, Some(db), Some("mmak_abc"));
        let env = &config["mcpServers"][NAME]["env"];
        assert_eq!(env[ENV_DB], "/data/タスク.sqlite3");
        assert_eq!(env[ENV_KEY], "mmak_abc");
        assert_eq!(
            config_json(exe, None, Some("mmak_abc"))["mcpServers"][NAME]["env"],
            json!({ENV_KEY: "mmak_abc"})
        );
        assert_eq!(
            claude_add_command(exe, "mmak_abc", &[]),
            "claude mcp add --scope user malakt-mahoz -e MALAKT_MAHOZ_KEY=mmak_abc -- /opt/malakt-mahoz/malakt-mahoz mcp"
        );
        let profile = [
            ("MALAKT_MAHOZ_DATA".to_owned(), "/home/a b/mm".to_owned()),
            ("MALAKT_MAHOZ_PROFILE".to_owned(), "01abc".to_owned()),
        ];
        assert_eq!(
            claude_add_command(exe, "k", &profile),
            "claude mcp add --scope user malakt-mahoz -e MALAKT_MAHOZ_KEY=k -e \"MALAKT_MAHOZ_DATA=/home/a b/mm\" -e MALAKT_MAHOZ_PROFILE=01abc -- /opt/malakt-mahoz/malakt-mahoz mcp"
        );
        assert_eq!(
            with_env(config_json(exe, None, Some("k")), &profile)["mcpServers"][NAME]["env"],
            json!({ENV_KEY: "k", "MALAKT_MAHOZ_DATA": "/home/a b/mm", "MALAKT_MAHOZ_PROFILE": "01abc"})
        );
        assert_eq!(
            with_env(config_json(exe, None, None), &profile[1..])["mcpServers"][NAME]["env"],
            json!({"MALAKT_MAHOZ_PROFILE": "01abc"})
        );
        assert_eq!(
            claude_add_command(Path::new("C:\\Program Files\\malakt-mahoz.exe"), "k", &[]),
            "claude mcp add --scope user malakt-mahoz -e MALAKT_MAHOZ_KEY=k -- \"C:\\Program Files\\malakt-mahoz.exe\" mcp"
        );

        let env = terminal_env(exe, db, Some(&file));
        let get = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        assert_eq!(get(ENV_BIN), Some("/opt/malakt-mahoz/malakt-mahoz"));
        assert_eq!(get(ENV_DB), Some("/data/タスク.sqlite3"));
        assert_eq!(get(ENV_CONFIG), file.to_str());
        assert!(terminal_env(exe, db, None)
            .iter()
            .all(|(k, _)| k != ENV_CONFIG));
    }
}
