use malakt_core::autonomy::{Level, Ruled};
use malakt_core::Store;
use malakt_words::{say, tell};
use serde_json::Value;

use crate::api::{self, Group};
use crate::harm::{self, Harm};
use crate::page_files;
use crate::tools::{
    expand_dir, person_by_id, short, GENERATE_IMAGE, GENERATE_SPEECH, RUN_AGENT, RUN_AGENTS,
    RUN_SHELL, TERMINAL, TRASH_FILES,
};

pub const GH: &str = "gh";
pub const AUTO_RULES: &str = "set_auto_rules";
pub const EXPLAIN: &str = "explain";
pub const PAGE_TOOL: &str = "call_page_tool";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Run {
    pub automatic: bool,
    pub instructed: bool,
    pub caught: bool,
    pub parallel: bool,
    pub read_only: bool,
    pub auto_run: bool,
    pub strict: bool,
    pub confirms: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub name: &'a str,
    pub args: &'a Value,
    pub plugin_reads: Option<bool>,
    pub borrows: bool,
    pub relayed: bool,
    pub always: bool,
    pub ruled: Option<Ruled>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Run,
    Ask,
    Refuse(&'static str),
}

pub fn asks(name: &str, args: &Value) -> bool {
    match name {
        GH => true,
        "export_data" => export_path(args).is_ok_and(|p| p.exists()),
        "set_ai_settings" => args.get("auto_run").and_then(Value::as_bool) == Some(true),
        TERMINAL => matches!(action(args), "open" | "send"),
        PAGE_TOOL => !page_files::paths(args).is_empty() || page_files::clips(args),
        _ => api::tools()
            .iter()
            .any(|t| t.group != Group::Mcp && t.name == name && t.confirm),
    }
}

pub fn removes(name: &str) -> bool {
    name.starts_with("delete_")
        || matches!(
            name,
            "revoke_tickets" | "restore_default_ai_skills" | "forget_for_bot"
        )
}

pub fn reads(name: &str) -> bool {
    name.starts_with("list_") || name.starts_with("get_")
}

pub fn widens(name: &str, args: &Value) -> bool {
    name == AUTO_RULES
        || (name == "set_ai_settings"
            && args.get("auto_run").and_then(Value::as_bool) == Some(true))
}

#[cfg(feature = "desktop")]
fn scratch() -> Option<String> {
    let root = crate::stage::root(&std::env::temp_dir(), "");
    Some(root.to_string_lossy().into_owned())
}

#[cfg(not(feature = "desktop"))]
fn scratch() -> Option<String> {
    None
}

fn harm(name: &str, args: &Value) -> Harm {
    let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
    let home = dirs::home_dir().map(|home| home.to_string_lossy().into_owned());
    let scratch = scratch();
    let places = harm::Places {
        home: home.as_deref(),
        scratch: scratch.as_deref(),
    };
    let command = |line: &str| harm::command(line, places);
    let opened = || {
        let dir = Some(text("dir")).filter(|dir| !dir.is_empty());
        let dir = dir.map(|dir| expand_dir(dir).to_string_lossy().into_owned());
        harm::command_in(dir.as_deref(), text("command"), places)
    };
    let lasting = |yes: bool| if yes { Harm::Lasting } else { Harm::None };
    match name {
        RUN_SHELL => command(text("command")),
        TERMINAL if action(args) == "open" => opened(),
        TERMINAL if action(args) == "send" => command(text("text")),
        GH => {
            let words = args.get("args").and_then(Value::as_array);
            let words = words.into_iter().flatten().filter_map(Value::as_str);
            command(
                &std::iter::once("gh")
                    .chain(words)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        }
        PAGE_TOOL => lasting(harm::page_tool(args)),
        "export_data" => export_path(args).map_or(Harm::None, |path| {
            if harm::system_path(&path.to_string_lossy(), home.as_deref()) {
                Harm::System
            } else {
                lasting(path.exists())
            }
        }),
        "import_data" => Harm::Lasting,
        TRASH_FILES => trash_harm(args, home.as_deref()),
        other => lasting(removes(other)),
    }
}

#[cfg(feature = "desktop")]
fn trash_harm(args: &Value, home: Option<&str>) -> Harm {
    crate::trash::harm(args, home)
}

#[cfg(not(feature = "desktop"))]
fn trash_harm(_: &Value, _: Option<&str>) -> Harm {
    Harm::Lasting
}

#[cfg(feature = "desktop")]
fn bulk(args: &Value) -> bool {
    crate::trash::bulk(args)
}

#[cfg(not(feature = "desktop"))]
fn bulk(_: &Value) -> bool {
    false
}

pub fn loses(name: &str, args: &Value) -> bool {
    harm(name, args) == Harm::Lasting
}

fn runs_commands(call: &Call) -> bool {
    matches!(
        call.name,
        RUN_SHELL | RUN_AGENT | RUN_AGENTS | TERMINAL | GH
    ) && (call.borrows || (asks(call.name, call.args) && call.plugin_reads != Some(true)))
}

pub fn must_ask(run: &Run, call: &Call) -> bool {
    (run.confirms && runs_commands(call))
        || widens(call.name, call.args)
        || call.borrows
        || call.name == TRASH_FILES
        || call
            .ruled
            .is_some_and(|r| r.level == Level::Ask && r.by_command)
}

pub fn judge(run: Run, call: Call) -> Verdict {
    malakt_words::built_in(|| judge_built_in(run, call))
}

fn judge_built_in(run: Run, call: Call) -> Verdict {
    let Call { name, args, .. } = call;
    let nobody = run.automatic || run.instructed;
    let harm = harm(name, args);
    if harm == Harm::System {
        return Verdict::Refuse(say!(
            "OS のファイルと、ドライブやホーム全体は、削除も上書きもできません"
        ));
    }
    if run.read_only && !reads(name) && call.plugin_reads != Some(true) {
        return Verdict::Refuse(say!(
            "毎日の声かけでは、読むだけのツールしか使えません。変えたほうがよいことは、ユーザーへの提案として書いてください"
        ));
    }
    if run.automatic && !run.instructed && api::tool(Group::App, name).is_some() {
        return Verdict::Refuse(say!(
            "アプリが自動で始めた実行からは、画面と設定は変えられません"
        ));
    }
    if matches!(name, GENERATE_IMAGE | GENERATE_SPEECH) && nobody {
        return Verdict::Refuse(say!(
            "画像と音声の生成は料金がかかるので、ユーザーが始めた会話でだけ使えます"
        ));
    }
    if call.borrows && (nobody || call.relayed) {
        return Verdict::Refuse(say!(
            "ユーザーが開いたターミナルは、ユーザーが見ている会話からだけ使えます。open で自分のターミナルを開いてください"
        ));
    }
    if widens(name, args) {
        return if nobody {
            Verdict::Refuse(say!(
                "確認できる人がいない実行では、自動で行う範囲を広げられません"
            ))
        } else {
            Verdict::Ask
        };
    }
    let confirmed = asks(name, args) && call.plugin_reads != Some(true);
    let gated = confirmed || call.borrows || (run.strict && removes(name));
    let ruled = call
        .ruled
        .filter(|_| confirmed || removes(name))
        .filter(|r| r.level == Level::Deny || !run.auto_run);
    let denied = matches!(
        ruled,
        Some(Ruled {
            level: Level::Deny,
            ..
        })
    );
    let lasting = harm == Harm::Lasting;
    let works = matches!(name, RUN_SHELL | RUN_AGENT | RUN_AGENTS | TERMINAL | GH) && !call.borrows;
    if name == TRASH_FILES && lasting {
        let bulk = bulk(args);
        if nobody && (bulk || run.strict || !run.instructed) {
            return Verdict::Refuse(unwatched(&run, name));
        }
        return match bulk {
            true => Verdict::Ask,
            false => Verdict::Run,
        };
    }
    if removes(name) && !nobody && !call.borrows && call.ruled.is_none() {
        return Verdict::Run;
    }
    if run.confirms && !nobody && !denied && runs_commands(&call) {
        return Verdict::Ask;
    }
    match ruled {
        Some(Ruled {
            level: Level::Deny, ..
        }) => return Verdict::Refuse(say!("設定で断っている操作です")),
        Some(Ruled {
            level: Level::Auto, ..
        }) if !nobody && !call.borrows => return Verdict::Run,
        Some(Ruled {
            level: Level::Ask,
            by_command,
        }) => {
            if nobody {
                return Verdict::Refuse(say!(
                    "設定で確認する操作は、確認できる人がいない実行ではできません"
                ));
            }
            return if call.always && !by_command && !call.borrows {
                Verdict::Run
            } else {
                Verdict::Ask
            };
        }
        _ => {}
    }
    if !gated {
        return Verdict::Run;
    }
    if works && (run.instructed || (run.parallel && !run.strict)) {
        return Verdict::Run;
    }
    if nobody {
        return Verdict::Refuse(unwatched(&run, name));
    }
    if !call.borrows && (run.auto_run || call.always) {
        return Verdict::Run;
    }
    Verdict::Ask
}

fn unwatched(run: &Run, name: &str) -> &'static str {
    if name == PAGE_TOOL {
        say!("確認できる人がいない実行では、ページの削除や、ファイルとクリップボードの送信はできません")
    } else if run.instructed {
        say!("定期実行とルーティンからは、削除と取り込みはできません")
    } else if run.caught {
        say!("外部通知からの実行では、削除とコマンドの実行はできません")
    } else {
        say!("定期チェックからは、タスクの削除とコマンドの実行はできません")
    }
}

fn action(args: &Value) -> &str {
    args.get("action").and_then(Value::as_str).unwrap_or("")
}

pub fn question(store: &Store, name: &str, args: &Value, shell: &str) -> String {
    malakt_words::built_in(|| question_built_in(store, name, args, shell))
}

fn question_built_in(store: &Store, name: &str, args: &Value, shell: &str) -> String {
    match name {
        "delete_task" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            match store.task(id) {
                Ok(task) => say!(
                    "タスク「{title}」を削除します。元に戻せません。",
                    title = task.title
                ),
                Err(_) => say!("タスク（ID: {id}）を削除します。元に戻せません。", id),
            }
        }
        "delete_workspace" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            match store.workspace(id) {
                Ok(w) => say!(
                    "ワークスペース「{name}」を、サブワークスペースとタスクごと削除します。元に戻せません。",
                    name = w.name
                ),
                Err(_) => say!(
                    "ワークスペース（ID: {id}）を削除します。元に戻せません。",
                    id
                ),
            }
        }
        "delete_person" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            match person_by_id(store, id) {
                Ok(p) => say!(
                    "担当者「{name}」を削除します。元に戻せません。",
                    name = p.name
                ),
                Err(_) => say!("担当者（ID: {id}）を削除します。元に戻せません。", id),
            }
        }
        "delete_comment" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            match store.comment(id) {
                Ok(c) => say!(
                    "コメント「{text}」を削除します。元に戻せません。",
                    text = short(&c.body, 40)
                ),
                Err(_) => say!("コメント（ID: {id}）を削除します。元に戻せません。", id),
            }
        }
        "delete_attachment" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            match store.attachment(id) {
                Ok(a) => say!(
                    "添付「{name}」を削除します。元に戻せません。",
                    name = a.name
                ),
                Err(_) => say!("添付（ID: {id}）を削除します。元に戻せません。", id),
            }
        }
        "revoke_tickets" => {
            let id = args
                .get("task_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match store.task(id) {
                Ok(t) => say!(
                    "タスク「{title}」の、使われていない完了チケットをすべて取り消します。元に戻せません。",
                    title = t.title
                ),
                Err(_) => say!(
                    "タスク（ID: {id}）の完了チケットを取り消します。元に戻せません。",
                    id
                ),
            }
        }
        RUN_SHELL => {
            let command = args
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let asked = say!(
                "次のコマンドを {shell} で実行します。\n{command}",
                shell,
                command
            );
            explained(args, &asked)
        }
        #[cfg(feature = "desktop")]
        RUN_AGENT => {
            let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
            let name =
                crate::agent::Cli::from_key(text("agent")).map_or(text("agent"), |c| c.label());
            let mut lines = say!("{name} に {shell} で次の作業を頼みます。", shell, name);
            for (label, value) in [
                (say!("フォルダー"), text("dir")),
                (say!("オプション"), text("options")),
            ] {
                if !value.trim().is_empty() {
                    lines.push_str(&format!("\n{label}: {}", value.trim()));
                }
            }
            if !text("session_id").is_empty() {
                lines.push_str(say!("\n前の会話の続きです。"));
            }
            format!("{lines}\n{}", text("prompt"))
        }
        #[cfg(feature = "desktop")]
        RUN_AGENTS => match crate::agent::jobs(args) {
            Ok(jobs) => {
                let mut lines = say!(
                    "{n} 件の作業を、エージェントに {shell} で並列に頼みます。",
                    n = jobs.len(),
                    shell
                );
                for job in &jobs {
                    lines.push_str(&say!(
                        "\n・{title}（{cli}）",
                        title = job.title,
                        cli = job.cli.label()
                    ));
                }
                let new = jobs.iter().filter(|j| j.task_id.is_none()).count();
                if new > 0 {
                    lines.push_str(&say!("\nタスクを {new} 件作ります。", new));
                }
                lines.push_str(say!("\n結果は、それぞれのタスクのコメントに書きます。"));
                lines
            }
            Err(_) => say!("いくつかの作業を、エージェントに並列で頼みます。").to_owned(),
        },
        other => {
            let asked = app_question(other, args);
            match target(store, other, args) {
                Some(target) => format!("{asked}\n{target}"),
                None => asked,
            }
        }
    }
}

