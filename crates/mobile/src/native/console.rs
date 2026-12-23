use super::{chat, documents, Scope, Store, TaskFilter, Value, Values};
use crate::gh;
use anyhow::{ensure, Context, Result};
use malakt_core::lock;
use serde_json::json;

const HELP:&str="gh 引数　GitHub を操作\ntasks　タスク一覧\nshow ID　タスクの詳細\nadd タイトル　タスクを追加\nticket チケット　完了チケットのタスクを表示\nredeem チケット --message 本文　完了報告を書く\nspaces　ワークスペース\npeople　担当者\nfiles　アーティファクト\ncat ID　本文を表示\nusage　端末内の会話数と返信数\ntools　利用できるツール\nツール名 JSON　任意のツールの実行\nclear　画面を消去\necho 文字列　文字列を出力\n出力の絞り込み　| grep [-i] 検索語　| head 件数　| tail 件数　| sort [-r]　| uniq　| count　| wc -l";

fn pipeline(line: &str) -> Vec<&str> {
    let mut start = 0;
    let mut quoted = None;
    let mut escaped = false;
    let mut commands = Vec::new();
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' && quoted != Some('\'') {
            escaped = true;
            continue;
        }
        if let Some(q) = quoted {
            if c == q {
                quoted = None;
            }
        } else if c == '"' || (c == '\'' && (i == 0 || line[..i].ends_with(' '))) {
            quoted = Some(c);
        } else if c == '|' && line[..i].ends_with(' ') && line[i + 1..].starts_with(' ') {
            commands.push(line[start..i].trim());
            start = i + 1;
        }
    }
    commands.push(line[start..].trim());
    commands
}

fn word(command: &str) -> &str {
    command.split(' ').next().unwrap_or_default()
}

fn on_this_device(command: &str) -> bool {
    word(command) == "gh"
}

fn only_reads(tool: &str) -> bool {
    tool.starts_with("get_")
        || tool.starts_with("list_")
        || matches!(
            tool,
            "" | "help"
                | "echo"
                | "ticket"
                | "tasks"
                | "ls"
                | "spaces"
                | "people"
                | "files"
                | "cat"
                | "show"
                | "usage"
                | "tools"
        )
}

pub(crate) fn reaches(line: &str) -> Option<bool> {
    let parts = pipeline(line.trim());
    let here = parts.iter().any(|part| on_this_device(part));
    (!here).then(|| !only_reads(word(parts[0])))
}

pub(crate) fn split(line: &str) -> Option<(String, String)> {
    let parts = pipeline(line.trim());
    let at = parts.iter().position(|part| on_this_device(part))?;
    Some((parts[..at].join(" | "), parts[at..].join(" | ")))
}

fn argument(input: &str) -> &str {
    for q in ['"', '\''] {
        if let Some(v) = input.strip_prefix(q).and_then(|v| v.strip_suffix(q)) {
            return v;
        }
    }
    input
}

