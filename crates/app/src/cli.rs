use malakt_words::{mark, say, tell};
use std::io::{BufRead, Write};

use malakt_core::Store;

use crate::lineage::Launched;

pub const USAGE: &str = mark!(
    "\
使い方:
  malakt-mahoz                                   アプリを開く
  malakt-mahoz mcp                               MCP サーバーとして動く（Claude Code などから使う）
  malakt-mahoz mcp config                        Claude Code に渡す MCP の設定（JSON）を出す
  malakt-mahoz workspaces                        ワークスペースの一覧
  malakt-mahoz people                            担当者の一覧
  malakt-mahoz tasks [--workspace <ID>] [--query <文字>] [--all]
                                                 タスクの一覧（--all で完了・中止も含める）
  malakt-mahoz task <ID>                         タスク 1 件と、コメント、サブタスク
  malakt-mahoz call <ツール> [<引数の JSON>]        MCP と同じツールを 1 回呼ぶ
  malakt-mahoz api                               ツールの一覧（JSON）を出す
  malakt-mahoz language <コード> <名前> <フォルダー>  表示言語のプラグインを作る
  malakt-mahoz api tsp <フォルダー>                API の定義（TypeSpec）を書き出す
  malakt-mahoz redeem <チケット> --message <本文>   完了チケットを引き換えて、完了報告を書く
  malakt-mahoz redeem <チケット> --message-file <ファイル>
  malakt-mahoz ticket <チケット>                   完了チケットのタスクを読む（引き換えない）
  malakt-mahoz --version
  malakt-mahoz --profile <ID> [コマンド]           プロファイルを選んで開く・コマンドを動かす

チケットは、環境変数 MALAKT_MAHOZ_TICKET でも渡せます。
データベースの場所は、環境変数 MALAKT_MAHOZ_DB で変えられます。
アクセスキーは、環境変数 MALAKT_MAHOZ_KEY で渡します（アプリの設定の「アクセスキー」で発行）。
終了コードは、成功が 0、失敗が 1、使い方の誤りが 2、ロックやアクセスキーで使えないときが 3 です。
ロックが有効なときは、アプリでロックを解除している間だけタスクを読み書きできます
（ロック中も使えるアクセスキーを除く）。
"
);

pub fn is_command(args: &[String]) -> bool {
    !args.is_empty()
}

pub fn run(
    args: &[String],
    key: Option<String>,
    open: impl FnOnce() -> malakt_core::Result<Store>,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let launched = crate::lineage::launched();
    run_by(args, key, launched, open, input, out, err)
}

pub fn run_by(
    args: &[String],
    key: Option<String>,
    launched: Launched,
    open: impl FnOnce() -> malakt_core::Result<Store>,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    match execute(args, key, launched, open, input, out) {
        Ok(()) => 0,
        Err(Failure::Usage(message)) => {
            let _ = writeln!(err, "{message}\n\n{}", tell(USAGE));
            2
        }
        Err(Failure::Failed(message)) => {
            let _ = writeln!(err, "{message}");
            1
        }
        Err(Failure::Denied(message)) => {
            let _ = writeln!(err, "{message}");
            3
        }
    }
}

enum Failure {
    Usage(String),
    Failed(String),
    Denied(String),
}

impl From<malakt_core::Error> for Failure {
    fn from(error: malakt_core::Error) -> Self {
        Failure::Failed(error.to_string())
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Failure::Failed(error.to_string())
    }
}