fn target(store: &Store, name: &str, args: &Value) -> Option<String> {
    let arg = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
    let id = arg("id");
    match name {
        "delete_ai_bot" => store.ai_bot(id).map(|bot| bot.name).ok(),
        "delete_ai_skill" => store.ai_skill(id).map(|skill| skill.name).ok(),
        "delete_artifact" => store.artifact(id).map(|artifact| artifact.title).ok(),
        "delete_schedule" => store.schedule(id).map(|schedule| schedule.title).ok(),
        "delete_schedule_attachment" => store.schedule_file(id).map(|file| file.name).ok(),
        "delete_routine" => store.routine(id).map(|routine| routine.name).ok(),
        "delete_catch_rule" => store.catch_rule(id).map(|rule| rule.name).ok(),
        "forget_for_bot" => {
            let bot = store.ai_bot(arg("bot_id")).ok()?;
            Some(format!("{}: {}", bot.name, arg("fact")))
        }
        _ => None,
    }
}

pub fn app_question(name: &str, args: &Value) -> String {
    malakt_words::built_in(|| app_question_built_in(name, args))
}

#[cfg(feature = "files")]
fn converting(args: &Value) -> Vec<String> {
    let found = page_files::conversions(&args["input"]).into_iter();
    let mut tools: Vec<String> = found.map(|(tool, _)| tool).collect();
    tools.dedup();
    tools
}