pub(super) fn run(s: &mut Store, line: &str, values: &Values) -> Result<Value> {
    ensure!(line.len() <= 16384, "コマンドが長すぎます");
    let mut parts = pipeline(line.trim()).into_iter();
    let command = parts.next().unwrap_or_default();
    let (name, rest) = command.split_once(' ').unwrap_or((command, ""));
    let rest = rest.trim();
    let mut created = String::new();
    let mut changed = false;
    let mut links = vec![];
    let mut account = None;
    let mut github = |s: &Store, rest: &str, input: &str, last: bool| -> Result<String> {
        let args = shlex::split(rest).context("引用符を閉じてください")?;
        let mut values = values.clone();
        if !last {
            values.remove("columns");
        }
        let told = gh::run(s, &args, input, &values)?;
        links.extend(told.links);
        account = told.account.or_else(|| account.take());
        Ok(told.output)
    };
    let mut text = match name {
        "help" | "" => HELP.to_owned(),
        "echo" => argument(rest).to_owned(),
        "gh" => github(s, rest, "", parts.len() == 0)?,
        "tasks" | "ls" => s
            .tasks(Scope::All, &TaskFilter::default())?
            .iter()
            .map(|t| format!("{}  {}  {}", t.id, t.status.label(), t.title))
            .collect::<Vec<_>>()
            .join("\n"),
        "spaces" => s
            .workspaces()?
            .iter()
            .map(|w| format!("{}  {}", w.id, w.name))
            .collect::<Vec<_>>()
            .join("\n"),
        "people" => s
            .people()?
            .iter()
            .map(|w| format!("{}  {}", w.id, w.name))
            .collect::<Vec<_>>()
            .join("\n"),
        "files" => documents::list(s)?
            .iter()
            .map(|a| {
                format!(
                    "{}  {}",
                    a["id"].as_str().unwrap_or_default(),
                    a["name"].as_str().unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        "cat" => s.artifact(rest)?.body,
        "ticket" => serde_json::to_string_pretty(&s.ticket_task(rest)?)?,
        "redeem" => {
            let words = shlex::split(rest).context("引用符を閉じてください")?;
            let [ticket, flag, message @ ..] = words.as_slice() else {
                anyhow::bail!("完了チケットを指定してください");
            };
            ensure!(
                flag == "--message" && !message.is_empty(),
                "完了報告の本文を --message で指定してください"
            );
            ensure!(
                parts.clone().next().is_none(),
                "変更するコマンドは単独で実行してください"
            );
            let report =
                lock::write_while_unlocked(s, |s| s.redeem_ticket(ticket, &message.join(" ")))?;
            changed = true;
            serde_json::to_string_pretty(&report)?
        }
        "show" => serde_json::to_string_pretty(&s.task(rest)?)?,
        "usage" => {
            let chats = chat::list(s)?;
            let mut replies = 0;
            for c in &chats {
                if let Some(raw) =
                    s.setting(&format!("ai.chat.{}", c["id"].as_str().unwrap_or_default()))?
                {
                    let v: Value = serde_json::from_str(&raw)?;
                    replies += v["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|m| m["k"] == "assistant")
                        .count();
                }
            }
            format!("この端末の会話 {} 件　返信 {} 件", chats.len(), replies)
        }
        _ => {
            let (tool, params) = match name {
                "add" => ("create_task", json!({"title":rest})),
                "tools" => ("help", json!({})),
                _ => (
                    name,
                    if rest.is_empty() {
                        json!({})
                    } else {
                        serde_json::from_str(rest)?
                    },
                ),
            };
            changed = !only_reads(tool);
            ensure!(
                !changed || parts.clone().next().is_none(),
                "変更するコマンドは単独で実行してください"
            );
            let mut out = if crate::manifest::split_tool_name(tool).is_some() {
                crate::plugins::invoke(s, tool, &params, false)?
            } else {
                crate::mcp::execute(s, tool, &params)?
            };
            if tool == "help" {
                out.as_array_mut()
                    .context("ツール一覧を開けません")?
                    .extend(crate::plugins::tools(s, false)?);
            }
            if tool == "create_task" {
                created = out["id"].as_str().unwrap_or_default().into();
            }
            serde_json::to_string_pretty(&out)?
        }
    };
    while let Some(part) = parts.next() {
        let (op, arg) = part.split_once(' ').unwrap_or((part, ""));
        text = match op {
            "gh" => github(s, arg, &text, parts.len() == 0)?,
            "count" => text.lines().count().to_string(),
            "wc" if arg == "-l" => text.lines().count().to_string(),
            "sort" if arg.is_empty() || arg == "-r" => {
                let mut lines = text.lines().collect::<Vec<_>>();
                lines.sort_unstable();
                if arg == "-r" {
                    lines.reverse();
                }
                lines.join("\n")
            }
            "uniq" => {
                let mut lines = text.lines().collect::<Vec<_>>();
                lines.dedup();
                lines.join("\n")
            }
            "tail" => {
                let lines = text.lines().collect::<Vec<_>>();
                let skip = lines.len().saturating_sub(arg.parse().unwrap_or(10));
                lines[skip..].join("\n")
            }
            "grep" if arg.starts_with("-i ") => {
                let term = argument(&arg[3..]).to_lowercase();
                text.lines()
                    .filter(|line| line.to_lowercase().contains(&term))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            "grep" => text
                .lines()
                .filter(|l| l.contains(argument(arg)))
                .collect::<Vec<_>>()
                .join("\n"),
            "head" => text
                .lines()
                .take(arg.parse().unwrap_or(10))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => anyhow::bail!(
                "絞り込みは grep、head、tail、sort、uniq、count、wc -l、gh が使えます"
            ),
        };
    }
    let text = crate::tui::render(text);
    Ok(json!({"output":text,"changed":changed,"created":created,"links":links,"github":account}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn console_shares_the_profile_and_rejects_unknown_programs() {
        let run = |s: &mut Store, line: &str| super::run(s, line, &Values::new());
        let mut s = Store::open_in_memory().unwrap();
        let reply = run(&mut s, "add 9x7ztq").unwrap();
        assert_eq!(
            s.task(reply["created"].as_str().unwrap()).unwrap().title,
            "9x7ztq"
        );
        assert_eq!(
            run(&mut s, "tasks | grep 9x7ztq | count").unwrap()["output"],
            "1"
        );
        assert_eq!(
            run(&mut s, r#"echo "g8w | ph4" | grep -i "W | P""#).unwrap()["output"],
            "g8w | ph4"
        );
        assert_eq!(
            run(&mut s, "echo \"う\nい\nあ\nう\" | sort | uniq | tail 2").unwrap()["output"],
            "い\nう"
        );
        assert_eq!(
            run(&mut s, "echo \"a\nb\nc\" | sort -r | head 2 | wc -l").unwrap()["output"],
            "2"
        );
        assert_eq!(pipeline(r#"create_task {"title":"g8w | ph4"}"#).len(), 1);
        assert!(run(&mut s, "add f6vv89 | k68vr2").is_err());
        assert!(run(&mut s, "e7ub42").is_err());
        assert_eq!(s.all_tasks().unwrap().len(), 1);
    }

    #[test]
    fn a_ticket_is_read_then_redeemed_with_a_report() {
        let run = |s: &mut Store, line: &str| super::run(s, line, &Values::new());
        let mut s = Store::open_in_memory().unwrap();
        let task = s.add_task_in(None, "9x7ztq").unwrap().id;
        let secret = s.issue_ticket(&task, None).unwrap().secret;
        let read = run(&mut s, &format!("ticket {secret}")).unwrap();
        assert!(read["output"].as_str().unwrap().contains("9x7ztq"));
        assert_eq!(read["changed"], false);
        assert_eq!(s.active_ticket_count(&task).unwrap(), 1);
        let done = run(
            &mut s,
            &format!("redeem {secret} --message '吾輩は 猫である。'"),
        )
        .unwrap();
        assert_eq!(done["changed"], true);
        assert_eq!(
            s.task(&task).unwrap().status,
            malakt_core::Status::Completed
        );
        assert_eq!(s.comments(&task).unwrap()[0].body, "吾輩は 猫である。");
    }

    #[test]
    fn gh_runs_with_the_columns_of_the_screen_and_plain_before_a_filter() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("t8k3vq")).unwrap();
        gh::act(|ask| {
            let said = format!("{} {}\n{}", ask["columns"], ask["args"][2], ask["input"]);
            let changed = ask["args"][0] == "auth";
            let secrets = json!({"github.com":{"q7xk2mvp":"z4w9tn6c"}});
            json!({"code":0,"output":said,"links":["https://github.com/h3nd8wzr"],"user":"q7xk2mvp","secrets":secrets,"changed":changed})
        });
        let values = Values::from([("columns".into(), "44".into())]);
        let list = "gh issue list '吾輩は 猫である。'";
        let wide = run(&mut s, list, &values).unwrap();
        assert_eq!(wide["output"], "44 \"吾輩は 猫である。\"\n\"\"");
        assert_eq!(wide["links"], json!(["https://github.com/h3nd8wzr"]));
        assert_eq!(wide["github"], Value::Null);
        let piped = run(&mut s, &format!("{list} | head 1"), &values).unwrap();
        assert_eq!(piped["output"], "0 \"吾輩は 猫である。\"");
        let given = run(&mut s, "echo 名前 | gh issue create -", &values).unwrap();
        assert_eq!(given["output"], "44 \"-\"\n\"名前\"");
        let signed = run(&mut s, "gh auth login", &values).unwrap();
        assert_eq!(
            signed["github"],
            json!({"account":"q7xk2mvp","secret":"z4w9tn6c"})
        );
    }
}