fn execute(
    args: &[String],
    key: Option<String>,
    launched: Launched,
    open: impl FnOnce() -> malakt_core::Result<Store>,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> Result<(), Failure> {
    let usage = |message: &str| Failure::Usage(message.to_owned());
    let (command, rest) = args
        .split_first()
        .ok_or_else(|| usage(say!("コマンドがありません")))?;
    match command.as_str() {
        "--help" | "-h" | "help" => {
            write!(out, "{}", tell(USAGE))?;
            Ok(())
        }
        "--version" | "-V" => {
            writeln!(out, "malakt-mahoz {}", env!("CARGO_PKG_VERSION"))?;
            Ok(())
        }
        "mcp" => match rest {
            [] => Ok(crate::mcp::Server::new(open)
                .with_key(key)
                .with_bot(launched.bot)
                .with_mind(launched.mind)
                .serve(input, out)?),
            [sub] if sub == "config" => {
                let exe = std::env::current_exe()?;
                let db = std::env::var_os(crate::mcp::ENV_DB).map(std::path::PathBuf::from);
                let config = crate::mcp::profile_config_json(&exe, db.as_deref(), key.as_deref());
                let text = serde_json::to_string_pretty(&config)
                    .map_err(|e| Failure::Failed(e.to_string()))?;
                writeln!(out, "{text}")?;
                Ok(())
            }
            [other, ..] => Err(Failure::Usage(say!("知らない指定です: {other}", other))),
        },
        "api" => match rest {
            [] => {
                write!(out, "{}", malakt_ai::api::SOURCE)?;
                Ok(())
            }
            [sub, dir] if sub == "tsp" => write_api_files(std::path::Path::new(dir), out),
            [sub] if sub == "tsp" => Err(usage(say!("書き出すフォルダーを指定してください"))),
            [other, ..] => Err(Failure::Usage(say!("知らない指定です: {other}", other))),
        },
        "language" => match rest {
            [code, name, dir] => {
                let files =
                    malakt_plugins::languages::started(code, name).map_err(Failure::Usage)?;
                let dir = std::path::Path::new(dir).join(format!("language-{code}"));
                if let Some(parent) = dir.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::create_dir(&dir)?;
                for (file, text) in files {
                    std::fs::write(dir.join(file), text)?;
                }
                writeln!(out, "{}", dir.display())?;
                Ok(())
            }
            _ => Err(Failure::Usage(
                say!("言語のコード、名前、フォルダーを指定してください").into(),
            )),
        },
        "workspaces" | "people" | "tasks" | "task" | "call" => {
            let (tool, tool_args) = tool_call(command, rest)?;
            let mut store = open()?;
            let actor =
                crate::mcp::by_bot(&store, malakt_core::Actor::Command, launched.bot.as_deref());
            store.set_actor(actor);
            let text = crate::mcp::call_tool_checked(
                &mut store,
                unix_now(),
                key.as_deref(),
                &tool,
                &tool_args,
            )
            .map_err(|refused| match refused {
                crate::mcp::Refused::Denied(text) => Failure::Denied(text),
                crate::mcp::Refused::Failed(text) => Failure::Failed(text),
            })?;
            writeln!(out, "{text}")?;
            Ok(())
        }
        "redeem" | "ticket" => {
            let mut ticket = None;
            let mut message = None;
            let mut rest = rest.iter();
            while let Some(arg) = rest.next() {
                match arg.as_str() {
                    "--message" | "-m" => {
                        let text = rest
                            .next()
                            .ok_or_else(|| usage(say!("--message に本文がありません")))?;
                        message = Some(text.clone());
                    }
                    "--message-file" => {
                        let path = rest
                            .next()
                            .ok_or_else(|| usage(say!("--message-file にファイルがありません")))?;
                        let bytes = std::fs::read(path)
                            .map_err(|e| Failure::Failed(format!("{path}: {e}")))?;
                        message = Some(malakt_core::text::decode_utf8(&bytes)?.to_owned());
                    }
                    flag if flag.starts_with('-') => {
                        return Err(Failure::Usage(say!("知らない指定です: {flag}", flag)))
                    }
                    value if ticket.is_none() => ticket = Some(value.to_owned()),
                    extra => return Err(Failure::Usage(say!("余分な引数です: {extra}", extra))),
                }
            }
            let ticket = ticket
                .or_else(|| std::env::var("MALAKT_MAHOZ_TICKET").ok())
                .filter(|t| !t.is_empty())
                .ok_or_else(|| usage(say!("完了チケットを指定してください")))?;
            if command == "ticket" {
                if message.is_some() {
                    return Err(usage(say!("ticket は読むだけなので、本文は要りません")));
                }
                let task = open()?.ticket_task(&ticket)?;
                writeln!(out, "{}", json(&task)?)?;
            } else {
                let message = message
                    .ok_or_else(|| usage(say!("完了報告の本文を --message で指定してください")))?;
                let comment = open()?.redeem_ticket(&ticket, &message)?;
                writeln!(out, "{}", json(&comment)?)?;
            }
            Ok(())
        }
        other => Err(Failure::Usage(say!("知らないコマンドです: {other}", other))),
    }
}

fn write_api_files(dir: &std::path::Path, out: &mut dyn Write) -> Result<(), Failure> {
    let files = malakt_ai::api::FILES;
    let taken: Vec<_> = files
        .iter()
        .map(|(name, _)| dir.join(name))
        .filter(|path| path.exists())
        .map(|path| path.display().to_string())
        .collect();
    if !taken.is_empty() {
        return Err(Failure::Failed(say!(
            "書き出す先にもうファイルがあります: {files}",
            files = taken.join(say!("、"))
        )));
    }
    std::fs::create_dir_all(dir)?;
    for (i, (name, text)) in files.iter().enumerate() {
        if let Err(error) = std::fs::write(dir.join(name), text) {
            let left: Vec<_> = files[..i]
                .iter()
                .map(|(done, _)| dir.join(done))
                .filter(|path| std::fs::remove_file(path).is_err())
                .map(|path| path.display().to_string())
                .collect();
            let mut message = say!(
                "{path} を書けませんでした: {error}",
                path = dir.join(name).display(),
                error
            );
            if !left.is_empty() {
                message.push_str(&say!(
                    "。消せなかったファイル: {files}",
                    files = left.join(say!("、"))
                ));
            }
            return Err(Failure::Failed(message));
        }
    }
    writeln!(
        out,
        "{}",
        say!(
            "{n} 個のファイルを {dir} に書きました",
            n = files.len(),
            dir = dir.display()
        )
    )?;
    Ok(())
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn tool_call(command: &str, rest: &[String]) -> Result<(String, serde_json::Value), Failure> {
    use serde_json::json;
    let usage = |message: String| Failure::Usage(message);
    let none = |rest: &[String]| match rest.first() {
        Some(extra) => Err(usage(say!("余分な引数です: {extra}", extra))),
        None => Ok(()),
    };
    match command {
        "workspaces" => none(rest).map(|()| ("list_workspaces".to_owned(), json!({}))),
        "people" => none(rest).map(|()| ("list_people".to_owned(), json!({}))),
        "tasks" => {
            let mut args = json!({});
            let mut rest = rest.iter();
            while let Some(arg) = rest.next() {
                let key = match arg.as_str() {
                    "--all" => {
                        args["include_done"] = json!(true);
                        continue;
                    }
                    "--workspace" | "-w" => "workspace_id",
                    "--query" | "-q" => "query",
                    other => return Err(usage(say!("知らない指定です: {other}", other))),
                };
                let value = rest
                    .next()
                    .ok_or_else(|| usage(say!("{arg} に値がありません", arg)))?;
                args[key] = json!(value);
            }
            Ok(("list_tasks".to_owned(), args))
        }
        "task" => match rest {
            [id] => Ok(("get_task".to_owned(), json!({"id": id}))),
            [] => Err(usage(say!("タスクの ID を指定してください").to_owned())),
            [_, extra, ..] => Err(usage(say!("余分な引数です: {extra}", extra))),
        },
        _ => match rest {
            [] => Err(usage(say!("ツールの名前を指定してください").to_owned())),
            [tool] => Ok((tool.clone(), json!({}))),
            [tool, args] => {
                let args: serde_json::Value = serde_json::from_str(args)
                    .map_err(|e| usage(say!("引数の JSON が読めません: {e}", e)))?;
                if !args.is_object() {
                    return Err(usage(
                        say!("引数の JSON は {shape} の形で渡してください", shape = "{}")
                            .to_owned(),
                    ));
                }
                Ok((tool.clone(), args))
            }
            [_, _, extra, ..] => Err(usage(say!("余分な引数です: {extra}", extra))),
        },
    }
}

fn json(value: &impl serde::Serialize) -> Result<String, Failure> {
    serde_json::to_string(value).map_err(|e| Failure::Failed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{run, run_by, USAGE};
    use crate::lineage::Launched;
    use malakt_core::{Status, Store, TaskDraft};

    fn call(store_path: &std::path::Path, args: &[&str]) -> (i32, String, String) {
        call_with_key(store_path, None, args)
    }

    fn call_with_key(
        store_path: &std::path::Path,
        key: Option<&str>,
        args: &[&str],
    ) -> (i32, String, String) {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(
            &args,
            key.map(str::to_owned),
            || Store::open(store_path),
            &mut std::io::empty(),
            &mut out,
            &mut err,
        );
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn commands_from_a_bot_are_by_the_bot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let bot = Store::open(&path)
            .unwrap()
            .create_ai_bot("f3ug6wma", "")
            .unwrap();
        let make = |bot: Option<&str>, title: &str| {
            let args: Vec<String> = ["call", "create_task", &format!(r#"{{"title":"{title}"}}"#)]
                .iter()
                .map(|a| (*a).to_owned())
                .collect();
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = run_by(
                &args,
                None,
                Launched {
                    bot: bot.map(str::to_owned),
                    mind: false,
                },
                || Store::open(&path),
                &mut std::io::empty(),
                &mut out,
                &mut err,
            );
            assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
            let made: serde_json::Value = serde_json::from_slice(&out).unwrap();
            let id = made["id"].as_str().unwrap().to_owned();
            Store::open(&path).unwrap().task(&id).unwrap().created_by
        };
        assert_eq!(
            make(Some(&bot.id), "k8dp4rve"),
            malakt_core::Actor::Command.by_bot(&bot.id, "f3ug6wma")
        );
        assert_eq!(
            make(Some("n0yt5jic"), "c6wl1hxa"),
            malakt_core::Actor::Command
        );
        assert_eq!(make(None, "e9sb2qmo"), malakt_core::Actor::Command);
    }

    #[test]
    fn any_argument_makes_it_a_command() {
        assert!(super::is_command(&["tasks".to_owned()]));
        assert!(!super::is_command(&[]));
    }

    #[test]
    fn people_lists_the_people() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        Store::open(&path)
            .unwrap()
            .create_person("w2kq8zrn", false)
            .unwrap();
        let (code, out, err) = call(&path, &["people"]);
        assert_eq!((code, err.as_str()), (0, ""));
        let people: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(
            people
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "w2kq8zrn"),
            "{out}"
        );
    }

    #[test]
    fn the_ticket_can_come_from_the_environment() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let secret = {
            let mut s = Store::open(&path).unwrap();
            let draft = TaskDraft::titled("吾輩は猫である");
            let task = s.create_task(None, &draft).unwrap();
            s.issue_ticket(&task.id, None).unwrap().secret
        };
        std::env::set_var("MALAKT_MAHOZ_TICKET", &secret);
        let (code, out, _) = call(&path, &["ticket"]);
        std::env::remove_var("MALAKT_MAHOZ_TICKET");
        assert_eq!(code, 0);
        let read: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(read["title"], "吾輩は猫である");
    }

    #[test]
    fn redeem_and_read_through_the_command() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let (task, secret) = {
            let mut s = Store::open(&path).unwrap();
            let draft = TaskDraft::titled("ここで始め");
            let task = s.create_task(None, &draft).unwrap();
            let secret = s.issue_ticket(&task.id, None).unwrap().secret;
            (task, secret)
        };

        let (code, out, _) = call(&path, &["ticket", &secret]);
        assert_eq!(code, 0);
        let read: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(read["title"], "ここで始め");
        assert_eq!(read["status"], "needs_action");

        let report = dir.path().join("report.md");
        std::fs::write(&report, "\u{feff}てぷうわりと\r\n- えて\r\n").unwrap();
        let (code, out, err) = call(
            &path,
            &[
                "redeem",
                &secret,
                "--message-file",
                report.to_str().unwrap(),
            ],
        );
        assert_eq!((code, err.as_str()), (0, ""));
        assert_eq!(out.lines().count(), 1);
        let comment: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(comment["body"], "てぷうわりと\n- えて");
        let s = Store::open(&path).unwrap();
        assert_eq!(s.task(&task.id).unwrap().status, Status::Completed);
        assert_eq!(
            s.task(&task.id).unwrap().updated_by,
            malakt_core::Actor::Ticket(None)
        );

        let (code, again, _) = call(&path, &["redeem", &secret, "-m", "考もな"]);
        assert_eq!((code, again), (0, out));
        assert_eq!(s.comments(&task.id).unwrap().len(), 1);
    }

    #[test]
    fn the_api_is_printed_and_written_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let (code, out, _) = call(&path, &["api"]);
        assert_eq!(code, 0);
        let list: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(list["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "create_task"));

        let target = dir.path().join("api");
        let where_ = target.to_str().unwrap();
        let (code, _, err) = call(&path, &["api", "tsp", where_]);
        assert_eq!(code, 0, "{err}");
        for (name, text) in malakt_ai::api::FILES {
            assert_eq!(&std::fs::read_to_string(target.join(name)).unwrap(), text);
        }
        std::fs::write(target.join("main.tsp"), "mine").unwrap();
        std::fs::remove_file(target.join("app.tsp")).unwrap();
        let (code, _, err) = call(&path, &["api", "tsp", where_]);
        assert_eq!(code, 1);
        assert!(
            err.contains("main.tsp") && err.contains("data.tsp"),
            "{err}"
        );
        assert_eq!(
            std::fs::read_to_string(target.join("main.tsp")).unwrap(),
            "mine"
        );
        assert!(!target.join("app.tsp").exists());

        let (code, _, err) = call(&path, &["api", "tsp"]);
        assert_eq!(code, 2, "{err}");
        let (code, _, _) = call(&path, &["api", "other"]);
        assert_eq!(code, 2);
    }

    #[test]
    fn a_language_plugin_is_started_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let target = dir.path().join("plugins");
        let args = ["language", "fr", "Q7xk2mvp", target.to_str().unwrap()];
        assert_eq!(call(&path, &args).0, 0);
        let words = target.join("language-fr/words.tsv");
        assert!(std::fs::read_to_string(&words)
            .unwrap()
            .contains("一覧\tList\t\n"));
        std::fs::write(&words, "").unwrap();
        assert_eq!(call(&path, &args).0, 1);
        assert_eq!(std::fs::read_to_string(&words).unwrap(), "");
        assert_eq!(call(&path, &args[..3]).0, 2);
    }

    #[test]
    fn a_wrong_ticket_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let wrong = format!("mmct_{}", "A".repeat(43));
        let (code, out, err) = call(&path, &["redeem", &wrong, "--message", "x"]);
        assert_eq!((code, out.as_str()), (1, ""));
        assert!(err.contains("完了チケット"), "{err}");
    }

    #[test]
    fn wrong_arguments_show_the_usage_without_opening_the_data() {
        let dir = tempfile::tempdir().unwrap();
        let wrong = format!("mmct_{}", "A".repeat(43));
        let missing = dir.path().join("none").join("data.sqlite3");
        for args in [
            &["redeem", wrong.as_str()][..],
            &["redeem", wrong.as_str(), "--message"],
            &["redeem", wrong.as_str(), "--oops"],
            &["redeem", wrong.as_str(), "extra", "-m", "x"],
            &["ticket", wrong.as_str(), "-m", "x"],
            &["frobnicate"],
            &["mcp", "serve"],
            &["workspaces", "extra"],
            &["tasks", "--workspace"],
            &["tasks", "--oops"],
            &["task"],
            &["task", "a", "b"],
            &["call"],
            &["call", "list_tasks", "{oops"],
            &["call", "list_tasks", "[]"],
            &["call", "list_tasks", "{}", "extra"],
        ] {
            let (code, _, err) = call(&missing, args);
            assert_eq!(code, 2, "{args:?}");
            assert!(err.contains("使い方"), "{args:?}");
            assert!(!missing.exists());
        }
        let (code, out, _) = call(&missing, &["--help"]);
        assert_eq!((code, out.as_str()), (0, USAGE));
        let (code, out, _) = call(&missing, &["--version"]);
        assert_eq!(code, 0);
        assert!(out.starts_with("malakt-mahoz "));
    }

    #[test]
    fn read_and_write_tasks_through_the_command() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let workspace = {
            let mut s = Store::open(&path).unwrap();
            s.create_workspace(None, "族であったそ").unwrap().id
        };
        let value = |args: &[&str]| -> serde_json::Value {
            let (code, out, err) = call(&path, args);
            assert_eq!((code, err.as_str()), (0, ""), "{args:?}");
            assert_eq!(out.lines().count(), 1);
            serde_json::from_str(&out).unwrap()
        };
        assert_eq!(value(&["workspaces"])[0]["name"], "族であったそ");
        let made = value(&[
            "call",
            "create_task",
            &format!(r#"{{"title":"ここで始め","workspace_id":"{workspace}"}}"#),
        ]);
        let id = made["id"].as_str().unwrap();
        value(&[
            "call",
            "update_task",
            &format!(r#"{{"id":"{id}","status":"completed"}}"#),
        ]);
        assert_eq!(value(&["tasks"])["total"], 0);
        assert_eq!(
            value(&["tasks", "--all", "-w", &workspace, "-q", "で始"])["total"],
            1
        );
        assert_eq!(value(&["task", id])["title"], "ここで始め");
        assert_eq!(value(&["call", "list_people"]), serde_json::json!([]));
        {
            let s = Store::open(&path).unwrap();
            let task = s.task(id).unwrap();
            assert_eq!(task.created_by, malakt_core::Actor::Command);
            assert_eq!(task.updated_by, malakt_core::Actor::Command);
        }

        let (code, out, err) = call(&path, &["task", "nope"]);
        assert_eq!((code, out.as_str()), (1, ""));
        assert!(err.contains("見つかりません"), "{err}");
    }

    fn locked_with_a_task(path: &std::path::Path) -> (String, String) {
        let mut s = Store::open(path).unwrap();
        let id = s
            .create_task(None, &TaskDraft::titled("ここで始め"))
            .unwrap()
            .id;
        malakt_core::lock::enable(&mut s).unwrap();
        let key = s.issue_access_key("感じがあっ", true, true).unwrap().secret;
        (id, key)
    }

    #[test]
    fn a_locked_store_is_not_read_or_written_without_a_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let (id, _) = locked_with_a_task(&path);
        for args in [
            &["tasks"][..],
            &["task", &id],
            &["call", "create_task", r#"{"title":"x"}"#],
        ] {
            let (code, out, err) = call(&path, args);
            assert_eq!((code, out.as_str()), (3, ""), "{args:?}");
            assert_eq!(err.trim(), crate::mcp::LOCKED);
        }
    }

    #[test]
    fn a_read_only_key_reads_a_locked_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let (id, key) = locked_with_a_task(&path);
        let (code, out, _) = call_with_key(&path, Some(&key), &["task", &id]);
        assert_eq!(code, 0);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&out).unwrap()["title"],
            "ここで始め"
        );
        let (code, _, err) = call_with_key(
            &path,
            Some(&key),
            &["call", "create_task", r#"{"title":"x"}"#],
        );
        assert_eq!(code, 3);
        assert!(
            err.contains(&crate::mcp::write_refused(
                Some("感じがあっ"),
                "create_task"
            )),
            "{err}"
        );
        let (code, _, err) = call_with_key(&path, Some("mmak_nope"), &["tasks"]);
        assert_eq!(code, 3);
        assert_eq!(err.trim(), crate::mcp::BAD_KEY);
    }

    #[test]
    fn an_expired_key_is_refused_and_the_mcp_config_carries_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let (_, key) = locked_with_a_task(&path);
        {
            let mut s = Store::open(&path).unwrap();
            let id = s.access_keys().unwrap()[0].id.clone();
            let patch = malakt_core::access::KeyPatch {
                expires: Some(Some("2000-01-01 09:00".into())),
                ..Default::default()
            };
            s.update_access_key(&id, &patch).unwrap();
        }
        let (code, _, err) = call_with_key(&path, Some(&key), &["tasks"]);
        assert_eq!(code, 3);
        assert_eq!(
            err.trim(),
            "アクセスキー「感じがあっ」の期限が切れています（2000/01/01 09:00 まで）。"
        );
        let (code, out, _) = call_with_key(&path, Some(&key), &["mcp", "config"]);
        assert_eq!(code, 0);
        let config: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            config["mcpServers"][crate::mcp::NAME]["env"][crate::mcp::ENV_KEY],
            key.as_str()
        );
    }

    #[test]
    fn the_command_serves_mcp_and_prints_its_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        drop(Store::open(&path).unwrap());
        let args = vec!["mcp".to_owned()];
        let input = concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"create_task","arguments":{"title":"MCP から"}}}"#,
            "\n",
        );
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(
            &args,
            None,
            || Store::open(&path),
            &mut input.as_bytes(),
            &mut out,
            &mut err,
        );
        assert_eq!((code, err.is_empty()), (0, true));
        assert_eq!(String::from_utf8(out).unwrap().lines().count(), 2);
        let s = Store::open(&path).unwrap();
        let tasks = s
            .tasks(malakt_core::Scope::All, &Default::default())
            .unwrap();
        assert_eq!(tasks[0].title, "MCP から");

        let (code, out, _) = call(&path, &["mcp", "config"]);
        assert_eq!(code, 0);
        let config: serde_json::Value = serde_json::from_str(&out).unwrap();
        let server = &config["mcpServers"][crate::mcp::NAME];
        assert_eq!(server["args"], serde_json::json!(["mcp"]));
        assert!(!server["command"].as_str().unwrap().is_empty());
    }
}