#[cfg(not(feature = "files"))]
fn converting(_: &Value) -> Vec<String> {
    Vec::new()
}

fn app_question_built_in(name: &str, args: &Value) -> String {
    let arg = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
    match name {
        PAGE_TOOL if page_files::paths(args).is_empty() && !page_files::clips(args) => say!(
            "ページのツール {name} を呼びます。消した内容は元に戻せないことがあります。\n{input}",
            name = arg("name"),
            input = args["input"]
        ),
        PAGE_TOOL => {
            let mut sent = page_files::paths(args);
            if page_files::clips(args) {
                sent.push(say!("PC のクリップボード").into());
            }
            let tools = converting(args);
            if !tools.is_empty() {
                sent.push(say!(
                    "プラグインのツールで変換して送ります: {tools}",
                    tools = tools.join(say!("・"; "list"))
                ));
            }
            say!(
                "ページのツール {name} に、次の中身を送ります。\n{paths}",
                name = arg("name"),
                paths = sent.join("\n")
            )
        }
        "delete_theme" => say!(
            "テーマ「{name}」を削除します。元に戻せません。",
            name = arg("name")
        ),
        #[cfg(feature = "desktop")]
        TRASH_FILES => crate::trash::question(args),
        "import_data" => say!(
            "{path} を取り込みます。ID が同じタスクなどは、ファイルの中身で上書きされます。",
            path = arg("path")
        ),
        "export_data" => say!(
            "{path} を上書きします。",
            path = export_path(args).map_or_else(|e| e, |p| p.display().to_string())
        ),
        AUTO_RULES => explained(args, &malakt_core::autonomy::question(args)),
        "set_ai_settings" => {
            say!("オート実行をオンにします。オンの間、コマンドの実行を確認なしで行います。").into()
        }
        other if removes(other) => {
            let about = api::tools().iter().find(|t| t.name == other);
            let about = about.and_then(|t| t.description.split('。').next());
            say!("{what}。", what = tell(about.unwrap_or(other)))
        }
        other => say!("{other} を実行します。", other),
    }
}

pub fn terminal_question(
    args: &Value,
    typed: &str,
    lent: Option<&str>,
    named: Option<&str>,
) -> String {
    malakt_words::built_in(|| {
        let asked = terminal_question_built_in(args, typed, lent, named);
        match types(args) {
            true => explained(args, &asked),
            false => asked,
        }
    })
}

pub fn explained(args: &Value, asked: &str) -> String {
    match explanation(args) {
        given if given.is_empty() => asked.to_owned(),
        given => format!("{given}\n\n{asked}"),
    }
}

fn explanation(args: &Value) -> String {
    let given = args
        .get(EXPLAIN)
        .and_then(Value::as_str)
        .unwrap_or_default();
    given.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn types(args: &Value) -> bool {
    let command = args.get("command").and_then(Value::as_str);
    match action(args) {
        "open" => command.is_some_and(|command| !command.is_empty()),
        "send" => true,
        _ => false,
    }
}

pub fn unexplained(name: &str, args: &Value) -> bool {
    let shows_a_command = match name {
        RUN_SHELL | GH => true,
        TERMINAL => types(args),
        AUTO_RULES => args
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(|command| !command.is_empty()),
        _ => false,
    };
    shows_a_command && explanation(args).is_empty()
}

pub fn explain_first() -> String {
    format!(
        "Not run. Call it again with `explain`: 1-2 plain sentences in language {} saying what it does and changes.",
        malakt_words::shown().code()
    )
}

fn terminal_question_built_in(
    args: &Value,
    typed: &str,
    lent: Option<&str>,
    named: Option<&str>,
) -> String {
    let lend = lent.map(|label| {
        say!("ユーザーが開いたターミナル「{label}」を bot に渡します。bot はこのターミナルを読み、入力し、閉じられます。", label)
    });
    let command = args.get("command").and_then(Value::as_str);
    let does = match action(args) {
        "open" => Some(match command.filter(|c| !c.is_empty()) {
            Some(command) => say!("ターミナルを開いて実行します: {command}", command),
            None => say!("ターミナルを開きます。").to_owned(),
        }),
        "send" => Some(match named {
            Some(name) => say!("ターミナル {name} に入力します: {typed}", name, typed),
            None => say!("ターミナルに入力します: {typed}", typed),
        }),
        _ => None,
    };
    lend.into_iter().chain(does).collect::<Vec<_>>().join("\n")
}

pub fn export_path(args: &Value) -> Result<std::path::PathBuf, String> {
    match args.get("path").and_then(Value::as_str).map(str::trim) {
        Some(path) if !path.is_empty() => {
            let path = expand_dir(path);
            if path.is_dir() {
                Ok(path.join(default_export_name()))
            } else {
                Ok(path)
            }
        }
        _ => Ok(crate::tools::save_dir()
            .ok_or(say!("書き出す場所が決まりません。path を渡してください"))?
            .join(default_export_name())),
    }
}

fn default_export_name() -> String {
    format!("malakt-mahoz-{}.zip", malakt_core::view::today())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call<'a>(name: &'a str, args: &'a Value) -> Call<'a> {
        Call {
            name,
            args,
            plugin_reads: None,
            borrows: false,
            relayed: false,
            always: false,
            ruled: None,
        }
    }

    #[test]
    fn a_page_tool_asks_only_when_it_sends_a_file() {
        let plain = json!({"name": "q7xk2mvp", "input": {"k3vb8wza": "/y9fz3wqd"}});
        let file = json!({"name": "q7xk2mvp", "input": {"k3vb8wza": {"$file": "/y9fz3wqd", "as": "base64"}}});
        assert_eq!(judge(Run::default(), call(PAGE_TOOL, &plain)), Verdict::Run);
        assert_eq!(judge(Run::default(), call(PAGE_TOOL, &file)), Verdict::Ask);
        let auto = Run {
            auto_run: true,
            ..Run::default()
        };
        assert_eq!(judge(auto, call(PAGE_TOOL, &file)), Verdict::Run);
        let nobody = Run {
            instructed: true,
            auto_run: true,
            ..Run::default()
        };
        assert!(refused(judge(nobody, call(PAGE_TOOL, &file))).contains("ファイル"));
        assert!(app_question(PAGE_TOOL, &file).contains("/y9fz3wqd"));
        let clip =
            json!({"name": "q7xk2mvp", "input": {"k3vb8wza": {"$clipboard": true, "as": "text"}}});
        assert_eq!(judge(Run::default(), call(PAGE_TOOL, &clip)), Verdict::Ask);
        assert!(matches!(
            judge(nobody, call(PAGE_TOOL, &clip)),
            Verdict::Refuse(_)
        ));
    }

    fn refused(verdict: Verdict) -> &'static str {
        match verdict {
            Verdict::Refuse(why) => why,
            other => panic!("{other:?}"),
        }
    }

    const PC_ASKS: [&str; 5] = [
        "run_shell",
        "run_agent",
        "run_agents",
        "import_data",
        "set_auto_rules",
    ];

    #[test]
    fn the_operations_that_ask_on_the_pc_still_ask() {
        let args = json!({});
        let mut asking: Vec<_> = api::tools()
            .iter()
            .filter(|t| t.group != Group::Mcp)
            .map(|t| t.name)
            .filter(|name| judge(Run::default(), call(name, &args)) == Verdict::Ask)
            .collect();
        asking.sort_unstable();
        let mut expected = PC_ASKS.to_vec();
        expected.sort_unstable();
        assert_eq!(asking, expected);
        for action in ["open", "send"] {
            let args = json!({"action": action});
            assert_eq!(judge(Run::default(), call(TERMINAL, &args)), Verdict::Ask);
        }
        for action in ["read", "list", "close"] {
            assert!(!asks(TERMINAL, &json!({"action": action})), "{action}");
        }
        assert!(asks("set_ai_settings", &json!({"auto_run": true})));
        assert!(!asks("set_ai_settings", &json!({"auto_run": false})));
    }

    #[test]
    fn the_phone_asks_for_commands_and_not_for_removals() {
        let phone = Run {
            strict: true,
            ..Run::default()
        };
        let args = json!({});
        let removing = [
            "delete_task",
            "delete_workspace",
            "delete_person",
            "delete_comment",
            "delete_attachment",
            "delete_artifact",
            "delete_ai_bot",
            "delete_ai_skill",
            "delete_schedule",
            "delete_schedule_attachment",
            "delete_routine",
            "delete_catch_rule",
            "delete_theme",
            "revoke_tickets",
            "restore_default_ai_skills",
            "forget_for_bot",
        ];
        for name in removing {
            assert_eq!(judge(phone, call(name, &args)), Verdict::Run, "{name}");
        }
        for name in [RUN_SHELL, GH] {
            assert_eq!(judge(phone, call(name, &args)), Verdict::Ask, "{name}");
        }
        for name in ["create_task", "update_task", "add_comment"] {
            assert_eq!(judge(phone, call(name, &args)), Verdict::Run, "{name}");
        }
        let on = json!({"auto_run": true});
        assert_eq!(judge(phone, call("set_ai_settings", &on)), Verdict::Ask);
    }

    #[test]
    fn a_routine_runs_commands_without_asking_on_the_phone_as_on_the_pc() {
        let args = json!({"action": "open"});
        for strict in [false, true] {
            for automatic in [false, true] {
                let routine = Run {
                    automatic,
                    instructed: true,
                    strict,
                    ..Run::default()
                };
                for name in [RUN_SHELL, TERMINAL, GH] {
                    assert_eq!(judge(routine, call(name, &args)), Verdict::Run, "{name}");
                }
                let removed = judge(routine, call("delete_task", &args));
                assert!(refused(removed).contains("ルーティン"));
            }
        }
    }

    #[test]
    fn auto_run_and_an_allowed_tool_go_without_asking_but_a_borrowed_terminal_asks() {
        let auto = Run {
            auto_run: true,
            ..Run::default()
        };
        let args = json!({"action": "send", "id": 7});
        assert_eq!(judge(auto, call("update_task", &args)), Verdict::Run);
        let mut one = call(TERMINAL, &args);
        one.always = true;
        assert_eq!(judge(Run::default(), one), Verdict::Run);
        assert!(!must_ask(&Run::default(), &one));
        one.borrows = true;
        assert_eq!(judge(auto, one), Verdict::Ask);
        assert!(must_ask(&Run::default(), &one));
        one.relayed = true;
        assert!(refused(judge(auto, one)).contains("ユーザーが開いたターミナル"));
        let read = json!({"action": "read", "id": 7});
        let mut one = call(TERMINAL, &read);
        one.borrows = true;
        assert_eq!(judge(Run::default(), one), Verdict::Ask);
    }

    #[test]
    fn a_rule_does_not_remove_in_a_borrowed_terminal_or_a_confirmed_run() {
        let ruled = Some(Ruled {
            level: Level::Auto,
            by_command: true,
        });
        let send = json!({"action": "send", "text": "rm k3vb8wza"});
        let mut borrowed = call(TERMINAL, &send);
        borrowed.ruled = ruled;
        assert_eq!(judge(Run::default(), borrowed), Verdict::Run);
        borrowed.borrows = true;
        assert_eq!(judge(Run::default(), borrowed), Verdict::Ask);
        let rm = json!({"command": "rm k3vb8wza"});
        let mut command = call(RUN_SHELL, &rm);
        command.ruled = ruled;
        let hooked = Run {
            confirms: true,
            ..Run::default()
        };
        assert_eq!(judge(Run::default(), command), Verdict::Run);
        assert_eq!(judge(hooked, command), Verdict::Ask);
    }

    #[test]
    fn a_run_nobody_watches_is_refused_what_it_cannot_ask() {
        let args = json!({});
        let auto = Run {
            automatic: true,
            auto_run: true,
            ..Run::default()
        };
        assert!(refused(judge(auto, call("delete_task", &args))).contains("定期チェック"));
        assert!(refused(judge(auto, call(RUN_SHELL, &args))).contains("定期チェック"));
        assert!(refused(judge(auto, call("set_appearance", &args))).contains("画面と設定"));
        assert_eq!(judge(auto, call("update_task", &args)), Verdict::Run);
        let caught = Run {
            caught: true,
            ..auto
        };
        assert!(refused(judge(caught, call(RUN_SHELL, &args))).contains("外部通知"));
        let routine = Run {
            instructed: true,
            ..Run::default()
        };
        assert_eq!(judge(routine, call(RUN_SHELL, &args)), Verdict::Run);
        assert_eq!(judge(routine, call("set_appearance", &args)), Verdict::Run);
        assert!(refused(judge(routine, call("delete_task", &args))).contains("ルーティン"));
    }

    #[test]
    fn a_routine_removes_its_own_temporary_files() {
        let folder = crate::stage::scratch().join("k3vb8wza");
        let args = json!({"command": format!("rm -rf '{}'", folder.display())});
        let routine = Run {
            instructed: true,
            ..Run::default()
        };
        assert_eq!(judge(routine, call(RUN_SHELL, &args)), Verdict::Run);
    }

    #[test]
    fn images_and_speech_are_made_only_in_runs_the_user_started() {
        let args = json!({"prompt": "吾輩は猫である。"});
        assert_eq!(
            judge(Run::default(), call(GENERATE_IMAGE, &args)),
            Verdict::Run
        );
        for run in [
            Run {
                automatic: true,
                ..Run::default()
            },
            Run {
                instructed: true,
                ..Run::default()
            },
        ] {
            for name in [GENERATE_IMAGE, GENERATE_SPEECH] {
                assert!(refused(judge(run, call(name, &args))).contains("料金"));
            }
        }
    }

    #[test]
    fn only_a_bulk_delete_far_beyond_the_expected_number_asks() {
        let dir = std::env::temp_dir().join(format!("q7xk2mvp-{}", malakt_core::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in 0..10 {
            std::fs::write(dir.join(n.to_string()), "k3v").unwrap();
        }
        let path = dir.to_string_lossy();
        let expected = json!({"paths": [path], "expected": 10});
        let surprising = json!({"paths": [path], "expected": 1});
        for auto_run in [false, true] {
            let run = Run {
                auto_run,
                ..Run::default()
            };
            assert_eq!(judge(run, call(TRASH_FILES, &expected)), Verdict::Run);
            assert_eq!(judge(run, call(TRASH_FILES, &surprising)), Verdict::Ask);
        }
        let routine = Run {
            instructed: true,
            ..Run::default()
        };
        assert_eq!(judge(routine, call(TRASH_FILES, &expected)), Verdict::Run);
        assert!(refused(judge(routine, call(TRASH_FILES, &surprising))).contains("ルーティン"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_removal_asks_neither_with_auto_run_on_nor_off() {
        let item = json!({"id": "k3vb8wza"});
        let rm = json!({"command": "rm k3vb8wza"});
        for auto_run in [false, true] {
            let run = Run {
                auto_run,
                ..Run::default()
            };
            for tool in api::tools().iter().filter(|tool| removes(tool.name)) {
                assert_eq!(
                    judge(run, call(tool.name, &item)),
                    Verdict::Run,
                    "{}",
                    tool.name
                );
            }
            let command = if auto_run { Verdict::Run } else { Verdict::Ask };
            assert_eq!(judge(run, call(RUN_SHELL, &rm)), command);
            assert!(!must_ask(&run, &call(RUN_SHELL, &rm)));
        }
    }

    #[test]
    fn parallel_work_runs_commands_and_removes_without_asking() {
        let args = json!({});
        let parallel = Run {
            parallel: true,
            ..Run::default()
        };
        assert_eq!(judge(parallel, call(RUN_AGENT, &args)), Verdict::Run);
        assert_eq!(judge(parallel, call("delete_task", &args)), Verdict::Run);
    }

    #[test]
    fn a_rule_of_the_user_comes_before_the_standard() {
        let args = json!({});
        let ruled = |level, by_command, name| {
            let mut one = call(name, &args);
            one.ruled = Some(Ruled { level, by_command });
            one
        };
        let plain = Run::default();
        let auto = Run {
            auto_run: true,
            ..plain
        };
        let parallel = Run {
            parallel: true,
            ..plain
        };
        let routine = Run {
            instructed: true,
            ..plain
        };
        let run_auto = ruled(Level::Auto, false, RUN_SHELL);
        assert_eq!(judge(plain, run_auto), Verdict::Run);
        let gone = ruled(Level::Auto, false, "delete_task");
        assert_eq!(judge(plain, gone), Verdict::Run);
        assert!(refused(judge(routine, gone)).contains("ルーティン"));
        let ask = ruled(Level::Ask, false, RUN_SHELL);
        assert_eq!(judge(plain, ask), Verdict::Ask);
        assert_eq!(judge(parallel, ask), Verdict::Ask);
        assert_eq!(judge(auto, ask), Verdict::Run);
        let gone_all = json!({"command": "rm -rf /etc"});
        assert!(matches!(
            judge(auto, call(RUN_SHELL, &gone_all)),
            Verdict::Refuse(_)
        ));
        assert!(refused(judge(routine, ask)).contains("確認する操作"));
        let mut allowed = ask;
        allowed.always = true;
        assert_eq!(judge(plain, allowed), Verdict::Run);
        let mut command = ruled(Level::Ask, true, RUN_SHELL);
        command.always = true;
        assert_eq!(judge(plain, command), Verdict::Ask);
        assert!(must_ask(&Run::default(), &command) && !must_ask(&Run::default(), &allowed));
        let deny = ruled(Level::Deny, false, RUN_SHELL);
        for run in [plain, auto, parallel, routine] {
            assert!(refused(judge(run, deny)).contains("断っている"));
        }
        let artifact = ruled(Level::Ask, false, "delete_artifact");
        assert_eq!(judge(plain, artifact), Verdict::Ask);
        let made = ruled(Level::Deny, false, "create_task");
        assert_eq!(judge(plain, made), Verdict::Run);
    }

    #[test]
    fn only_the_user_at_the_card_turns_auto_run_on() {
        let on = json!({"auto_run": true});
        let mut one = call("set_ai_settings", &on);
        one.always = true;
        one.ruled = Some(Ruled {
            level: Level::Auto,
            by_command: false,
        });
        for strict in [false, true] {
            let run = Run {
                auto_run: true,
                parallel: true,
                strict,
                ..Run::default()
            };
            assert_eq!(judge(run, one), Verdict::Ask);
            for run in [
                Run {
                    instructed: true,
                    ..run
                },
                Run {
                    automatic: true,
                    instructed: true,
                    ..run
                },
            ] {
                assert!(refused(judge(run, one)).contains("広げられません"));
            }
        }
        assert!(must_ask(&Run::default(), &one));
        let rule = json!({"command": "q7x", "level": "deny"});
        let rule = call(AUTO_RULES, &rule);
        let auto = Run {
            auto_run: true,
            ..Run::default()
        };
        assert_eq!(judge(auto, rule), Verdict::Ask);
    }

    #[test]
    fn the_daily_check_in_only_reads() {
        let args = json!({});
        let daily = Run {
            read_only: true,
            ..Run::default()
        };
        assert_eq!(judge(daily, call("list_tasks", &args)), Verdict::Run);
        assert!(refused(judge(daily, call("create_task", &args))).contains("声かけ"));
        let mut plugin = call("q7xk2mvp", &args);
        assert!(refused(judge(daily, plugin)).contains("声かけ"));
        plugin.plugin_reads = Some(true);
        assert_eq!(judge(daily, plugin), Verdict::Run);
    }

    #[test]
    fn the_question_names_what_is_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let w = store.create_workspace(None, "q7xk2mvp").unwrap();
        let args = json!({"id": w.id, "name": "y9fz3wqd", "command": "k27bz", "explain": "h4n8wz"});
        let text = |name: &str| question(&store, name, &args, "p9w6");
        assert!(text("delete_workspace").contains("「q7xk2mvp」"));
        assert!(text("delete_theme").contains("「y9fz3wqd」"));
        let asked = text(RUN_SHELL);
        assert!(
            asked.starts_with("h4n8wz") && asked.ends_with("k27bz"),
            "{asked}"
        );
        assert!(
            text("delete_ai_bot").contains("削除"),
            "{}",
            text("delete_ai_bot")
        );
        let args = json!({"action": "open", "command": "k27bz"});
        assert_eq!(
            terminal_question(&args, "", None, None),
            "ターミナルを開いて実行します: k27bz"
        );
        let args = json!({"action": "send"});
        let lent = terminal_question(&args, "y9fz3wqd", Some("q7xk2mvp"), None);
        assert!(lent.contains("「q7xk2mvp」") && lent.ends_with("入力します: y9fz3wqd"));
    }

    #[test]
    fn a_removal_named_only_by_id_shows_what_it_removes() {
        let mut store = Store::open_in_memory().unwrap();
        let bot = store.create_ai_bot("q7xk2mvp", "").unwrap().id;
        let skill = store.create_ai_skill(None, "y9fz3wqd", "k27bz").unwrap().id;
        let text = |name: &str, args: Value| question(&store, name, &args, "p9w6");
        assert!(text("delete_ai_bot", json!({ "id": bot })).ends_with("\nq7xk2mvp"));
        assert!(text("delete_ai_skill", json!({ "id": skill })).ends_with("\ny9fz3wqd"));
        let forgotten = json!({"bot_id": bot, "fact": "h4n8wz"});
        assert!(text("forget_for_bot", forgotten).ends_with("\nq7xk2mvp: h4n8wz"));
    }

    #[test]
    fn a_confirmation_is_told_in_the_language_of_the_screen() {
        let args = json!({"name": "q7xk2mvp"});
        let ask = |name| app_question(name, &args);
        assert_eq!(ask("delete_ai_bot"), "AI bot を削除する。");
        malakt_words::within(malakt_words::Lang::En, || {
            assert_eq!(ask("delete_ai_bot"), "Delete an AI bot.");
            assert_eq!(
                ask("delete_theme"),
                "Delete the theme \"q7xk2mvp\"? This can't be undone."
            );
            for tool in api::tools().iter().filter(|tool| removes(tool.name)) {
                assert!(ask(tool.name).is_ascii(), "{}", tool.name);
            }
        });
    }

    #[test]
    fn a_run_that_confirms_asks_every_command_unless_the_setting_refuses_it() {
        let args = serde_json::json!({"command": "q7xk2mvp"});
        let run = Run {
            confirms: true,
            auto_run: true,
            parallel: true,
            ..Run::default()
        };
        let auto = Ruled {
            level: Level::Auto,
            by_command: true,
        };
        for name in [RUN_SHELL, RUN_AGENT, RUN_AGENTS] {
            let one = Call {
                always: true,
                ruled: Some(auto),
                ..call(name, &args)
            };
            assert_eq!(judge(run, one), Verdict::Ask, "{name}");
            assert!(must_ask(&run, &one), "{name}");
        }
        let denied = Call {
            ruled: Some(Ruled {
                level: Level::Deny,
                by_command: true,
            }),
            ..call(RUN_SHELL, &args)
        };
        assert!(matches!(judge(run, denied), Verdict::Refuse(_)));
        assert_eq!(judge(run, call("list_tasks", &args)), Verdict::Run);
    }
}
